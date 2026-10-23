use super::{
    dispatch,
    events::Events,
    framed_writer::FramedWriter,
    protocol::{self, Request},
};
use crate::{
    app::{
        context::{self, Call, Session, SessionEnd},
        core::Core,
    },
    storage::db::operations::{self, Claim},
};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::{broadcast, watch, Mutex, Semaphore},
};

pub struct Server {
    pub core: Arc<Core>,
    pub events: Arc<Events>,
    pub token: String,
    pub stop: watch::Sender<bool>,
    pub workers_enabled: bool,
    pub leases: Arc<super::leases::Leases>,
    pub preview_control: tokio::sync::Mutex<()>,
    pub request_slots: Arc<Semaphore>,
    pub safety_slots: Arc<Semaphore>,
    pub requests: crate::app::tasks::BackgroundTasks,
    pub preview_slots: Arc<Semaphore>,
}

fn error(id: Value, code: &'static str, message: &'static str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
fn same_token(expected: &str, supplied: &str) -> bool {
    let mut difference = expected.len() ^ supplied.len();
    for (i, byte) in expected.bytes().enumerate() {
        difference |= (byte ^ supplied.as_bytes().get(i).copied().unwrap_or(0)) as usize;
    }
    difference == 0
}
fn public(method: &str) -> bool {
    matches!(
        method,
        "get_snapshot"
            | "get_permissions"
            | "unlock_history"
            | "lock_history"
            | "unlock_history_face"
            | "set_muted"
            | "player_action"
            | "check_and_speak"
            | "presence_action"
    )
}
fn ephemeral(method: &str) -> bool {
    matches!(
        method,
        "unlock_history"
            | "lock_history"
            | "unlock_history_face"
            | "get_camera_frame"
            | "stop_camera_preview"
            | "start_camera_preview"
    )
}
fn read(method: &str) -> bool {
    method.starts_with("get_")
}

fn configuration_expectation(
    request: &Request,
) -> Result<Option<context::Expectation>, (&'static str, &'static str)> {
    let params = &request.params;
    let (kind, id, embedded) = match request.method.as_str() {
        "save_secret" | "remove_secret" | "secrets.set" | "secrets.remove" => (
            "credential",
            params["name"]
                .as_str()
                .filter(|name| matches!(*name, "minimax" | "summary")),
            None,
        ),
        "save_source" => (
            "source",
            params["source"]["id"].as_str(),
            params["source"]["revision"].as_u64(),
        ),
        "mail_setup" if params["save"] == true => (
            "source",
            params["draft"]["id"].as_str(),
            params["draft"]["revision"].as_u64(),
        ),
        "rotate_source_token" | "delete_source" => ("source", params["id"].as_str(), None),
        "save_sms_topics" => ("source", params["source_id"].as_str(), None),
        "save_notification_apps" if params["source_id"].is_string() => {
            ("source", params["source_id"].as_str(), None)
        }
        "save_automation"
            if params["rule"]["id"]
                .as_str()
                .is_some_and(|id| !id.is_empty()) =>
        {
            (
                "automation_rule",
                params["rule"]["id"].as_str(),
                params["rule"]["revision"].as_u64(),
            )
        }
        "delete_automation" => ("automation_rule", params["id"].as_str(), None),
        _ => return Ok(None),
    };
    let id = id
        .filter(|id| !id.is_empty() && id.len() <= 128)
        .ok_or(("invalid_params", "Configuration ID required"))?;
    let revision = request.expected_revision.or(embedded).ok_or((
        "revision_required",
        "Read the configuration and supply its draft revision before saving",
    ))?;
    if embedded.is_some_and(|embedded| embedded != revision) {
        return Err(("invalid_params", "Conflicting configuration revisions"));
    }
    Ok(Some(context::Expectation {
        kind: kind.into(),
        id: id.into(),
        revision,
    }))
}

struct OperationOutcome {
    core: Arc<Core>,
    id: Option<String>,
}
impl Drop for OperationOutcome {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            self.core.db.abandon_operation(id);
        }
    }
}

