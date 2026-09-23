// Keep the menu-bar indicator in sync without depending on an open React window.
use crate::app::core::Core;
use std::{sync::Arc, time::Duration};
use tauri::tray::TrayIcon;

pub fn start(core: Arc<Core>, tray: TrayIcon) {
    tauri::async_runtime::spawn(async move {
        let mut displayed = None;
        loop {
            match core.db.unspoken_count().await {
                Ok(count) if displayed != Some(count) => {
                    let pending = count > 0;
                    let previous_pending = displayed.map(|n| n > 0);
                    let icon_result = if previous_pending != Some(pending) {
                        let icon = if pending {
                            tauri::include_image!("icons/tray-pending/36x36.png")
                        } else {
                            tauri::include_image!("icons/tray/36x36.png")
                        };
                        // Apply color and template mode together to avoid a white flash.
                        tray.set_icon_with_as_template(Some(icon), !pending)
                    } else {
                        Ok(())
                    };
                    let label = if pending {
                        format!("ORIS · {count} 条消息尚未播完")
                    } else {
                        "ORIS · 暂无待播消息".into()
                    };
                    if let Err(error) = icon_result.and_then(|_| tray.set_tooltip(Some(label))) {
                        log::warn!("Could not update the tray indicator: {error}");
                    } else {
                        displayed = Some(count);
                    }
                }
                Err(error) => log::warn!("Could not read the tray queue count: {error}"),
                _ => {}
            }
            // Changes wake this task immediately. The timer also catches message expiry.
            tokio::select! {
                _ = core.tray_changed.notified() => {},
                _ = tokio::time::sleep(Duration::from_secs(1)) => {},
            }
        }
    });
}
