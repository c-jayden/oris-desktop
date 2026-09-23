// Own the audio device on one thread. Other code sends it small commands.
use cpal::traits::{DeviceTrait, HostTrait};
use rodio::{Decoder, OutputStream, Sink, Source};
use serde::Serialize;
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct AudioStatus {
    pub playing: bool,
    pub paused: bool,
    pub finished: bool,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
}

// Messages sent to the audio thread. Reply channels return success or an error.
enum Command {
    Prepare(
        Vec<u8>,
        Option<String>,
        f32,
        u64,
        Sender<Result<(), String>>,
    ),
    Pause(Sender<Result<(), String>>),
    Resume(u64, Sender<Result<(), String>>),
    Stop(u64, Sender<Result<(), String>>),
    Status(Sender<Result<AudioStatus, String>>),
}

/// Native audio resources stay on one thread for their complete lifetime.
/// Cloned handles all control the same, single playback channel.
#[derive(Clone)]
// A lightweight handle; the audio thread owns the actual stream and player.
pub struct AudioPlayer {
    sender: Sender<Command>,
    generation: Arc<AtomicU64>,
}

impl AudioPlayer {
    pub fn new() -> Result<Self, String> {
        let (sender, receiver) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let worker_generation = Arc::clone(&generation);
        std::thread::Builder::new()
            .name("oris-audio".into())
            .spawn(move || audio_worker(receiver, worker_generation))
            .map_err(|error| format!("Could not start audio worker: {error}"))?;
        Ok(Self { sender, generation })
    }

    pub fn play(&self, bytes: Vec<u8>, device: Option<String>, volume: f32) -> Result<(), String> {
        let generation = self.prepare_request(bytes, device, volume)?;
        self.resume_generation(generation)
    }

    /// Decode and initialize the output device without emitting sound. The
    /// application must recheck authorization before calling resume.
    pub fn prepare(
        &self,
        bytes: Vec<u8>,
        device: Option<String>,
        volume: f32,
    ) -> Result<(), String> {
        self.prepare_request(bytes, device, volume).map(|_| ())
    }

    fn prepare_request(
        &self,
        bytes: Vec<u8>,
        device: Option<String>,
        volume: f32,
    ) -> Result<u64, String> {
        if bytes.is_empty() || bytes.len() > 20 * 1024 * 1024 {
            return Err("Audio must contain between 1 byte and 20 MB".into());
        }
        if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
            return Err("Volume must be between 0 and 1".into());
        }
        let generation = self
            .generation
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1);
        let result =
            self.request(|reply| Command::Prepare(bytes, device, volume, generation, reply));
        if result.is_err() {
            // A slow native output initialization must not start playing after
            // the caller has timed out or revoked this request.
            let _ = self.generation.compare_exchange(
                generation,
                generation.wrapping_add(1),
                Ordering::SeqCst,
                Ordering::SeqCst,
            );
        }
        result.map(|_| generation)
    }

    pub fn pause(&self) -> Result<(), String> {
        self.request(Command::Pause)
    }

    pub fn resume(&self) -> Result<(), String> {
        let generation = self.generation.load(Ordering::SeqCst);
        self.resume_generation(generation)
    }

    fn resume_generation(&self, generation: u64) -> Result<(), String> {
        let result = self.request(|reply| Command::Resume(generation, reply));
        if result.is_err() {
            let revoked = generation.wrapping_add(1);
            if self
                .generation
                .compare_exchange(generation, revoked, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                let (reply, _receiver) = mpsc::channel();
                let _ = self.sender.send(Command::Stop(revoked, reply));
            }
        }
        result
    }

    pub fn stop(&self) -> Result<(), String> {
        let generation = self
            .generation
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1);
        self.request(|reply| Command::Stop(generation, reply))
    }

    /// Revoke pending preparation immediately without waiting for native audio.
    pub fn stop_now(&self) {
        let generation = self
            .generation
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1);
        let (reply, _receiver) = mpsc::channel();
        let _ = self.sender.send(Command::Stop(generation, reply));
    }

    pub fn status(&self) -> Result<AudioStatus, String> {
        let (sender, receiver) = mpsc::channel();
        self.sender
            .send(Command::Status(sender))
            .map_err(|_| "Audio worker is unavailable".to_string())?;
        receiver
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "Audio worker did not respond".to_string())?
    }

    fn request(
        &self,
        command: impl FnOnce(Sender<Result<(), String>>) -> Command,
    ) -> Result<(), String> {
        let (sender, receiver) = mpsc::channel();
        self.sender
            .send(command(sender))
            .map_err(|_| "Audio worker is unavailable".to_string())?;
        receiver
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "Audio worker did not respond".to_string())?
    }
}

pub fn devices() -> Result<Vec<AudioDevice>, String> {
    let host = cpal::default_host();
    let default_name = host
        .default_output_device()
        .and_then(|device| device.name().ok());
    let mut devices = Vec::new();
    for device in host.output_devices().map_err(|error| error.to_string())? {
        let name = device.name().map_err(|error| error.to_string())?;
        // cpal 0.15 has no portable persistent device identifier. Names remain
        // stable across enumeration; disconnected selections fail explicitly.
        if devices
            .iter()
            .any(|existing: &AudioDevice| existing.id == name)
        {
            continue;
        }
        devices.push(AudioDevice {
            id: name.clone(),
            is_default: default_name.as_ref() == Some(&name),
            name,
        });
    }
    Ok(devices)
}

struct ActivePlayback {
    // Sink must be dropped before the stream.
    sink: Sink,
    _stream: OutputStream,
    duration_ms: Option<u64>,
    generation: u64,
    device_name: String,
    last_device_check: Instant,
}

