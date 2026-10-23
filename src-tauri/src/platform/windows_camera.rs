// A single worker owns all Media Foundation COM objects and preview sessions.
use base64::Engine;
use serde_json::{json, Value};
use std::ffi::{c_char, CString};
use std::sync::{
    atomic::{AtomicU64, AtomicU8, Ordering},
    mpsc, Mutex, OnceLock,
};
use std::time::{Duration, Instant};

extern "C" {
    fn oris_win_camera_devices() -> *mut c_char;
    fn oris_win_camera_open(device: *const c_char) -> *mut c_char;
    fn oris_win_camera_frame(bytes: *mut *mut u8, width: *mut i32, height: *mut i32) -> i32;
    fn oris_win_camera_close();
    fn oris_win_camera_cancel();
}

static PERMISSION: AtomicU8 = AtomicU8::new(0);
static PREVIEW: Mutex<Option<String>> = Mutex::new(None);
static STOP_EPOCH: AtomicU64 = AtomicU64::new(0);
static DEVICE_GENERATION: AtomicU64 = AtomicU64::new(0);
static WORKER: OnceLock<mpsc::Sender<Request>> = OnceLock::new();
pub struct Frames {
    pub bytes: Vec<u8>,
    pub width: i32,
    pub height: i32,
    pub count: usize,
}
enum Action {
    Devices,
    Start(String),
    Frame(String),
    Stop,
    Burst(String),
}
enum Reply {
    Json(Value),
    Frames(Frames),
}
struct Request {
    action: Action,
    epoch: u64,
    reply: mpsc::Sender<Result<Reply, String>>,
}

pub fn permission_status() -> &'static str {
    let generation = unsafe { super::windows::ffi::oris_win_device_generation() };
    if DEVICE_GENERATION.swap(generation, Ordering::Relaxed) != generation {
        // Retry presence sampling after a device is connected; denial still needs
        // an explicit user retry after changing Windows privacy settings.
        let _ = PERMISSION.compare_exchange(3, 0, Ordering::Relaxed, Ordering::Relaxed);
    }
    match PERMISSION.load(Ordering::Relaxed) {
        1 => "authorized",
        2 => "denied",
        3 => "unavailable",
        _ => "unknown",
    }
}
pub fn preview_active() -> bool {
    PREVIEW.lock().map(|v| v.is_some()).unwrap_or(false)
}
pub fn retry_permission() {
    PERMISSION.store(0, Ordering::Relaxed);
}
fn error(code: i32) -> String {
    match code {
        -1 => {
            PERMISSION.store(2, Ordering::Relaxed);
        }
        -3 | -9 => {
            PERMISSION.store(3, Ordering::Relaxed);
        }
        _ => {}
    }
    super::camera::error_text(code).into()
}
fn valid_id(value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err("Camera identifier is invalid".into());
    }
    Ok(())
}
fn request(action: Action) -> Result<Reply, String> {
    let sender = WORKER.get_or_init(|| {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || work(receiver));
        sender
    });
    let (reply, receiver) = mpsc::channel();
    let epoch = STOP_EPOCH.load(Ordering::SeqCst);
    sender
        .send(Request {
            action,
            epoch,
            reply,
        })
        .map_err(|_| "Camera worker is unavailable")?;
    receiver
        .recv_timeout(Duration::from_secs(30))
        .map_err(|_| "Camera operation timed out")?
}
fn json_request(action: Action) -> Result<Value, String> {
    match request(action)? {
        Reply::Json(value) => Ok(value),
        _ => Err("Unexpected camera response".into()),
    }
}
pub fn devices() -> Result<Value, String> {
    json_request(Action::Devices)
}
pub fn start_preview(device: &str) -> Result<Value, String> {
    valid_id(device)?;
    json_request(Action::Start(device.into()))
}
pub fn frame(token: &str) -> Result<Value, String> {
    valid_id(token)?;
    json_request(Action::Frame(token.into()))
}
pub fn stop_preview(token: Option<&str>) -> Result<(), String> {
    {
        let mut current = PREVIEW
            .lock()
            .map_err(|_| "Camera preview state is unavailable")?;
        if token.is_some_and(|token| current.as_deref() != Some(token)) {
            return Ok(());
        }
        *current = None;
    }
    let epoch = STOP_EPOCH.fetch_add(1, Ordering::SeqCst) + 1;
    // Interrupt an outstanding sample before queueing disposal on its COM thread.
    unsafe { oris_win_camera_cancel() };
    if let Some(worker) = WORKER.get() {
        let (reply, _) = mpsc::channel();
        let _ = worker.send(Request {
            action: Action::Stop,
            epoch,
            reply,
        });
    }
    Ok(())
}
pub fn burst(device: &str) -> Result<Frames, String> {
    valid_id(device)?;
    match request(Action::Burst(device.into()))? {
        Reply::Frames(frames) => Ok(frames),
        _ => Err("Unexpected camera response".into()),
    }
}

