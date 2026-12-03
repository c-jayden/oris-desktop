//! Poll enabled mail sources, classify new mail and advance durable cursors after ingestion.
use super::*;

pub(super) async fn mail_manager(core: Arc<Core>) {
    let running = Arc::new(tokio::sync::Mutex::new(HashSet::<String>::new()));
    let mut children = tokio::task::JoinSet::new();
    loop {
        if core.is_stopping() {
            break;
        }
        while children.try_join_next().is_some() {}

        for source in core.db.sources().await.unwrap_or_default() {
            if source.kind != "mail" || !source.enabled {
                continue;
            }
            let mut set = running.lock().await;
            if !set.insert(source.id.clone()) {
                continue;
            }
            drop(set);
            let c = core.clone();
            let r = running.clone();
            core.tasks.spawn_in(&mut children, async move {
                let id = source.id.clone();
                mail_worker(c, &id).await;
                r.lock().await.remove(&id);
            });
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}
// Resume from the last saved email ID. Retry failed reads without losing the saved position.
async fn mail_worker(core: Arc<Core>, id: &str) {
    let mut backoff = 5u64;
    let mut idle_backoff = 5u64;
    loop {
        let observed_epoch = core.refresh_epoch.load(Ordering::SeqCst);

        let source = match core.db.source(id).await {
            Ok(s) if s.enabled => s,
            _ => break,
        };
        let cfg: MailConfig = match serde_json::from_value(source.config.clone()) {
            Ok(c) => c,
            Err(e) => {
                core.runtime
                    .lock()
                    .await
                    .mail
                    .insert(id.into(), e.to_string());
                core.finish_refresh(id, format!("邮箱配置无效：{e}"), true, observed_epoch)
                    .await;
                break;
            }
        };
        let folders = cfg.mailboxes();
        let multi_folder = folders.len() > 1;
        let mut any_has_more = false;
        let mut any_initialized = false;
        let mut succeeded_folders = 0usize;
        let mut folder_errors: Vec<String> = Vec::new();
        let mut combined_warning: Option<String> = None;
        let mut ingest_failed = false;

        for folder in &folders {
            let folder_cfg = cfg.for_mailbox(folder);
            let fingerprint = crate::storage::config::mail_fingerprint(&folder_cfg);
            let key = format!("mail_cursor:{id}:{fingerprint}");
            let cursor = core
                .db
                .meta(&key)
                .await
                .ok()
                .flatten()
                .and_then(|raw| serde_json::from_str::<mail::MailCursor>(&raw).ok());
            match mail::poll(&folder_cfg, cursor.as_ref()).await {
                Ok(batch) => {
                    let validity = batch.cursor.uid_validity;
                    for message in batch.messages {
                        let identity = match core
                            .db
                            .cache_mail(
                                &crate::domain::mail_review::account(&folder_cfg),
                                &folder_cfg.mailbox,
                                validity,
                                message.clone(),
                            )
                            .await
                        {
                            Ok(key) => key,
                            Err(err) => {
                                log::warn!("MAIL_CACHE_FAILED source={id} reason={err}");
                                ingest_failed = true;
                                break;
                            }
                        };
                        let delivery = match crate::app::live_mail::classify(
                            &core,
                            &source,
                            &folder_cfg,
                            &identity,
                            &message,
                        )
                        .await
                        {
                            Ok(value) => value,
                            Err(err) => {
                                log::warn!("MAIL_CLASSIFY_FAILED source={id} reason={err}");
                                ingest_failed = true;
                                break;
                            }
                        };
                        if matches!(delivery, crate::app::live_mail::Delivery::Consumed) {
                            continue;
                        }
                        let (notice, notice_language) = match delivery {
                            crate::app::live_mail::Delivery::Notice(text, language) => {
                                (Some(text), language)
                            }
                            _ => (None, String::new()),
                        };
                        let input = Incoming {
                            mail_notice: notice,
                            notice_language,
                            mail_identity: Some(identity),
                            mail_date: Some(message.date.clone()),
                            title: message.subject,
                            body: format!("发件人：{}\n{}", message.from, message.body),
                            conversation_id: format!("{id}:{fingerprint}:{}", message.uid),
                            event_id: Some(format!("{fingerprint}:{validity}:{}", message.uid)),
                            ..Default::default()
                        };
                        if let Err(err) = core.ingest(source.clone(), input, "event", None).await {
                            log::warn!("MAIL_INGEST_FAILED source={id} reason={err}");
                            ingest_failed = true;
                            break;
                        }
                    }
                    if ingest_failed {
                        break;
                    }
                    if let Ok(raw) = serde_json::to_string(&batch.cursor) {
                        if let Err(e) = core.db.set_meta(&key, &raw).await {
                            core.runtime
                                .lock()
                                .await
                                .mail
                                .insert(id.into(), format!("游标保存失败：{e}"));
                            ingest_failed = true;
                            break;
                        }
                    }
                    succeeded_folders += 1;
                    any_has_more |= batch.has_more;
                    any_initialized |= batch.initialized;
                    if combined_warning.is_none() {
                        combined_warning = batch.warning;
                    }
                }
                Err(e) => {
                    log::warn!("MAIL_FOLDER_POLL_FAILED source={id} folder={folder} reason={e}");
                    folder_errors.push(if multi_folder {
                        format!("{folder}: {e}")
                    } else {
                        e
                    });
                    continue;
                }
            }
        }

        let poll_error =
            merge_folder_poll_outcome(succeeded_folders, &folder_errors, &mut combined_warning);

        if ingest_failed {
            core.runtime
                .lock()
                .await
                .mail
                .insert(id.into(), "消息保存失败，将重试；邮箱游标未推进".into());
            tokio::time::sleep(Duration::from_secs(10)).await;
            continue;
        }
        if let Some(e) = poll_error {
            core.runtime
                .lock()
                .await
                .mail
                .insert(id.into(), format!("连接失败：{e}；{backoff} 秒后重试"));
            core.runtime_changed();
            if core.refresh_epoch.load(Ordering::SeqCst) != observed_epoch {
                continue;
            }
            core.finish_refresh(id, format!("检查失败：{e}"), true, observed_epoch)
                .await;
            let wake = core.refresh_changed.notified();
            tokio::pin!(wake);
            wake.as_mut().enable();
            if core.refresh_epoch.load(Ordering::SeqCst) != observed_epoch {
                continue;
            }
            tokio::select! {
                _ = wake => {},
                _ = tokio::time::sleep(Duration::from_secs(backoff)) => {},
            }
            backoff = (backoff * 2).min(300);
            continue;
        }

        let warning = combined_warning.is_some();
        let status = combined_warning.unwrap_or_else(|| {
            if any_initialized {
                "已建立新邮件监听，历史邮件不播报".into()
            } else {
                "已连接，等待新邮件".into()
            }
        });
        core.runtime
            .lock()
            .await
            .mail
            .insert(id.into(), status.clone());
        core.runtime_changed();
        backoff = 5;
        if any_has_more {
            continue;
        }
        if core.refresh_epoch.load(Ordering::SeqCst) != observed_epoch {
            continue;
        }
        core.finish_refresh(id, status, warning, observed_epoch)
            .await;
        match mail::wait_for_change(
            &cfg,
            if multi_folder { 30 } else { 60 },
            core.mail_interrupts.clone(),
            core.refresh_epoch.clone(),
            observed_epoch,
        )
        .await
        {
            Ok(_) => {
                idle_backoff = 5;
            }
            Err(err) => {
                log::warn!("MAIL_IDLE_WAIT_FAILED source={id} reason={err}");
                let wake = core.refresh_changed.notified();
                tokio::pin!(wake);
                wake.as_mut().enable();
                if core.refresh_epoch.load(Ordering::SeqCst) == observed_epoch {
                    tokio::select! {
                        _ = wake => {},
                        _ = tokio::time::sleep(Duration::from_secs(idle_backoff)) => {},
                    }
                }
                idle_backoff = (idle_backoff * 2).min(60);
            }
        }
    }
}

pub(crate) fn merge_folder_poll_outcome(
    succeeded_folders: usize,
    folder_errors: &[String],
    combined_warning: &mut Option<String>,
) -> Option<String> {
    if folder_errors.is_empty() {
        return None;
    }
    if succeeded_folders == 0 {
        return Some(folder_errors.join("；"));
    }
    let partial = format!(
        "部分文件夹检查失败（{}），其余文件夹正常监听",
        folder_errors.join("；")
    );
    *combined_warning = Some(match combined_warning.take() {
        Some(existing) => format!("{existing}；{partial}"),
        None => partial,
    });
    None
}

#[cfg(test)]
mod tests {
    use super::merge_folder_poll_outcome;

    #[test]
    fn multi_folder_poll_isolates_broken_folder_without_starving_healthy_folders() {
        let mut warning = None;
        let err = merge_folder_poll_outcome(
            2,
            &["DeletedFolder: mailbox not found".into()],
            &mut warning,
        );
        assert!(err.is_none());
        assert!(warning
            .as_deref()
            .unwrap_or("")
            .contains("DeletedFolder: mailbox not found"));

        let mut warning2 = None;
        let hard_err = merge_folder_poll_outcome(
            0,
            &["INBOX: timeout".into(), "Work: timeout".into()],
            &mut warning2,
        );
        assert!(hard_err.as_deref().unwrap_or("").contains("INBOX: timeout"));
        assert!(warning2.is_none());
    }
}
