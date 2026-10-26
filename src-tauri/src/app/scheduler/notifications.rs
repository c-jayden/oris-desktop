//! Match collected system notifications to configured sources and persist collection progress.
use super::*;

pub(super) async fn notification_loop(core: Arc<Core>) {
    let stored = core
        .db
        .meta("notification_cursor")
        .await
        .ok()
        .flatten()
        .and_then(|v| v.parse::<i64>().ok());
    let mut activation = notification_activation(&core).await;
    let mut cursor = stored
        .unwrap_or_else(now_ms)
        .max(activation.unwrap_or(i64::MIN));
    let mut last_collection = Value::Null;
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
        core.runtime.lock().await.notification_access["last_collection"] = last_collection.clone();
        if enabled && status["available"].as_bool().unwrap_or(false) {
            let latest_activation = notification_activation(&core).await;
            if latest_activation != activation {
                if let Some(started) = latest_activation {
                    cursor = started;
                }
                activation = latest_activation;
            }
            // The settings commit, not a later polling tick, starts collection.
            let since = cursor.saturating_sub(2000).max(
                activation
                    .map(|at| at.saturating_sub(1))
                    .unwrap_or(i64::MIN),
            );
            let result =
                tokio::task::spawn_blocking(move || notifications::collect_since(since)).await;

            match result {
                Ok(Ok(batch)) => {
                    let warning = batch.warning();
                    let mut diagnostics =
                        serde_json::to_value(&batch.diagnostics).unwrap_or_default();
                    diagnostics["checked_at"] = json!(now_ms());
                    diagnostics["since"] = json!(since);
                    let mut items = batch.items;
                    let mut origins = std::collections::BTreeMap::<String, usize>::new();
                    for item in &items {
                        // Diagnostics contain bundle identifiers and counts, never notification text.
                        let origin = if item.source.len() <= 255
                            && item
                                .source
                                .bytes()
                                .all(|byte| byte.is_ascii_alphanumeric() || b"._-:".contains(&byte))
                        {
                            item.source.as_str()
                        } else {
                            "unknown"
                        };
                        if origins.len() < 64 || origins.contains_key(origin) {
                            *origins.entry(origin.to_owned()).or_default() += 1;
                        }
                    }
                    diagnostics["origins"] = json!(origins);
                    diagnostics["matched_items"] = json!(0);
                    {
                        let mut runtime = core.runtime.lock().await;
                        runtime.notification_access["message"] =
                            json!(warning.as_deref().unwrap_or("通知检查完成"));
                        if warning.is_some() {
                            runtime.notification_access["database"] = json!(false);
                            runtime.notification_access["database_status"] = json!("read_error");
                            runtime.notification_access["status"] = json!("banner_only");
                        }
                    }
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
                                && s.config
                                    .get("bundle_id")
                                    .and_then(Value::as_str)
                                    .is_some_and(|bundle_id| {
                                        app_identifiers_match(bundle_id, &item.source)
                                    })
                        }) {
                            diagnostics["matched_items"] =
                                json!(diagnostics["matched_items"].as_u64().unwrap_or(0) + 1);
                            let mut body = item.body;
                            if body.chars().count() > 9900 {
                                body = body.chars().take(9850).collect::<String>()
                                    + "\n[通知正文超出长度上限，已截断]";
                            }
                            let input = Incoming {
                                title: item.title.clone(),
                                body,
                                conversation_id:
                                    crate::domain::notification_policy::conversation_key(
                                        source,
                                        &item.title,
                                        item.sender.as_deref(),
                                    ),
                                notification_time: Some(item.timestamp),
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
                    diagnostics["cursor"] = json!(next_cursor);
                    last_collection = diagnostics;
                    core.runtime.lock().await.notification_access["last_collection"] =
                        last_collection.clone();
                    // Checkpoint only the progress reached by this batch; failed ingestion leaves work retryable.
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

async fn notification_activation(core: &Core) -> Option<i64> {
    core.db
        .meta("notification_enabled_at")
        .await
        .ok()
        .flatten()
        .and_then(|value| value.parse().ok())
}

// macOS Notification Center may lowercase an application's bundle identifier.
// Keep Windows application identifiers unchanged.
fn app_identifiers_match(configured: &str, captured: &str) -> bool {
    if cfg!(target_os = "macos") {
        configured.eq_ignore_ascii_case(captured)
    } else {
        configured == captured
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::app_identifiers_match;

    #[test]
    fn matches_notification_centers_lowercase_wechat_identifier_only() {
        assert!(app_identifiers_match(
            "com.tencent.xinWeChat",
            "com.tencent.xinwechat"
        ));
        assert!(!app_identifiers_match(
            "com.tencent.xinWeChat",
            "com.tencent.xinwechat.helper"
        ));
        assert!(!app_identifiers_match(
            "com.tencent.xinWeChat",
            "com.example.chat"
        ));
    }
}
