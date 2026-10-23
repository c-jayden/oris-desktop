//! A native main-thread window/message loop, independent of Tauri/WebView.
use std::{
    collections::VecDeque,
    marker::PhantomData,
    ptr,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::WindowsAndMessaging::*,
};
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            ::windows::Win32::System::WinRT::RoUninitialize();
        }
    }
}
type Task = Box<dyn FnOnce() + Send>;
struct Dispatcher {
    window: usize,
    thread: u32,
    closing: AtomicBool,
    destroyed: AtomicBool,
    tasks: Mutex<VecDeque<Task>>,
    ending: Mutex<Arc<dyn Fn() + Send + Sync>>,
}
static DISPATCHER: OnceLock<Arc<Dispatcher>> = OnceLock::new();
const TASK: u32 = WM_APP + 61;
const STOP: u32 = WM_APP + 62;
const MAX_PENDING: usize = 256;
fn guarded(task: impl FnOnce()) {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(task)).is_err() {
        log::error!("WINDOWS_MAIN_TASK_PANIC; detail=redacted");
    }
}
unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        TASK => {
            if let Some(dispatcher) = DISPATCHER
                .get()
                .filter(|value| value.window == window as usize)
            {
                let task = dispatcher
                    .tasks
                    .lock()
                    .ok()
                    .and_then(|mut tasks| tasks.pop_front());
                if !dispatcher.closing.load(Ordering::SeqCst) {
                    if let Some(task) = task {
                        guarded(task);
                    }
                }
            }
            return 0;
        }
        STOP => {
            DestroyWindow(window);
            return 0;
        }
        WM_TIMER => {
            if DISPATCHER.get().is_some_and(|value| {
                value.window == window as usize && value.closing.load(Ordering::SeqCst)
            }) {
                DestroyWindow(window);
            }
            return 0;
        }
        WM_QUERYENDSESSION => return 1,
        WM_ENDSESSION if wparam != 0 => {
            end_session();
            return 0;
        }
        WM_CLOSE => {
            end_session();
            return 0;
        }
        WM_DESTROY => {
            if let Some(dispatcher) = DISPATCHER
                .get()
                .filter(|value| value.window == window as usize)
            {
                dispatcher.destroyed.store(true, Ordering::SeqCst);
                dispatcher.closing.store(true, Ordering::SeqCst);
                if let Ok(mut tasks) = dispatcher.tasks.lock() {
                    tasks.clear();
                }
            }
            PostQuitMessage(0);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(window, message, wparam, lparam)
}
fn end_session() {
    if let Some(callback) = DISPATCHER
        .get()
        .and_then(|value| value.ending.lock().ok().map(|value| value.clone()))
    {
        guarded(move || callback());
    }
}
/// Main-thread-only owner. Dispatcher handles can travel; native UI objects cannot.
pub struct EventLoop {
    window: HWND,
    _apartment: Apartment,
    _main_only: PhantomData<Rc<()>>,
}
impl EventLoop {
    pub fn prepare(ending: Arc<dyn Fn() + Send + Sync>) -> Result<Self, String> {
        super::windows_security::current_identity()?;
        if unsafe {
            ::windows::Win32::System::WinRT::RoInitialize(
                ::windows::Win32::System::WinRT::RO_INIT_SINGLETHREADED,
            )
        }
        .is_err()
        {
            return Err("Native UI requires its own STA apartment".into());
        }
        let apartment = Apartment;
        if DISPATCHER.get().is_some() {
            return Err("Native event loop already initialized".into());
        }
        let instance = unsafe { GetModuleHandleW(ptr::null()) };
        if instance.is_null() {
            return Err("Service module identity unavailable".into());
        }
        let name: Vec<u16> = "ORISIndependentSessionHostV1"
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            ..Default::default()
        };
        if unsafe { RegisterClassW(&class) } == 0 {
            return Err("Cannot register native Service window".into());
        }
        // A hidden top-level window receives logoff/end-session broadcasts. This
        // is not a WebView or a message-only window. Posted tasks carry no pointers.
        let window = unsafe {
            CreateWindowExW(
                0,
                name.as_ptr(),
                name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                ptr::null(),
            )
        };
        if window.is_null() {
            return Err("Cannot create native Service window".into());
        }
        let dispatcher = Arc::new(Dispatcher {
            window: window as usize,
            thread: unsafe { GetCurrentThreadId() },
            closing: AtomicBool::new(false),
            destroyed: AtomicBool::new(false),
            tasks: Mutex::new(VecDeque::new()),
            ending: Mutex::new(ending),
        });
        if DISPATCHER.set(dispatcher).is_err() {
            unsafe {
                DestroyWindow(window);
            }
            return Err("Native dispatcher already exists".into());
        }
        if unsafe { SetTimer(window, 61, 250, None) } == 0 {
            unsafe {
                DestroyWindow(window);
            }
            return Err("Cannot install native shutdown watchdog".into());
        }
        Ok(Self {
            window,
            _apartment: apartment,
            _main_only: PhantomData,
        })
    }
    pub fn run(&self) -> Result<(), String> {
        let mut message = MSG::default();
        loop {
            let result = unsafe { GetMessageW(&mut message, ptr::null_mut(), 0, 0) };
            if result == 0 {
                return Ok(());
            }
            if result < 0 {
                return Err("Windows Service message loop failed".into());
            }
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}
impl Drop for EventLoop {
    fn drop(&mut self) {
        // Always release shell objects on their creating thread, including an early
        // message-loop error or a startup failure before the loop starts.
        crate::app::shortcuts::shutdown();
        super::tray::shutdown();
        if unsafe { IsWindow(self.window) } != 0 {
            unsafe {
                DestroyWindow(self.window);
            }
        }
    }
}
pub fn set_end_action(callback: Arc<dyn Fn() + Send + Sync>) -> Result<(), String> {
    let dispatcher = DISPATCHER.get().ok_or("Native dispatcher unavailable")?;
    *dispatcher
        .ending
        .lock()
        .map_err(|_| "Native callback state unavailable")? = callback;
    Ok(())
}
pub fn on_main() -> bool {
    DISPATCHER
        .get()
        .is_some_and(|value| value.thread == unsafe { GetCurrentThreadId() })
}
pub fn dispatch(task: Task) -> Result<(), String> {
    let dispatcher = DISPATCHER.get().ok_or("Native dispatcher unavailable")?;
    let mut tasks = dispatcher
        .tasks
        .lock()
        .map_err(|_| "Native dispatch queue unavailable")?;
    if dispatcher.closing.load(Ordering::SeqCst) || tasks.len() >= MAX_PENDING {
        return Err("Native dispatch queue stopped or full".into());
    }
    tasks.push_back(task);
    if unsafe { PostMessageW(dispatcher.window as HWND, TASK, 0, 0) } == 0 {
        tasks.pop_back();
        return Err("Cannot wake native Service window".into());
    }
    Ok(())
}
pub fn stop() -> Result<(), String> {
    let dispatcher = DISPATCHER.get().ok_or("Native dispatcher unavailable")?;
    if dispatcher.destroyed.load(Ordering::SeqCst) {
        return Ok(());
    }
    dispatcher.closing.store(true, Ordering::SeqCst);
    if unsafe { PostMessageW(dispatcher.window as HWND, STOP, 0, 0) } == 0 {
        return Err("Cannot stop native Service message loop".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "requires an isolated interactive Windows desktop; native runtime is not cross-typecheck acceptance"]
    fn tasks_run_on_the_owner_thread_and_shutdown_is_independent_of_gui() {
        use super::*;
        let event_loop = EventLoop::prepare(Arc::new(|| {
            let _ = stop();
        }))
        .unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            dispatch(Box::new(move || {
                send.send(on_main()).unwrap();
                stop().unwrap();
            }))
            .unwrap()
        })
        .join()
        .unwrap();
        event_loop.run().unwrap();
        assert!(receive.recv().unwrap());
        assert!(dispatch(Box::new(|| {})).is_err());
    }
}
