//! Native status menu, independent from the client window and Tauri runtime.
use std::{cell::RefCell, sync::Arc};
use tray_icon::{
    menu::{Menu, MenuEvent, MenuItem},
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};
#[derive(Clone, Copy)]
pub enum Action {
    Open,
    Check,
    Mute,
    Stop,
}
struct State {
    tray: TrayIcon,
    language: String,
    pending: bool,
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
fn menu(language: &str, development: bool) -> Result<Menu, String> {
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
    let mute = MenuItem::with_id(
        "mute",
        text(language, "静音 / 恢复播报", "Mute / resume speech"),
        true,
        None,
    );
    let stop = MenuItem::with_id(
        "stop",
        text(language, "停止后台", "Stop background"),
        true,
        None,
    );
    Menu::with_items(&[&open, &check, &mute, &stop])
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
        "mute" => menus(Action::Mute),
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
        {
            callback(Action::Open);
        }
    }));
    let tray = TrayIconBuilder::new()
        .with_id("oris-service")
        .with_menu(Box::new(menu(language, development)?))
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
            language: language.into(),
            pending: false,
            development,
        })
    });
    Ok(())
}
pub fn update(language: &str, count: u64) -> Result<(), String> {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let state = state.as_mut().ok_or("Status icon is not ready")?;
        if state.language != language {
            state
                .tray
                .set_menu(Some(Box::new(menu(language, state.development)?)));
            state.language = language.into();
        }
        if state.pending != (count > 0) {
            state
                .tray
                .set_icon_with_as_template(Some(icon(count > 0)?), count == 0)
                .map_err(|_| "Cannot update status icon")?;
            state.pending = count > 0;
        }
        let label = if state.development {
            format!("ORIS QA · {count}")
        } else if language == "en" {
            format!("ORIS · {count} messages not fully spoken")
        } else {
            format!("ORIS · {count} 条消息尚未播完")
        };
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
