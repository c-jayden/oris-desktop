//! Connection authentication, cancellation and framed responses.
use super::*;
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
        let params_obj = request.params.as_object();
        let valid_auth_params = params_obj.is_some_and(|p| {
            p.contains_key("token")
                && p.keys().all(|k| matches!(k.as_str(), "token" | "client"))
                && p.get("client")
                    .is_none_or(|c| matches!(c.as_str(), Some("gui" | "cli")))
        });
        if request.method != "session.authenticate"
            || !valid_auth_params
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
        let is_gui = params_obj
            .and_then(|p| p.get("client"))
            .and_then(Value::as_str)
            == Some("gui");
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
                session: if is_gui {
                    Session::new_gui(id, live.clone())
                } else {
                    Session::new(id, live.clone())
                },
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
}