// Prepare audio in the paused state. A separate approved resume call starts the sound.
fn start_playback(
    bytes: Vec<u8>,
    device_name: Option<String>,
    volume: f32,
    generation: u64,
) -> Result<ActivePlayback, String> {
    let host = cpal::default_host();
    let selected = match device_name.filter(|name| !name.is_empty() && name != "default") {
        Some(name) => host
            .output_devices()
            .map_err(|error| error.to_string())?
            .find(|device| device.name().ok().as_deref() == Some(name.as_str()))
            .ok_or_else(|| format!("Selected audio device is unavailable: {name}"))?,
        None => host
            .default_output_device()
            .ok_or_else(|| "No output audio device is available".to_string())?,
    };
    let device_name = selected
        .name()
        .map_err(|_| "Could not identify the selected audio output".to_string())?;
    let decoder = Decoder::new_mp3(Cursor::new(bytes))
        .map_err(|_| "Speech provider returned invalid MP3 audio".to_string())?;
    let duration_ms = decoder
        .total_duration()
        .map(|duration| duration.as_millis() as u64);
    let (stream, handle) = OutputStream::try_from_device(&selected)
        .map_err(|error| format!("Could not open audio output: {error}"))?;
    let sink = Sink::try_new(&handle)
        .map_err(|error| format!("Could not create audio player: {error}"))?;
    sink.pause();
    sink.set_volume(volume);
    sink.append(decoder);
    Ok(ActivePlayback {
        sink,
        _stream: stream,
        duration_ms,
        generation,
        device_name,
        last_device_check: Instant::now(),
    })
}

// Check that the chosen device still exists instead of silently switching outputs.
fn verify_output_device(expected_name: &str) -> Result<(), String> {
    let host = cpal::default_host();
    let devices = host
        .output_devices()
        .map_err(|_| "device_check_failed: Could not enumerate audio outputs".to_string())?;
    let mut unreadable_name = false;
    for device in devices {
        match device.name() {
            Ok(name) if name == expected_name => return Ok(()),
            Ok(_) => {}
            Err(_) => unreadable_name = true,
        }
    }
    if unreadable_name {
        return Err("device_check_failed: Could not verify the selected audio output".into());
    }
    Err(format!(
        "device_disconnected: Selected audio output is no longer available: {expected_name}"
    ))
}

// Process audio commands in order. Version numbers stop cancelled audio from starting late.
fn audio_worker(receiver: Receiver<Command>, generation: Arc<AtomicU64>) {
    let mut playback: Option<ActivePlayback> = None;
    while let Ok(command) = receiver.recv() {
        match command {
            Command::Prepare(bytes, device, volume, requested_generation, reply) => {
                if generation.load(Ordering::SeqCst) != requested_generation {
                    let _ = reply.send(Err("Audio playback request was cancelled".into()));
                    continue;
                }
                if let Some(active) = playback.take() {
                    active.sink.stop();
                }
                match start_playback(bytes, device, volume, requested_generation) {
                    Ok(active) if generation.load(Ordering::SeqCst) == requested_generation => {
                        if reply.send(Ok(())).is_ok()
                            && generation.load(Ordering::SeqCst) == requested_generation
                        {
                            playback = Some(active);
                        } else {
                            active.sink.stop();
                        }
                    }
                    Ok(active) => {
                        active.sink.stop();
                        let _ = reply.send(Err("Audio playback request was cancelled".into()));
                    }
                    Err(error) => {
                        let _ = reply.send(Err(error));
                    }
                }
            }
            Command::Pause(reply) => {
                if let Some(active) = &playback {
                    active.sink.pause();
                }
                let _ = reply.send(Ok(()));
            }
            Command::Resume(requested_generation, reply) => {
                let result = match &playback {
                    Some(active)
                        if active.generation == requested_generation
                            && generation.load(Ordering::SeqCst) == requested_generation =>
                    {
                        active.sink.play();
                        Ok(())
                    }
                    _ => Err(
                        "Prepared audio is missing or its playback authorization was revoked"
                            .into(),
                    ),
                };
                let _ = reply.send(result);
            }
            Command::Stop(requested_generation, reply) => {
                if playback
                    .as_ref()
                    .is_some_and(|active| active.generation <= requested_generation)
                {
                    if let Some(active) = playback.take() {
                        active.sink.stop();
                    }
                }
                let _ = reply.send(Ok(()));
            }
            Command::Status(reply) => {
                let device_error = playback.as_mut().and_then(|active| {
                    if active.last_device_check.elapsed() < Duration::from_secs(2) {
                        return None;
                    }
                    active.last_device_check = Instant::now();
                    verify_output_device(&active.device_name).err()
                });
                if let Some(error) = device_error {
                    if let Some(active) = playback.take() {
                        active.sink.stop();
                        let _ = generation.compare_exchange(
                            active.generation,
                            active.generation.wrapping_add(1),
                            Ordering::SeqCst,
                            Ordering::SeqCst,
                        );
                    }
                    let _ = reply.send(Err(error));
                    continue;
                }
                let status = playback
                    .as_ref()
                    .map_or_else(AudioStatus::default, |active| {
                        let finished = active.sink.empty();
                        let paused = active.sink.is_paused() && !finished;
                        AudioStatus {
                            playing: !finished && !paused,
                            paused,
                            finished,
                            position_ms: active.sink.get_pos().as_millis() as u64,
                            duration_ms: active.duration_ms,
                        }
                    });
                let _ = reply.send(Ok(status));
            }
        }
    }
    if let Some(active) = playback {
        active.sink.stop();
    }
}
