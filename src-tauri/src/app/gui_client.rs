//! GUI-side transport only. No business database, credentials store or workers.
use crate::control::shared_client::SharedClient;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tauri::{Emitter, Manager};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct WindowState {
    pub visible: bool,
    pub focused: bool,
    pub minimized: bool,
}
#[derive(Clone)]
struct PreviewConnection {
    owner: Arc<SharedClient>,
    frames: Arc<SharedClient>,
    session: String,
    capability: String,
}
pub struct GuiClient {
    pub data_dir: PathBuf,
    connection: tokio::sync::Mutex<Option<Arc<SharedClient>>>,
    preview: Mutex<Option<PreviewConnection>>,
    revision: Mutex<Option<u64>>,
    pending: Mutex<HashMap<String, String>>,
    window: Mutex<WindowState>,
    subscribed: AtomicBool,
    subscription_changed: tokio::sync::Notify,
}
impl GuiClient {
    pub fn new(data_dir: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            data_dir,
            connection: tokio::sync::Mutex::new(None),
            preview: Mutex::new(None),
            revision: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            window: Mutex::new(WindowState::default()),
            subscribed: AtomicBool::new(false),
            subscription_changed: tokio::sync::Notify::new(),
        })
    }
    pub fn window(&self, state: WindowState) -> bool {
        let mut current = self
            .window
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let changed = *current != state;
        *current = state;
        drop(current);
        if !state.visible || state.minimized {
            self.preview
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .take();
        }
        changed
    }
    async fn connection(&self) -> Result<Arc<SharedClient>, String> {
        let mut current = self.connection.lock().await;
        if let Some(client) = current.as_ref().filter(|client| client.connected()) {
            return Ok(client.clone());
        }
        self.preview
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        let client = Arc::new(SharedClient::connect_gui(&self.data_dir).await?);
        *self
            .revision
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = None;
        let state = *self
            .window
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        client.call("gui.heartbeat",json!({"visible":state.visible,"focused":state.focused,"minimized":state.minimized}),None,None).await?;
        *current = Some(client.clone());
        Ok(client)
    }
    pub async fn heartbeat(&self) -> Result<(), String> {
        let client = self.connection().await?;
        let state = *self
            .window
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        client.call("gui.heartbeat",json!({"visible":state.visible,"focused":state.focused,"minimized":state.minimized}),None,None).await.map(|_|())
    }
    pub async fn guard(&self) -> Result<(), String> {
        self.connection()
            .await?
            .call("settings.get", json!({}), None, None)
            .await
            .map(|_| ())
    }
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.call_revision(method, params, None).await
    }
    pub async fn call_revision(
        &self,
        method: &str,
        params: Value,
        revision: Option<u64>,
    ) -> Result<Value, String> {
        // Establish the invalidation watermark before the initial state query.
        if method == "get_snapshot" && !self.subscribed.load(Ordering::SeqCst) {
            let notified = self.subscription_changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if !self.subscribed.load(Ordering::SeqCst) {
                let _ = tokio::time::timeout(Duration::from_secs(3), notified).await;
            }
            if !self.subscribed.load(Ordering::SeqCst) {
                return Err(
                    "Service subscription unavailable; start the background service explicitly"
                        .into(),
                );
            }
        }
        let client = self.connection().await?;
        if method == "get_camera_frame" {
            let preview = self
                .preview
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone()
                .filter(|preview| {
                    Arc::ptr_eq(&preview.owner, &client) && params["session_id"] == preview.session
                })
                .ok_or("Preview session is unavailable")?;
            let visible = || {
                let state = *self
                    .window
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                state.visible && !state.minimized
            };
            if !visible() {
                return Err("Preview window is hidden".into());
            }
            let result = preview
                .frames
                .call(
                    "preview.frame",
                    json!({"session_id":preview.session,"capability":preview.capability}),
                    None,
                    None,
                )
                .await;
            if result.is_err() {
                let mut current = self
                    .preview
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if current
                    .as_ref()
                    .is_some_and(|current| current.session == preview.session)
                {
                    current.take();
                }
            }
            if !visible()
                || !self
                    .preview
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .as_ref()
                    .is_some_and(|current| {
                        current.session == preview.session && Arc::ptr_eq(&current.owner, &client)
                    })
            {
                return Err("Preview authority changed during capture".into());
            }
            return result;
        }
        let expected = if matches!(
            method,
            "update_settings" | "clear_environment_override" | "adopt_legacy_theme"
        ) {
            Some(
                revision
                    .or(*self
                        .revision
                        .lock()
                        .unwrap_or_else(|error| error.into_inner()))
                    .ok_or("Reload settings before saving")?,
            )
        } else {
            revision.or_else(|| match method {
                "save_source" => params["source"]["revision"].as_u64(),
                "save_automation" => params["rule"]["revision"].as_u64(),
                "mail_setup" if params["save"] == true => params["draft"]["revision"].as_u64(),
                _ => None,
            })
        };
        let mutation = !method.starts_with("get_")
            && !method.starts_with("messages.")
            && method != "automations.run"
            && !matches!(
                method,
                "unlock_history"
                    | "lock_history"
                    | "unlock_history_face"
                    | "start_camera_preview"
                    | "stop_camera_preview"
            );
        let signature = crate::domain::operation::fingerprint(method, &json!([params, expected]));
        let key = if mutation {
            Some(
                self.pending
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .entry(signature.clone())
                    .or_insert_with(|| uuid::Uuid::new_v4().to_string())
                    .clone(),
            )
        } else {
            None
        };
        let wire_method = match method {
            "get_snapshot" => "workspace.get",
            "start_camera_preview" => "preview.start",
            _ => method,
        };
        let response = client
            .call(wire_method, params, key.as_deref(), expected)
            .await;
        let uncertain = response.as_ref().err().is_some_and(|error| {
            error.starts_with("Service connection")
                || error.starts_with("Control response")
                || error.starts_with("outcome_unknown")
        });
        if !uncertain {
            self.pending
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .remove(&signature);
        }
        if matches!(method, "stop_camera_preview" | "lock_history") {
            self.preview
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .take();
        }
        let mut value = response?;
        if value.get("operation").is_some() {
            if let Some(result) = value.get_mut("value") {
                value = result.take();
            } else {
                return Err(format!("Operation {} is {}; its one-time response is unavailable. Refresh state before requesting a new action.",value["operation"]["id"].as_str().unwrap_or("unknown"),value["operation"]["state"].as_str().unwrap_or("unknown")));
            }
        }
        if method == "start_camera_preview" {
            let session = value["session"]["session_id"]
                .as_str()
                .ok_or("Preview startup returned no session")?
                .to_owned();
            let capability = value["capability"]
                .as_str()
                .ok_or("Preview startup returned no capability")?
                .to_owned();
            let frames = match SharedClient::connect(&self.data_dir).await {
                Ok(frames) => Arc::new(frames),
                Err(error) => {
                    let _ = client
                        .call(
                            "stop_camera_preview",
                            json!({"session_id":session}),
                            None,
                            None,
                        )
                        .await;
                    return Err(error);
                }
            };
            let state = *self
                .window
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if !state.visible || state.minimized {
                let _ = client
                    .call(
                        "stop_camera_preview",
                        json!({"session_id":session}),
                        None,
                        None,
                    )
                    .await;
                return Err("Preview window is hidden".into());
            }
            *self
                .preview
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = Some(PreviewConnection {
                owner: client.clone(),
                frames,
                session,
                capability,
            });
            value = value
                .get_mut("session")
                .ok_or("Preview startup returned no session")?
                .take();
        }
        if matches!(
            method,
            "stop_camera_preview" | "lock_history" | "configure_history_password"
        ) {
            self.preview
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .take();
        }
        if method == "get_snapshot" {
            *self
                .revision
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = value["settings_revision"].as_u64();
        }
        if matches!(method, "update_settings" | "adopt_legacy_theme") {
            let mut revision = self
                .revision
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if *revision == expected {
                *revision = None;
            }
        }
        Ok(value)
    }
    pub fn start(self: &Arc<Self>, app: tauri::AppHandle) {
        let owner = self.clone();
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                let connected = SharedClient::connect(&owner.data_dir).await;
                if let Ok(client) = connected {
                    if let Ok(watermark) =
                        client.call("events.subscribe", json!({}), None, None).await
                    {
                        let boot = watermark["boot_id"].clone();
                        let mut seq = watermark["seq"].as_u64().unwrap_or(0);
                        owner.subscribed.store(true, Ordering::SeqCst);
                        owner.subscription_changed.notify_waiters();
                        let _ = handle.emit("oris:changed", json!({"resync_required":true}));
                        loop {
                            match client.call("events.next", json!({}), None, None).await {
                                Ok(value) if value["resync_required"] == true => break,
                                Ok(value) => {
                                    if !value["event"].is_null() {
                                        let event = &value["event"];
                                        let next = event["seq"].as_u64().unwrap_or(0);
                                        if event["boot_id"] != boot || next != seq + 1 {
                                            break;
                                        }
                                        seq = next;
                                        let _ = handle.emit("oris:changed", event);
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                    }
                }
                owner.subscribed.store(false, Ordering::SeqCst);
                let _ = handle.emit("oris:changed", json!({"connection_lost":true}));
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        });
        let owner = self.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                if let Some(window) = app.get_webview_window("main") {
                    owner.window(WindowState {
                        visible: window.is_visible().unwrap_or(false),
                        focused: window.is_focused().unwrap_or(false),
                        minimized: window.is_minimized().unwrap_or(true),
                    });
                }
                let _ = owner.heartbeat().await;
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        });
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::control::protocol;
    use std::os::unix::fs::PermissionsExt;
    async fn request(stream: &mut tokio::net::UnixStream) -> Value {
        serde_json::from_slice(&protocol::read(stream).await.unwrap().unwrap()).unwrap()
    }
    async fn reply(stream: &mut tokio::net::UnixStream, request: &Value, result: Value) {
        protocol::write(
            stream,
            &json!({"jsonrpc":"2.0","id":request["id"],"result":result}),
        )
        .await
        .unwrap();
    }
    #[tokio::test]
    async fn legacy_theme_keeps_the_opening_revision_even_when_the_native_cache_is_newer() {
        let directory = tempfile::tempdir().unwrap();
        let control = directory.path().join("control");
        std::fs::create_dir(&control).unwrap();
        std::fs::set_permissions(&control, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(
            control.join("owner.token"),
            "private-owner-fixture-with-sufficient-length",
        )
        .unwrap();
        std::fs::set_permissions(
            control.join("owner.token"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        let listener = tokio::net::UnixListener::bind(control.join("owner.sock")).unwrap();
        let peer = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let auth = request(&mut stream).await;
            reply(&mut stream, &auth, json!({"authenticated":true})).await;
            let heartbeat = request(&mut stream).await;
            reply(&mut stream, &heartbeat, json!({})).await;
            for revision in [7, 8] {
                let input = request(&mut stream).await;
                assert_eq!(input["method"], "adopt_legacy_theme");
                assert_eq!(input["expected_revision"], revision);
                assert!(input["request_key"].is_string());
                reply(&mut stream, &input, Value::Null).await;
            }
        });
        let gui = GuiClient::new(directory.path().to_owned());
        gui.connection().await.unwrap();
        *gui.revision.lock().unwrap() = Some(8);
        assert!(gui
            .call_revision("adopt_legacy_theme", json!({"theme":"dark"}), Some(7))
            .await
            .unwrap()
            .is_null());
        assert_eq!(*gui.revision.lock().unwrap(), Some(8));
        gui.call("adopt_legacy_theme", json!({"theme":"dark"}))
            .await
            .unwrap();
        assert_eq!(*gui.revision.lock().unwrap(), None);
        peer.await.unwrap();
    }
    #[tokio::test]
    async fn preview_uses_an_independent_connection_and_never_returns_its_capability_to_webview() {
        let directory = tempfile::tempdir().unwrap();
        let control = directory.path().join("control");
        std::fs::create_dir(&control).unwrap();
        std::fs::set_permissions(&control, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(
            control.join("owner.token"),
            "private-owner-fixture-with-sufficient-length",
        )
        .unwrap();
        std::fs::set_permissions(
            control.join("owner.token"),
            std::fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        let listener = tokio::net::UnixListener::bind(control.join("owner.sock")).unwrap();
        let release = Arc::new(tokio::sync::Notify::new());
        let send_frame = release.clone();
        let (ready, waiting) = tokio::sync::oneshot::channel();
        let peer = tokio::spawn(async move {
            let (mut owner, _) = listener.accept().await.unwrap();
            let auth = request(&mut owner).await;
            reply(&mut owner, &auth, json!({"authenticated":true})).await;
            let heartbeat = request(&mut owner).await;
            assert_eq!(heartbeat["method"], "gui.heartbeat");
            reply(&mut owner, &heartbeat, json!({})).await;
            let start = request(&mut owner).await;
            assert_eq!(start["method"], "preview.start");
            reply(&mut owner,&start,json!({"session":{"session_id":"fixture-preview"},"capability":"private-preview-capability"})).await;
            let (mut frames, _) = listener.accept().await.unwrap();
            let auth = request(&mut frames).await;
            reply(&mut frames, &auth, json!({"authenticated":true})).await;
            let frame = request(&mut frames).await;
            assert_eq!(frame["method"], "preview.frame");
            assert_eq!(frame["params"]["capability"], "private-preview-capability");
            ready.send(()).unwrap();
            let control = request(&mut owner).await;
            assert_eq!(control["method"], "get_permissions");
            reply(&mut owner, &control, json!({"fixture_control":true})).await;
            send_frame.notified().await;
            reply(
                &mut frames,
                &frame,
                json!({"active":true,"image":"x".repeat(500000),"sequence":1}),
            )
            .await;
            assert!(protocol::read(&mut frames).await.unwrap().is_none());
            let control = request(&mut owner).await;
            reply(&mut owner, &control, json!({"fixture_control":true})).await;
        });
        let gui = GuiClient::new(directory.path().to_owned());
        gui.window(WindowState {
            visible: true,
            focused: true,
            minimized: false,
        });
        let start = gui.call("start_camera_preview", json!({})).await.unwrap();
        assert_eq!(start, json!({"session_id":"fixture-preview"}));
        assert!(!start.to_string().contains("capability"));
        let owned = gui.clone();
        let frame = tokio::spawn(async move {
            owned
                .call("get_camera_frame", json!({"session_id":"fixture-preview"}))
                .await
        });
        waiting.await.unwrap();
        let control = tokio::time::timeout(
            Duration::from_secs(2),
            gui.call("get_permissions", json!({})),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(control["fixture_control"], true);
        assert!(!frame.is_finished());
        release.notify_one();
        assert_eq!(
            frame.await.unwrap().unwrap()["image"]
                .as_str()
                .unwrap()
                .len(),
            500000
        );
        gui.window(WindowState {
            visible: false,
            focused: false,
            minimized: true,
        });
        assert!(gui
            .call("get_camera_frame", json!({"session_id":"fixture-preview"}))
            .await
            .is_err());
        assert_eq!(
            gui.call("get_permissions", json!({})).await.unwrap()["fixture_control"],
            true
        );
        peer.await.unwrap();
    }
}