impl Server {
    async fn cleanup(&self, id: uuid::Uuid) {
        self.core.runtime.lock().await.history.revoke_connection(id);
        if let Some(session) = self.leases.disconnect(id) {
            let _ = crate::platform::camera::stop_preview(Some(&session));
        }
    }
    pub async fn connection<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
        self: &Arc<Self>,
        stream: S,
    ) {
        let id = uuid::Uuid::new_v4();
        let live = Arc::new(AtomicBool::new(true));
        let _end = SessionEnd(Session::new(id, live.clone()));
        let _ = self.serve(stream, id, live.clone()).await;
        live.store(false, Ordering::SeqCst);
        self.cleanup(id).await;
    }
    async fn serve<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
        self: &Arc<Self>,
        mut stream: S,
        id: uuid::Uuid,
        live: Arc<AtomicBool>,
    ) -> std::io::Result<()> {
        let first = tokio::time::timeout(Duration::from_secs(3), protocol::read(&mut stream))
            .await
            .map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::TimedOut, "Authentication timeout")
            })??;
        let request = first
            .as_deref()
            .and_then(|frame| serde_json::from_slice::<Request>(frame).ok())
            .filter(|request| request.validate().is_ok());
        let Some(request) = request else {
            return Ok(());
        };
        if request.method != "session.authenticate"
            || !request.params.as_object().is_some_and(|p| p.len() == 1)
            || !request.params["token"]
                .as_str()
                .is_some_and(|token| same_token(&self.token, token))
        {
            protocol::write(
                &mut stream,
                &error(
                    request.id.clone(),
                    "unauthenticated",
                    "Local credentials required",
                ),
            )
            .await?;
            return Ok(());
        }
        protocol::write(
            &mut stream,
            &json!({"jsonrpc":"2.0","id":request.id,"result":{"authenticated":true,"protocol":1}}),
        )
        .await?;
        let (mut reader, writer) = tokio::io::split(stream);
        let writer = Arc::new(FramedWriter::new(writer));
        let mut failure = writer.failures();
        let subscription = Arc::new(Mutex::new(None));
        let slots = Arc::new(Semaphore::new(8));
        let preview_slots = Arc::new(Semaphore::new(1));
        let safety = Arc::new(Semaphore::new(2));
        loop {
            let frame = tokio::select! {biased;_=failure.changed()=>return Ok(()),frame=tokio::time::timeout(Duration::from_secs(1800),protocol::read(&mut reader))=>frame.map_err(|_|std::io::Error::new(std::io::ErrorKind::TimedOut,"Connection expired"))??};
            let Some(frame) = frame else {
                return Ok(());
            };
            let request = serde_json::from_slice::<Request>(&frame)
                .ok()
                .filter(|request| request.validate().is_ok());
            let Some(request) = request else {
                writer
                    .send(&error(
                        Value::Null,
                        "invalid_request",
                        "Invalid control request",
                    ))
                    .await?;
                return Ok(());
            };
            let urgent = matches!(
                request.method.as_str(),
                "set_muted"
                    | "player_action"
                    | "stop_camera_preview"
                    | "gui.heartbeat"
                    | "lock_history"
                    | "service.stop"
                    | "operations.cancel"
            );
            let permits = if request.method == "preview.frame" {
                (
                    preview_slots.clone().try_acquire_owned(),
                    self.preview_slots.clone().try_acquire_owned(),
                )
            } else if urgent {
                (
                    safety.clone().try_acquire_owned(),
                    self.safety_slots.clone().try_acquire_owned(),
                )
            } else {
                (
                    slots.clone().try_acquire_owned(),
                    self.request_slots.clone().try_acquire_owned(),
                )
            };
            let (Ok(local), Ok(global)) = permits else {
                writer
                    .send(&error(
                        request.id.clone(),
                        "too_many_requests",
                        "Control request capacity reached",
                    ))
                    .await?;
                continue;
            };
            let (server, writer, subscription, live) = (
                self.clone(),
                writer.clone(),
                subscription.clone(),
                live.clone(),
            );
            let call = Call {
                session: Session::new(id, live.clone()),
                expected_settings_revision: if matches!(
                    request.method.as_str(),
                    "update_settings" | "clear_environment_override" | "adopt_legacy_theme"
                ) {
                    request.expected_revision
                } else {
                    None
                },
                operation_id: None,
                expected_configuration: None,
            };
            self.requests.spawn(&self.core.executor,context::CALL.scope(call,async move {
                let (_local,_global)=(local,global);
                if !live.load(Ordering::SeqCst){return;}
                let outcome=tokio::time::timeout(Duration::from_secs(950),server.handle(&request,&subscription)).await;
                let response=match outcome {
                    Ok(Ok(result))=>json!({"jsonrpc":"2.0","id":request.id,"result":result}),
                    Ok(Err((code,message)))=>error(request.id.clone(),code,message),
                    Err(_)=>error(request.id.clone(),"outcome_unknown","Request exceeded its deadline; inspect operation state before retrying"),
                };
                if !live.load(Ordering::SeqCst){server.cleanup(id).await;return;}
                if let Ok(mut frames)=protocol::ResponseFrames::new(&response) {
                    let chunked=frames.chunked();
                    while let Some(frame)=frames.next(){
                        if chunked && server.core.require_history_unlocked().await.is_err(){let _=writer.send(&error(request.id.clone(),"history_locked","Authorization changed during content transfer")).await;break;}
                        if writer.send(&frame).await.is_err(){break;}tokio::task::yield_now().await;
                    }
                }else{let _=writer.send(&error(request.id.clone(),"response_too_large","Requested content exceeds the response limit")).await;}
                if request.method=="service.stop"{let _=server.stop.send(true);}
            }));
        }
    }

    async fn handle(
        &self,
        request: &Request,
        subscription: &Arc<Mutex<Option<broadcast::Receiver<super::events::Invalidation>>>>,
    ) -> Result<Value, (&'static str, &'static str)> {
        let wire_method = request.method.as_str();
        let method = if wire_method == "preview.start" {
            "start_camera_preview"
        } else {
            wire_method
        };
        if self.core.is_stopping()
            && !matches!(
                method,
                "service.status"
                    | "service.stop"
                    | "diagnostics.get"
                    | "operations.get"
                    | "workspace.get"
            )
        {
            return Err(("service_stopping", "Service is stopping"));
        }
        match method {
            "preview.frame" => {
                #[derive(serde::Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Frame {
                    session_id: String,
                    capability: String,
                }
                let input: Frame = serde_json::from_value(request.params.clone())
                    .map_err(|_| ("invalid_params", "Invalid preview request"))?;
                let stream = context::active_session_id()
                    .ok_or(("unauthenticated", "Connection required"))?;
                let result = super::preview::frame(
                    &self.leases,
                    stream,
                    &input.session_id,
                    &input.capability,
                    |owner| async move {
                        let call = Call {
                            session: owner,
                            expected_settings_revision: None,
                            operation_id: None,
                            expected_configuration: None,
                        };
                        context::CALL
                            .scope(call, async {
                                if crate::platform::native::session_blocked() {
                                    return Err((
                                        "preview_unavailable",
                                        "User session is inactive",
                                    ));
                                }
                                let runtime = self.core.runtime.lock().await;
                                if !context::request_active() || runtime.history.is_locked() {
                                    return Err(("history_locked", "Preview owner is locked"));
                                }
                                if runtime.presence.locked {
                                    return Err(("preview_unavailable", "User session is locked"));
                                }
                                Ok(runtime.history.version)
                            })
                            .await
                    },
                    || async {
                        let session = input.session_id.clone();
                        tokio::task::spawn_blocking(move || {
                            crate::platform::camera::frame(&session)
                        })
                        .await
                        .map_err(|_| ("preview_unavailable", "Preview capture failed"))?
                        .map_err(|_| ("preview_unavailable", "Preview capture failed"))
                    },
                )
                .await;
                if result.is_err() {
                    if let Some(session) = self.leases.release_stream(stream) {
                        let _ = crate::platform::camera::stop_preview(Some(&session));
                    }
                }
                return result;
            }
            "service.status" => {
                let sms_enabled = self
                    .core
                    .db
                    .sources()
                    .await
                    .map_err(|_| ("storage_unavailable", "Service health unavailable"))?
                    .iter()
                    .any(|source| source.enabled && source.kind == "sms");
                let settings = self.core.settings.read().await.clone();
                let runtime = self.core.runtime.lock().await;
                let mut status = crate::app::health::report(
                    self.core.host.status(),
                    &runtime,
                    &settings,
                    self.workers_enabled,
                    sms_enabled,
                );
                status["protocol"] = json!(1);
                status["workers_enabled"] = json!(self.workers_enabled);
                status["unavailable"] = if cfg!(windows) {
                    json!(["windows_installation", "windows_native_acceptance"])
                } else {
                    json!(["windows_host"])
                };
                return Ok(status);
            }
            "service.open_gui" => {
                return self
                    .core
                    .host
                    .open_gui()
                    .map(|_| json!({"opened":true}))
                    .map_err(|_| {
                        (
                            "gui_unavailable",
                            "GUI client unavailable or user session inactive",
                        )
                    })
            }
            "service.stop" => {
                self.core.begin_shutdown().await;
                return Ok(json!({"state":"stopping"}));
            }
            "gui.heartbeat" => {
                #[derive(serde::Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Heartbeat {
                    visible: bool,
                    focused: bool,
                    minimized: bool,
                }
                let input: Heartbeat = serde_json::from_value(request.params.clone())
                    .map_err(|_| ("invalid_params", "Invalid GUI heartbeat"))?;
                let owner = context::active_session_id()
                    .ok_or(("unauthenticated", "Connection required"))?;
                self.leases
                    .heartbeat(owner, input.visible, input.focused, input.minimized);
                if !input.visible || input.minimized {
                    self.core
                        .runtime
                        .lock()
                        .await
                        .history
                        .revoke_connection(owner);
                    if let Some(session) = self.leases.release_preview(owner) {
                        let _ = crate::platform::camera::stop_preview(Some(&session));
                    }
                }
                self.core.set_window_focused(self.leases.focused()).await;
                return Ok(json!({"expires_in_seconds":15}));
            }
            "actions.list" => {
                let mut methods = dispatch::METHODS.to_vec();
                methods.extend([
                    "mail.drafts.list",
                    "preview.start",
                    "preview.frame",
                    "service.status",
                    "service.stop",
                    "service.open_gui",
                    "settings.get",
                    "history.status",
                    "sources.list",
                    "automations.list",
                    "secrets.status",
                    "messages.list",
                    "messages.get",
                    "events.subscribe",
                    "events.next",
                    "operations.get",
                    "operations.list",
                    "operations.cancel",
                    "diagnostics.get",
                    "gui.heartbeat",
                    "workspace.get",
                    "messages.detail",
                    "messages.events",
                    "messages.text",
                    "automations.run",
                ]);
                return Ok(json!(methods));
            }
            "events.subscribe" => {
                let (watermark, receiver) = self.events.subscribe();
                *subscription.lock().await = Some(receiver);
                return Ok(json!(watermark));
            }
            "events.next" => {
                let mut subscription = subscription.lock().await;
                let receiver = subscription
                    .as_mut()
                    .ok_or(("invalid_request", "Subscribe before receiving events"))?;
                return match tokio::time::timeout(Duration::from_secs(1), receiver.recv()).await {
                    Ok(Ok(event)) => Ok(json!({"event":event})),
                    Ok(Err(broadcast::error::RecvError::Lagged(_))) => {
                        Ok(json!({"resync_required":true}))
                    }
                    Ok(Err(_)) => Err(("unavailable", "Event stream closed")),
                    Err(_) => Ok(json!({"event":null})),
                };
            }
            "workspace.get" => {
                return self
                    .core
                    .workspace_state()
                    .await
                    .map_err(|_| ("query_failed", "Workspace state unavailable"))
            }
            "messages.detail" | "messages.events" | "messages.text" => {
                self.core
                    .require_history_unlocked()
                    .await
                    .map_err(|_| ("history_locked", "Unlock history on this connection"))?;
                let id = request.params["id"]
                    .as_str()
                    .ok_or(("invalid_params", "Message ID required"))?;
                let result = match method {
                    "messages.detail" => self.core.db.message_detail(id).await,
                    "messages.events" => {
                        self.core
                            .db
                            .message_event_page(
                                id,
                                request.params["offset"].as_u64().unwrap_or(0) as usize,
                                request.params["revision"]
                                    .as_i64()
                                    .ok_or(("invalid_params", "Content revision required"))?,
                            )
                            .await
                    }
                    _ => {
                        self.core
                            .db
                            .message_text(
                                id,
                                request.params["offset"].as_u64().unwrap_or(0) as usize,
                                request.params["revision"]
                                    .as_i64()
                                    .ok_or(("invalid_params", "Content revision required"))?,
                            )
                            .await
                    }
                };
                self.core
                    .require_history_unlocked()
                    .await
                    .map_err(|_| ("history_locked", "Authorization changed during query"))?;
                return result.map_err(|error| {
                    if error.starts_with("CONTENT_CHANGED") {
                        (
                            "content_changed",
                            "Content changed; reopen the record before continuing",
                        )
                    } else {
                        ("query_failed", "Message content unavailable")
                    }
                });
            }
            "automations.run" => {
                self.core
                    .require_history_unlocked()
                    .await
                    .map_err(|_| ("history_locked", "Unlock history on this connection"))?;
                let id = request.params["id"]
                    .as_str()
                    .ok_or(("invalid_params", "Run ID required"))?;
                let result = self.core.db.run_detail(id).await;
                self.core
                    .require_history_unlocked()
                    .await
                    .map_err(|_| ("history_locked", "Authorization changed during query"))?;
                return result
                    .and_then(|run| serde_json::to_value(run).map_err(|_| "Invalid run".into()))
                    .map_err(|_| ("query_failed", "Execution record unavailable"));
            }
            "messages.list" | "messages.get" => {
                self.core
                    .require_history_unlocked()
                    .await
                    .map_err(|_| ("history_locked", "Unlock history on this connection"))?;
                let result = if method == "messages.list" {
                    let query = serde_json::from_value(request.params.clone())
                        .map_err(|_| ("invalid_params", "Invalid message query"))?;
                    self.core.db.messages(query).await.and_then(|page| {
                        serde_json::to_value(page).map_err(|_| "Cannot serialize page".into())
                    })
                } else {
                    let id = request.params["id"]
                        .as_str()
                        .ok_or(("invalid_params", "Message ID required"))?;
                    self.core.db.job(id).await.and_then(|job| {
                        if job.deleted {
                            Err("Message unavailable".into())
                        } else {
                            serde_json::to_value(job).map_err(|_| "Cannot serialize message".into())
                        }
                    })
                };
                self.core
                    .require_history_unlocked()
                    .await
                    .map_err(|_| ("history_locked", "Authorization changed during query"))?;
                return result.map_err(|_| ("query_failed", "Message query failed"));
            }
            "history.status" => return Ok(self.core.runtime.lock().await.history.status()),
            "sources.list" | "automations.list" | "secrets.status" | "diagnostics.get"
            | "mail.drafts.list" => {
                self.core
                    .require_history_unlocked()
                    .await
                    .map_err(|_| ("history_locked", "Unlock history on this connection"))?;
                if method == "sources.list" {
                    self.core
                        .provider_status()
                        .await
                        .map_err(|_| ("storage_unavailable", "Credential metadata unavailable"))?;
                }
                let value = match method {
                    "mail.drafts.list" => serde_json::to_value(
                        self.core
                            .db
                            .mail_drafts()
                            .await
                            .map_err(|_| ("storage_unavailable", "Mail drafts unavailable"))?,
                    )
                    .map_err(|_| ("protocol_error", "Response serialization failed"))?,
                    "sources.list" => serde_json::to_value(
                        self.core
                            .db
                            .sources()
                            .await
                            .map_err(|_| ("storage_unavailable", "Source query failed"))?,
                    )
                    .map_err(|_| ("protocol_error", "Response serialization failed"))?,
                    "automations.list" => serde_json::to_value(
                        self.core
                            .db
                            .automations()
                            .await
                            .map_err(|_| ("storage_unavailable", "Rule query failed"))?,
                    )
                    .map_err(|_| ("protocol_error", "Response serialization failed"))?,
                    "secrets.status" => self
                        .core
                        .provider_status()
                        .await
                        .map_err(|_| ("storage_unavailable", "Credential status unavailable"))?,
                    _ => {
                        let rt = self.core.runtime.lock().await;
                        json!({"api_running":rt.api_running,"api_bound":rt.api_bound,"capabilities":crate::platform::native::capabilities(),"data_dir":self.core.data_dir,"log_dir":self.core.log_dir})
                    }
                };
                self.core
                    .require_history_unlocked()
                    .await
                    .map_err(|_| ("history_locked", "Authorization changed during query"))?;
                return Ok(value);
            }
            "settings.get" => {
                self.core
                    .require_history_unlocked()
                    .await
                    .map_err(|_| ("history_locked", "Unlock history on this connection"))?;
                let _control = self.core.settings_control.lock().await;
                let revision = self
                    .core
                    .db
                    .settings_revision()
                    .await
                    .map_err(|_| ("storage_unavailable", "Settings query failed"))?;
                let settings = self.core.settings.read().await.api_value();
                self.core
                    .require_history_unlocked()
                    .await
                    .map_err(|_| ("history_locked", "Authorization changed during query"))?;
                return Ok(json!({"revision":revision,"settings":settings}));
            }
            "operations.list" => {
                self.core
                    .require_history_unlocked()
                    .await
                    .map_err(|_| ("history_locked", "Unlock history on this connection"))?;
                let query = serde_json::from_value(request.params.clone())
                    .map_err(|_| ("invalid_params", "Invalid operation query"))?;
                let result = self.core.db.operation_page(query).await;
                self.core
                    .require_history_unlocked()
                    .await
                    .map_err(|_| ("history_locked", "Authorization changed during query"))?;
                return result
                    .map(|page| json!(page))
                    .map_err(|_| ("query_failed", "Operation query unavailable"));
            }
            "operations.get" | "operations.cancel" => {
                self.core
                    .require_history_unlocked()
                    .await
                    .map_err(|_| ("history_locked", "Unlock history on this connection"))?;
                let id = request.params["id"]
                    .as_str()
                    .ok_or(("invalid_params", "Operation ID required"))?;
                let result = if method == "operations.cancel" {
                    let result = self.core.db.request_operation_cancel(id).await;
                    self.core.runtime_changed();
                    result
                } else {
                    self.core.db.owner_operation(id).await
                };
                self.core
                    .require_history_unlocked()
                    .await
                    .map_err(|_| ("history_locked", "Authorization changed during query"))?;
                return result
                    .map(|op| json!(op))
                    .map_err(|_| ("storage_unavailable", "Operation query failed"));
            }
            _ => {}
        }
        if matches!(
            method,
            "update_settings" | "clear_environment_override" | "adopt_legacy_theme"
        ) && request.expected_revision.is_none()
        {
            return Err((
                "revision_required",
                "Read settings and supply expected_revision before saving",
            ));
        }
        if !dispatch::METHODS.contains(&method) {
            return Err(("method_not_found", "Unknown control method"));
        }
        if !public(method) {
            self.core
                .require_history_unlocked()
                .await
                .map_err(|_| ("history_locked", "Unlock history on this connection"))?;
        }
        let preview_guard = if matches!(
            method,
            "start_camera_preview" | "get_camera_frame" | "stop_camera_preview"
        ) {
            Some(self.preview_control.lock().await)
        } else {
            None
        };
        let owner =
            context::active_session_id().ok_or(("unauthenticated", "Connection required"))?;
        if method == "start_camera_preview" && !self.leases.can_preview(owner) {
            return Err((
                "preview_unavailable",
                "Preview requires a visible GUI lease and an available device",
            ));
        }
        if matches!(method, "get_camera_frame" | "stop_camera_preview") {
            let session = request.params["session_id"]
                .as_str()
                .ok_or(("invalid_params", "Preview session required"))?;
            if !self.leases.renew_preview(owner, session) {
                return Err((
                    "preview_unavailable",
                    "Preview lease expired or belongs to another connection",
                ));
            }
        }
        let configuration = configuration_expectation(request)?;
        let operation = if !read(method) && !ephemeral(method) {
            let key = request.request_key.as_deref().ok_or((
                "request_key_required",
                "Stable request key required for this action",
            ))?;
            // Pepper fingerprints so the ledger cannot be used as a password hash oracle.
            let parameters = if matches!(
                method,
                "update_settings" | "clear_environment_override" | "adopt_legacy_theme"
            ) || configuration.is_some()
            {
                json!({"params":request.params,"expected_revision":request.expected_revision.or(configuration.as_ref().map(|configuration|configuration.revision))})
            } else {
                request.params.clone()
            };
            let hash = crate::storage::db::token_hash(&format!(
                "{}:{}",
                self.token,
                operations::fingerprint(method, &parameters)
            ));
            let claim = self
                .core
                .db
                .claim_operation("owner", key, method, &hash)
                .await
                .map_err(|_| ("storage_unavailable", "Could not persist operation intent"))?;
            let op = match claim {
                Claim::Conflict => {
                    return Err((
                        "request_key_conflict",
                        "Request key was already used with different parameters",
                    ))
                }
                Claim::Existing(op) if op.state != "accepted" => {
                    return Ok(json!({"operation":op,"result_available":false}))
                }
                Claim::Existing(op) | Claim::New(op) => op,
            };
            if !self
                .core
                .db
                .transition_operation(&op.id, "accepted", "running")
                .await
                .map_err(|_| ("storage_unavailable", "Operation claim failed"))?
            {
                return Err((
                    "operation_in_progress",
                    "Operation was claimed by another connection",
                ));
            }
            Some(op)
        } else {
            None
        };
        if self.core.is_stopping() {
            if let Some(operation) = &operation {
                let _ = self
                    .core
                    .db
                    .transition_operation(&operation.id, "running", "cancelled")
                    .await;
            }
            return Err(("service_stopping", "Service is stopping"));
        }
        let mut outcome = OperationOutcome {
            core: self.core.clone(),
            id: operation.as_ref().map(|operation| operation.id.clone()),
        };
        if let Some(operation) = &operation {
            let target = match method {
                "configure_history_password" => Some(("security", Some("history"))),
                "presence_action"
                    if matches!(
                        request.params["action"].as_str(),
                        Some("enroll" | "enroll_add" | "forget")
                    ) =>
                {
                    Some(("identity", Some("owner")))
                }
                "migrate_legacy_credentials" => Some(("credential_migration", Some("legacy"))),
                "clear_history" => Some(("history", Some("singleton"))),
                "authorize_secret" => Some(("credential", request.params["name"].as_str())),
                "plan_mail_review" => Some(("source", request.params["source_id"].as_str())),
                "test_connection" if request.params["kind"] == "mail" => {
                    Some(("source", request.params["source_id"].as_str()))
                }
                "test_connection" => Some((
                    "credential",
                    request.params["kind"]
                        .as_str()
                        .filter(|kind| matches!(*kind, "minimax" | "summary")),
                )),
                "recover_mail_summary" => Some(("job", request.params["job_id"].as_str())),
                "save_source" => Some(("source", request.params["source"]["id"].as_str())),
                "mail_setup" => Some(("source", request.params["draft"]["id"].as_str())),
                "save_sms_topics" | "save_notification_apps" => {
                    Some(("source", request.params["source_id"].as_str()))
                }
                "save_automation" => {
                    Some(("automation_rule", request.params["rule"]["id"].as_str()))
                }
                "job_action" | "retry_full_translation" | "prepare_reading_points" => {
                    Some(("job", request.params["id"].as_str()))
                }
                "start_mail_review"
                | "cancel_mail_review"
                | "enqueue_mail_review_summary"
                | "replay_mail_review_summary"
                | "reuse_mail_review_results" => {
                    Some(("mail_review", request.params["id"].as_str()))
                }
                "delete_source" | "rotate_source_token" => {
                    Some(("source", request.params["id"].as_str()))
                }
                "delete_automation" => Some(("automation_rule", request.params["id"].as_str())),
                "set_muted"
                | "update_settings"
                | "clear_environment_override"
                | "adopt_legacy_theme" => Some(("settings", Some("singleton"))),
                "save_secret" | "remove_secret" | "secrets.set" | "secrets.remove" => Some((
                    "credential",
                    request.params["name"]
                        .as_str()
                        .filter(|name| matches!(*name, "summary" | "minimax")),
                )),
                _ => None,
            };
            if let Some((kind, Some(id))) =
                target.filter(|(_, id)| id.is_some_and(|id| !id.is_empty()))
            {
                self.core
                    .db
                    .link_operation(&operation.id, kind, id, "target")
                    .await
                    .map_err(|_| ("storage_unavailable", "Could not link operation target"))?;
            }
            if matches!(method, "player_action" | "check_and_speak") {
                let job = self.core.runtime.lock().await.playback.job_id.clone();
                if let Some(job) = job {
                    self.core
                        .db
                        .link_operation(&operation.id, "job", &job, "observed_target")
                        .await
                        .map_err(|_| ("storage_unavailable", "Could not link active playback"))?;
                }
            }
            if matches!(method, "recheck_notifications" | "recheck_sms") {
                let kind = if method == "recheck_sms" {
                    "sms"
                } else {
                    "notification"
                };
                for source in self
                    .core
                    .db
                    .sources()
                    .await
                    .map_err(|_| ("storage_unavailable", "Could not resolve refresh targets"))?
                    .into_iter()
                    .filter(|source| source.kind == kind)
                {
                    self.core
                        .db
                        .link_operation(&operation.id, "source", &source.id, "requested_target")
                        .await
                        .map_err(|_| ("storage_unavailable", "Could not link refresh target"))?;
                }
            }
            if method == "recover_mail_summary" {
                if let Some(event) = request.params["event_id"].as_str() {
                    self.core
                        .db
                        .link_operation(&operation.id, "event", event, "target")
                        .await
                        .map_err(|_| {
                            ("storage_unavailable", "Could not link mail recovery event")
                        })?;
                }
            }
        }
        let mut call =
            context::operation_call(operation.as_ref().map(|operation| operation.id.clone()))
                .ok_or(("unauthenticated", "Application session required"))?;
        if let Some(op) = &operation {
            if self
                .core
                .db
                .operation_cancel_requested(&op.id)
                .await
                .map_err(|_| ("storage_unavailable", "Cancellation state unavailable"))?
            {
                self.core
                    .db
                    .transition_operation(&op.id, "running", "cancelled")
                    .await
                    .map_err(|_| ("storage_unavailable", "Cancellation state unavailable"))?;
                outcome.id = None;
                let op = self
                    .core
                    .db
                    .owner_operation(&op.id)
                    .await
                    .map_err(|_| ("storage_unavailable", "Operation unavailable"))?;
                return Ok(json!({"operation":op,"result_available":false}));
            }
        }
        if let Some(expected) = &configuration {
            if let Err(error) = self
                .core
                .db
                .check_configuration(&expected.kind, &expected.id, Some(expected.revision))
                .await
            {
                if !error.starts_with("CONFIGURATION_CONFLICT") {
                    return Err(("storage_unavailable", "Configuration revision unavailable"));
                }
                if let Some(op) = &operation {
                    self.core
                        .db
                        .transition_operation(&op.id, "running", "failed")
                        .await
                        .map_err(|_| {
                            (
                                "storage_unavailable",
                                "Could not record configuration conflict",
                            )
                        })?;
                }
                outcome.id = None;
                return Err((
                    "configuration_conflict",
                    "Configuration changed; reload before saving",
                ));
            }
        }
        call.expected_configuration = configuration;
        let result = if let Some(op) = &operation {
            context::CALL.scope(call,async {
                tokio::select!{biased;_=self.core.db.wait_operation_cancel(&op.id)=>None,result=dispatch::invoke(&self.core,method,request.params.clone())=>Some(result)}
            }).await
        } else {
            Some(
                context::CALL
                    .scope(
                        call,
                        dispatch::invoke(&self.core, method, request.params.clone()),
                    )
                    .await,
            )
        };
        let Some(result) = result else {
            if let Some(op) = &operation {
                self.core.db.abandon_operation(op.id.clone());
            }
            outcome.id = None;
            self.core.runtime_changed();
            return Err(("outcome_unknown","Execution stopped on request; effects may already have occurred. Inspect linked resources before retrying"));
        };
        if let Some(op) = operation.as_ref() {
            self.core
                .db
                .transition_operation(
                    &op.id,
                    "running",
                    if result.is_ok() {
                        "succeeded"
                    } else {
                        "failed"
                    },
                )
                .await
                .map_err(|_| {
                    (
                        "outcome_unknown",
                        "Operation result could not be recorded; do not repeat with a new key",
                    )
                })?;
        }
        outcome.id = None;
        let mut preview_key = None;
        if method == "start_camera_preview" {
            if let Ok(value) = result.as_ref() {
                if let Some(session) = value["session_id"].as_str() {
                    preview_key = self.leases.set_preview(
                        context::session().ok_or(("unauthenticated", "Session required"))?,
                        session.to_owned(),
                    );
                    if preview_key.is_none() {
                        let _ = crate::platform::camera::stop_preview(Some(session));
                        return Err((
                            "preview_unavailable",
                            "GUI lease expired during camera startup",
                        ));
                    }
                }
            }
        }
        // A lock/away/password change during IO must prevent returning sensitive data.
        if !public(method) && self.core.require_history_unlocked().await.is_err() {
            if method == "start_camera_preview" {
                if let Some(session) = self.leases.release_preview(owner) {
                    let _ = crate::platform::camera::stop_preview(Some(&session));
                }
            }
            return Err(("history_locked", "Authorization changed during operation"));
        }
        if result.is_ok() && method == "lock_history" {
            if let Some(session) = self.leases.release_preview(owner) {
                let _ = crate::platform::camera::stop_preview(Some(&session));
            }
        }
        if result.is_ok() && method == "configure_history_password" {
            if let Some(session) = self.leases.revoke_preview() {
                let _ = crate::platform::camera::stop_preview(Some(&session));
            }
        }
        if method == "stop_camera_preview" {
            self.leases.release_preview(owner);
        }
        drop(preview_guard);
        let value=result.map_err(|error|if error.starts_with("CONFIGURATION_CONFLICT"){("configuration_conflict","Settings changed; reload before saving")}else if error.starts_with("CONFIGURATION_FILE_CHANGED"){("configuration_file_changed","Configuration file changed externally; restart the Service and reload before saving")}else{("action_failed","Action failed; inspect redacted service diagnostics")})?;
        if wire_method == "preview.start" {
            return Ok(
                json!({"session":value,"capability":preview_key.ok_or(("preview_unavailable","Preview startup did not create a lease"))?}),
            );
        }
        Ok(if let Some(op) = operation {
            let op = self
                .core
                .db
                .operation(&op.id, "owner")
                .await
                .map_err(|_| ("storage_unavailable", "Operation resources unavailable"))?
                .ok_or(("storage_unavailable", "Operation unavailable"))?;
            json!({"operation":op,"value":value})
        } else {
            value
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn local_credential_comparison_handles_missing_and_changed_bytes() {
        assert!(super::same_token("owner-fixture", "owner-fixture"));
        assert!(!super::same_token("owner-fixture", "owner-fixturE"));
        assert!(!super::same_token("owner-fixture", ""));
    }
}
