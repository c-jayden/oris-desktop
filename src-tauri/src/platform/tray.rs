//! Native status menu, independent from the client window and Tauri runtime.
use std::{cell::RefCell, sync::Arc};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};
#[derive(Clone, Copy)]
pub enum Action {
    Open,
    Check,
    Pause,
    Skip,
    ReplayLast,
    Mute,
    Mute30m,
    Mute1h,
    MuteToday,
    Stop,
}
#[derive(Clone, PartialEq, Eq)]
pub struct TrayStatus {
    pub language: String,
    pub count: u64,
    pub status_line: String,
    pub active_playback: bool,
    pub paused: bool,
    pub muted: bool,
}
struct State {
    tray: TrayIcon,
    status: TrayStatus,
    development: bool,
}
thread_local! {static STATE:RefCell<Option<State>>=const{RefCell::new(None)};}
fn text(language: &str, zh: &str, en: &str) -> String {
    if language == "en" {
        en.into()
    } else {
        zh.into()
    }
}
fn menu(status: &TrayStatus, development: bool) -> Result<Menu, String> {
    let language = &status.language;
    let summary = MenuItem::with_id("status", &status.status_line, false, None);
    let open = MenuItem::with_id(
        "show",
        text(
            language,
            if development {
                "打开 ORIS（隔离测试）"
            } else {
                "打开 ORIS"
            },
            if development {
                "Open ORIS (isolated test)"
            } else {
                "Open ORIS"
            },
        ),
        true,
        None,
    );
    let check = MenuItem::with_id(
        "check",
        text(language, "检查消息并播报", "Check messages and speak"),
        true,
        None,
    );
    let pause = MenuItem::with_id(
        "pause",
        if status.paused {
            text(language, "继续播报", "Resume speech")
        } else {
            text(language, "暂停播报", "Pause speech")
        },
        status.active_playback || status.paused,
        None,
    );
    let skip = MenuItem::with_id(
        "skip",
        text(language, "跳过当前播报", "Skip current speech"),
        status.active_playback,
        None,
    );
    let mute = MenuItem::with_id(
        "mute",
        if status.muted {
            text(language, "取消静音并恢复播报", "Unmute and resume speech")
        } else {
            text(language, "静音", "Mute")
        },
        true,
        None,
    );
    let mute_30m = MenuItem::with_id(
        "mute_30m",
        text(language, "30 分钟", "For 30 minutes"),
        true,
        None,
    );
    let mute_1h = MenuItem::with_id(
        "mute_1h",
        text(language, "1 小时", "For 1 hour"),
        true,
        None,
    );
    let mute_today = MenuItem::with_id(
        "mute_today",
        text(language, "直到今天结束", "Until end of today"),
        true,
        None,
    );
    let temp_mute = Submenu::with_items(
        text(language, "临时静音", "Mute temporarily"),
        true,
        &[&mute_30m, &mute_1h, &mute_today],
    )
    .map_err(|_| "Cannot construct temporary mute submenu".to_string())?;
    let stop = MenuItem::with_id(
        "stop",
        text(language, "停止后台", "Stop background"),
        true,
        None,
    );
    let sep1 = PredefinedMenuItem::separator();
    let sep2 = PredefinedMenuItem::separator();
    let sep3 = PredefinedMenuItem::separator();
    Menu::with_items(&[
        &summary, &sep1, &open, &check, &pause, &skip, &sep2, &mute, &temp_mute, &sep3, &stop,
    ])
    .map_err(|_| "Cannot construct native status menu".into())
}
fn icon(pending: bool) -> Result<Icon, String> {
    let bytes: &[u8] = if pending {
        include_bytes!("../../icons/tray-pending/36x36.png")
    } else {
        include_bytes!("../../icons/tray/36x36.png")
    };
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|_| "Invalid tray image")?;
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|_| "Cannot decode tray image")?;
    let input = &buffer[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => input.to_vec(),
        png::ColorType::Rgb => input
            .chunks_exact(3)
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => input
            .chunks_exact(2)
            .flat_map(|pixel| [pixel[0], pixel[0], pixel[0], pixel[1]])
            .collect(),
        png::ColorType::Grayscale => input
            .iter()
            .flat_map(|pixel| [*pixel, *pixel, *pixel, 255])
            .collect(),
        _ => return Err("Unsupported tray image format".into()),
    };
    Icon::from_rgba(rgba, info.width, info.height).map_err(|_| "Invalid tray image geometry".into())
}
pub fn initialize(
    language: &str,
    development: bool,
    callback: Arc<dyn Fn(Action) + Send + Sync>,
) -> Result<(), String> {
    let menus = callback.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| match event.id.as_ref() {
        "show" => menus(Action::Open),
        "check" => menus(Action::Check),
        "pause" => menus(Action::Pause),
        "skip" => menus(Action::Skip),
        "mute" => menus(Action::Mute),
        "mute_30m" => menus(Action::Mute30m),
        "mute_1h" => menus(Action::Mute1h),
        "mute_today" => menus(Action::MuteToday),
        "stop" => menus(Action::Stop),
        _ => {}
    }));
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if cfg!(target_os = "macos")
            && matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            )
            || cfg!(target_os = "windows")
                && matches!(
                    event,
                    TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    }
                )
        {
            callback(Action::Open);
        }
    }));
    let initial = TrayStatus {
        language: language.into(),
        count: 0,
        status_line: text(language, "状态：就绪", "Status: Ready"),
        active_playback: false,
        paused: false,
        muted: false,
    };
    let tray = TrayIconBuilder::new()
        .with_id("oris-service")
        .with_menu(Box::new(menu(&initial, development)?))
        .with_icon(icon(false)?)
        .with_icon_as_template(true)
        .with_menu_on_left_click(!cfg!(target_os = "macos"))
        .with_tooltip(if development {
            "ORIS — isolated Service test"
        } else {
            "ORIS"
        })
        .build()
        .map_err(|_| "Native status icon unavailable")?;
    STATE.with(|state| {
        *state.borrow_mut() = Some(State {
            tray,
            status: initial,
            development,
        })
    });
    Ok(())
}
pub fn update(next: TrayStatus) -> Result<(), String> {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let state = state.as_mut().ok_or("Status icon is not ready")?;
        let menu_changed = state.status.language != next.language
            || state.status.status_line != next.status_line
            || state.status.active_playback != next.active_playback
            || state.status.paused != next.paused
            || state.status.muted != next.muted;
        if menu_changed {
            state
                .tray
                .set_menu(Some(Box::new(menu(&next, state.development)?)));
        }
        if (state.status.count > 0) != (next.count > 0) {
            state
                .tray
                .set_icon_with_as_template(Some(icon(next.count > 0)?), next.count == 0)
                .map_err(|_| "Cannot update status icon")?;
        }
        let label = if state.development {
            format!("ORIS QA · {}", next.count)
        } else if next.language == "en" {
            format!("ORIS · {} · {} pending", next.status_line, next.count)
        } else {
            format!("ORIS · {} · {} 条尚未播完", next.status_line, next.count)
        };
        state.status = next;
        state
            .tray
            .set_tooltip(Some(label))
            .map_err(|_| "Cannot update status tooltip".into())
    })
}
pub fn shutdown() {
    STATE.with(|state| {
        state.borrow_mut().take();
    });
}
