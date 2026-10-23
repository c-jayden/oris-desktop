//! Notifications worker and its local policy.
use super::*;

pub(super) async fn notification_loop(core: Arc<Core>) {
    let stored = core
        .db
        .meta("notification_cursor")
        .await
        .ok()
        .flatten()
        .and_then(|v| v.parse::<i64>().ok());
    let mut cursor = stored.unwrap_or_else(now_ms);
    let mut was_enabled = false;
    let mut first_iteration = true;
    loop {
        let observed_epoch = core.refresh_epoch.load(Ordering::SeqCst);
        let enabled = core.settings.read().await.notifications_enabled;
        native::set_notifications_enabled(enabled);
        let status = tokio::task::spawn_blocking(notifications::access_status)
            .await
            .unwrap_or(
                json!({"available":false,"status":"error","message":"无法读取通知权限","apps":[]}),
            );
        core.runtime.lock().await.notification_access = status.clone();
        if enabled && status["available"].as_bool().unwrap_or(false) {
            if !was_enabled && !first_iteration {
                cursor = now_ms();
            }
            let since = cursor.saturating_sub(2000);
            let result =
                tokio::task::spawn_blocking(move || notifications::collect_since(since)).await;

            match result {
                Ok(Ok(mut items)) => {
                    core.runtime.lock().await.notification_access["message"] =
                        json!("通知检查完成");
                    items.sort_by_key(|n| n.timestamp);
                    let sources = match core.db.sources().await {
                        Ok(s) => s,
                        Err(e) => {
                            core.runtime.lock().await.notification_access["message"] = json!(e);
                            tokio::time::sleep(Duration::from_secs(3)).await;
                            continue;
                        }
                    };
                    let mut next_cursor = cursor;
                    for item in items {
                        if let Some(source) = sources.iter().find(|s| {
                            s.enabled
                                && s.kind == "notification"
                                && s.config.get("bundle_id").and_then(Value::as_str)
                                    == Some(&item.source)
                        }) {
                            let mut body = item.body;
                            if body.chars().count() > 9900 {
                                body = body.chars().take(9850).collect::<String>()
                                    + "\n[通知正文超出长度上限，已截断]";
                            }
                            let input = Incoming {
                                title: item.title,
                                body,
                                conversation_id: String::new(),
                                event_id: Some(item.id),
                                ..Default::default()
                            };
                            if let Err(e) = core.ingest(source.clone(), input, "event", None).await
                            {
                                core.runtime.lock().await.notification_access["message"] =
                                    json!(format!("通知保存失败，将重试：{e}"));
                                next_cursor = next_cursor.min(item.timestamp.saturating_sub(1));
                                break;
                            }
                        }
                        next_cursor = next_cursor.max(item.timestamp);
                    }
                    match core
                        .db
                        .set_meta("notification_cursor", &next_cursor.to_string())
                        .await
                    {
                        Ok(()) => cursor = next_cursor,
                        Err(e) => {
                            core.runtime.lock().await.notification_access["message"] =
                                json!(format!("通知游标保存失败，将重试：{e}"))
                        }
                    }
                }
                Ok(Err(e)) => core.runtime.lock().await.notification_access["message"] = json!(e),
                Err(e) => {
                    core.runtime.lock().await.notification_access["message"] = json!(e.to_string())
                }
            }
        }
        first_iteration = false;
        was_enabled = enabled;
        if core.refresh_epoch.load(Ordering::SeqCst) != observed_epoch {
            continue;
        }
        let message = core.runtime.lock().await.notification_access["message"]
            .as_str()
            .unwrap_or("通知检查完成")
            .to_string();
        for source in core
            .db
            .sources()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|s| s.kind == "notification")
        {
            core.finish_refresh(
                &source.id,
                message.clone(),
                !matches!(message.as_str(), "通知检查完成" | "已连接"),
                observed_epoch,
            )
            .await;
        }
        core.runtime_changed();
        tokio::select! {
            _ = core.refresh_changed.notified() => {},
            _ = tokio::time::sleep(Duration::from_secs(3)) => {},
        }
    }
}

// Keep at most one email worker running for each enabled account source.