#[derive(Default)]
struct State {
    device: Option<String>,
    token: Option<String>,
    heartbeat: Option<Instant>,
    sequence: u64,
}
impl State {
    fn close(&mut self) {
        if let Ok(mut preview) = PREVIEW.lock() {
            *preview = None;
        }
        unsafe { oris_win_camera_close() };
        self.device = None;
        self.token = None;
        self.heartbeat = None;
    }
    fn open(&mut self, device: &str) -> Result<Value, String> {
        self.close();
        if super::windows::blocked() {
            return Err(error(-8));
        }
        let id = CString::new(device).map_err(|_| "Camera identifier is invalid")?;
        let value = unsafe { super::windows::take_json(oris_win_camera_open(id.as_ptr())) }?;
        let status = value["status"].as_i64().unwrap_or(-4) as i32;
        if status != 0 {
            return Err(error(status));
        }
        PERMISSION.store(1, Ordering::Relaxed);
        self.device = value["device_id"].as_str().map(str::to_owned);
        Ok(value)
    }
    fn capture(&mut self) -> Result<Frames, String> {
        if super::windows::blocked() {
            return Err(error(-8));
        }
        let mut pointer = std::ptr::null_mut();
        let (mut width, mut height) = (0, 0);
        let code = unsafe { oris_win_camera_frame(&mut pointer, &mut width, &mut height) };
        if code != 0 {
            return Err(error(code));
        }
        if pointer.is_null() {
            return Err(error(-4));
        }
        let result = if (1..=1920).contains(&width) && (1..=1920).contains(&height) {
            let length = width as usize * height as usize * 4;
            Ok(Frames {
                bytes: unsafe { std::slice::from_raw_parts(pointer, length) }.to_vec(),
                width,
                height,
                count: 1,
            })
        } else {
            Err(error(-4))
        };
        unsafe { super::windows::ffi::oris_win_free(pointer.cast()) };
        result
    }
    fn handle(&mut self, action: Action, epoch: u64) -> Result<Reply, String> {
        if !matches!(&action, Action::Devices | Action::Stop)
            && epoch != STOP_EPOCH.load(Ordering::SeqCst)
        {
            return Err("Camera operation was cancelled".into());
        }
        match action {
            Action::Devices => {
                let value = unsafe { super::windows::take_json(oris_win_camera_devices()) }?;
                if !value.is_array() {
                    return Err(value["error"]
                        .as_str()
                        .unwrap_or("Could not enumerate cameras")
                        .into());
                }
                if value.as_array().is_some_and(Vec::is_empty) {
                    PERMISSION.store(3, Ordering::Relaxed);
                } else if PERMISSION.load(Ordering::Relaxed) == 3 {
                    PERMISSION.store(0, Ordering::Relaxed);
                }
                Ok(Reply::Json(value))
            }
            Action::Start(device) => {
                let mut value = self.open(&device)?;
                if epoch != STOP_EPOCH.load(Ordering::SeqCst) {
                    self.close();
                    return Err("Camera preview was cancelled".into());
                }
                let token = uuid::Uuid::new_v4().to_string();
                self.token = Some(token.clone());
                self.heartbeat = Some(Instant::now());
                self.sequence = 0;
                *PREVIEW.lock().map_err(|_| "Camera state is unavailable")? = Some(token.clone());
                value["session_id"] = json!(token);
                Ok(Reply::Json(value))
            }
            Action::Frame(token) => {
                let valid = self.token.as_deref() == Some(token.as_str())
                    && PREVIEW
                        .lock()
                        .map(|p| p.as_deref() == Some(token.as_str()))
                        .unwrap_or(false);
                if !valid {
                    return Ok(Reply::Json(
                        json!({"active":false,"image":null,"sequence":0,"error":null}),
                    ));
                }
                self.heartbeat = Some(Instant::now());
                let frames = match self.capture() {
                    Ok(frames) => frames,
                    Err(error) => {
                        self.close();
                        return Ok(Reply::Json(
                            json!({"active":false,"image":null,"sequence":0,"error":error}),
                        ));
                    }
                };
                let image = preview_png(frames)?;
                let active = !super::windows::blocked()
                    && epoch == STOP_EPOCH.load(Ordering::SeqCst)
                    && PREVIEW
                        .lock()
                        .map(|p| p.as_deref() == Some(token.as_str()))
                        .unwrap_or(false);
                if !active {
                    self.close();
                    return Ok(Reply::Json(
                        json!({"active":false,"image":null,"sequence":0,"error":null}),
                    ));
                }
                self.sequence += 1;
                Ok(Reply::Json(
                    json!({"active":true,"image":image,"sequence":self.sequence,"error":null}),
                ))
            }
            Action::Stop => {
                self.close();
                Ok(Reply::Json(Value::Null))
            }
            Action::Burst(device) => {
                let had_preview = self.token.is_some();
                if had_preview && self.device.as_deref() != Some(device.as_str()) {
                    return Err("Stop the current preview before using another camera".into());
                }
                if !had_preview {
                    self.open(&device)?;
                }
                let result = (|| {
                    if epoch != STOP_EPOCH.load(Ordering::SeqCst) {
                        return Err("Camera operation was cancelled".into());
                    }
                    let mut frames = self.capture()?;
                    for _ in 1..8 {
                        if epoch != STOP_EPOCH.load(Ordering::SeqCst) {
                            return Err("Camera operation was cancelled".into());
                        }
                        std::thread::sleep(Duration::from_millis(90));
                        let next = self.capture()?;
                        if next.width != frames.width || next.height != frames.height {
                            return Err(error(-4));
                        }
                        frames.bytes.extend_from_slice(&next.bytes);
                        frames.count += 1;
                    }
                    Ok(Reply::Frames(frames))
                })();
                if !had_preview || result.is_err() {
                    self.close();
                } else {
                    self.heartbeat = Some(Instant::now());
                }
                result
            }
        }
    }
}
fn work(receiver: mpsc::Receiver<Request>) {
    let mut state = State::default();
    loop {
        match receiver.recv_timeout(Duration::from_millis(200)) {
            Ok(request) => {
                let result = state.handle(request.action, request.epoch);
                let _ = request.reply.send(result);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if state.device.is_some()
            && (super::windows::blocked()
                || state
                    .heartbeat
                    .is_some_and(|time| time.elapsed() > Duration::from_secs(3)))
        {
            state.close();
        }
    }
    state.close();
}
fn preview_png(mut frame: Frames) -> Result<String, String> {
    for pixel in frame.bytes.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, frame.width as u32, frame.height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        writer
            .write_image_data(&frame.bytes)
            .map_err(|e| e.to_string())?;
    }
    Ok(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}
