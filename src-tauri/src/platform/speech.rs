// Own the audio device on one thread. Other code sends it small commands.
use cpal::traits::{DeviceTrait, HostTrait};
use rodio::{Decoder, OutputStream, Sink, Source};
use serde::Serialize;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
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
    Resume(u64, bool, Sender<Result<(), String>>),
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
    muted: Arc<AtomicBool>,
    // Serialize authorization changes with the worker's final call to play.
    playback_gate: Arc<Mutex<()>>,
}

impl AudioPlayer {
    pub fn new() -> Result<Self, String> {
        let (sender, receiver) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let muted = Arc::new(AtomicBool::new(false));
        let playback_gate = Arc::new(Mutex::new(()));
        let worker_generation = Arc::clone(&generation);
        let worker_muted = Arc::clone(&muted);
        let worker_playback_gate = Arc::clone(&playback_gate);
        std::thread::Builder::new()
            .name("oris-audio".into())
            .spawn(move || {
                audio_worker(
                    receiver,
                    worker_generation,
                    worker_muted,
                    worker_playback_gate,
                )
            })
            .map_err(|error| format!("Could not start audio worker: {error}"))?;
        Ok(Self {
            sender,
            generation,
            muted,
            playback_gate,
        })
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
        let generation = {
            let _gate = self
                .playback_gate
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if self.muted.load(Ordering::SeqCst) {
                return Err("Audio playback is muted".into());
            }
            self.generation
                .fetch_add(1, Ordering::SeqCst)
                .wrapping_add(1)
        };
        let result =
            self.request(|reply| Command::Prepare(bytes, device, volume, generation, reply));
        if result.is_err() {
            // A slow native output initialization must not start playing after
            // the caller has timed out or revoked this request.
            let _gate = self
                .playback_gate
                .lock()
                .unwrap_or_else(|error| error.into_inner());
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

    pub fn resume(&self, duck_other_audio: bool) -> Result<(), String> {
        let generation = self.generation.load(Ordering::SeqCst);
        self.resume_generation(generation, duck_other_audio)
    }

    fn resume_generation(&self, generation: u64, duck_other_audio: bool) -> Result<(), String> {
        if self.muted.load(Ordering::SeqCst) {
            return Err("Audio playback is muted".into());
        }
        let result = self.request(|reply| Command::Resume(generation, duck_other_audio, reply));
        if result.is_err() {
            let _gate = self
                .playback_gate
                .lock()
                .unwrap_or_else(|error| error.into_inner());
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
        let generation = {
            let _gate = self
                .playback_gate
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            self.generation
                .fetch_add(1, Ordering::SeqCst)
                .wrapping_add(1)
        };
        self.request(|reply| Command::Stop(generation, reply))
    }

    /// Keep mute authorization in memory before configuration is persisted.
    /// Unmuting never grants an earlier preparation permission to play again.
    pub fn set_muted(&self, muted: bool) {
        let _gate = self
            .playback_gate
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.muted.store(muted, Ordering::SeqCst);
        if muted {
            self.stop_now_locked();
        }
    }

    /// Revoke pending preparation immediately without waiting for native audio.
    pub fn stop_now(&self) {
        let _gate = self
            .playback_gate
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.stop_now_locked();
    }

    // The caller holds playback_gate; sending a command never waits for audio.
    fn stop_now_locked(&self) {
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

pub fn output_device_connected(name: &str) -> bool {
    if name.trim().is_empty() || name == "default" {
        return true;
    }
    let host = cpal::default_host();
    let Ok(devices) = host.output_devices() else {
        return false;
    };
    devices
        .filter_map(|device| device.name().ok())
        .any(|candidate| candidate == name)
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

#[cfg(target_os = "macos")]
extern "C" {
    fn oris_begin_media_duck() -> u32;
    fn oris_end_media_duck(device: u32);
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
struct MediaDuck(u32);

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl MediaDuck {
    fn begin() -> Option<Self> {
        #[cfg(target_os = "macos")]
        let token = unsafe { oris_begin_media_duck() };
        #[cfg(target_os = "windows")]
        let token = unsafe { crate::platform::windows::ffi::oris_win_begin_media_duck() };
        (token != 0).then_some(Self(token))
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
impl Drop for MediaDuck {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        unsafe {
            oris_end_media_duck(self.0)
        };
        #[cfg(target_os = "windows")]
        unsafe {
            crate::platform::windows::ffi::oris_win_end_media_duck(self.0)
        };
    }
}

struct ActivePlayback {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    duck: Option<MediaDuck>,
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
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        duck: None,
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

fn playback_authorized(requested_generation: u64, current_generation: u64, muted: bool) -> bool {
    !muted && requested_generation == current_generation
}

// Process audio commands in order. Version numbers stop cancelled audio from starting late.
fn audio_worker(
    receiver: Receiver<Command>,
    generation: Arc<AtomicU64>,
    muted: Arc<AtomicBool>,
    playback_gate: Arc<Mutex<()>>,
) {
    let mut playback: Option<ActivePlayback> = None;
    loop {
        // Release attenuation promptly even when the scheduler is busy.
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        let command = if let Some(active) = playback.as_mut().filter(|p| p.duck.is_some()) {
            if active.sink.empty() {
                drop(active.duck.take());
            }
            match receiver.recv_timeout(Duration::from_millis(50)) {
                Ok(command) => command,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            let Ok(command) = receiver.recv() else { break };
            command
        };
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let Ok(command) = receiver.recv() else {
            break;
        };
        match command {
            Command::Prepare(bytes, device, volume, requested_generation, reply) => {
                if !playback_authorized(
                    requested_generation,
                    generation.load(Ordering::SeqCst),
                    muted.load(Ordering::SeqCst),
                ) {
                    let _ = reply.send(Err("Audio playback request was cancelled".into()));
                    continue;
                }
                if let Some(active) = playback.take() {
                    active.sink.stop();
                }
                match start_playback(bytes, device, volume, requested_generation) {
                    Ok(active)
                        if playback_authorized(
                            requested_generation,
                            generation.load(Ordering::SeqCst),
                            muted.load(Ordering::SeqCst),
                        ) =>
                    {
                        if reply.send(Ok(())).is_ok()
                            && playback_authorized(
                                requested_generation,
                                generation.load(Ordering::SeqCst),
                                muted.load(Ordering::SeqCst),
                            )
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
                if let Some(active) = &mut playback {
                    active.sink.pause();
                    #[cfg(any(target_os = "macos", target_os = "windows"))]
                    drop(active.duck.take());
                }
                let _ = reply.send(Ok(()));
            }
            Command::Resume(requested_generation, _duck_other_audio, reply) => {
                let _gate = playback_gate
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                let result = match &mut playback {
                    Some(active)
                        if active.generation == requested_generation
                            && playback_authorized(
                                requested_generation,
                                generation.load(Ordering::SeqCst),
                                muted.load(Ordering::SeqCst),
                            ) =>
                    {
                        #[cfg(any(target_os = "macos", target_os = "windows"))]
                        if _duck_other_audio && active.duck.is_none() && !active.sink.empty() {
                            active.duck = MediaDuck::begin();
                        }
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
                    .as_mut()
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

#[cfg(test)]
mod tests {
    use super::{playback_authorized, AudioPlayer, Command};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{mpsc, Arc, Mutex};

    #[test]
    fn mute_blocks_cloned_handles_and_unmute_preserves_revocation() {
        // No worker or native output is created for this command protocol test.
        let (sender, receiver) = mpsc::channel();
        let player = AudioPlayer {
            sender,
            generation: Arc::new(AtomicU64::new(7)),
            muted: Arc::new(AtomicBool::new(false)),
            playback_gate: Arc::new(Mutex::new(())),
        };
        let other = player.clone();
        player.set_muted(true);
        assert!(other.muted.load(Ordering::SeqCst));
        assert!(matches!(receiver.try_recv(), Ok(Command::Stop(8, _))));
        assert!(other.prepare(vec![1], None, 1.0).is_err());
        assert!(other.resume(false).is_err());
        assert!(receiver.try_recv().is_err());

        other.set_muted(false);
        assert!(!player.muted.load(Ordering::SeqCst));
        assert!(!playback_authorized(
            7,
            player.generation.load(Ordering::SeqCst),
            false
        ));
        assert_eq!(player.generation.load(Ordering::SeqCst), 8);
        assert!(receiver.try_recv().is_err());
    }
}
