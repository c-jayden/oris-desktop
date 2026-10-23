// Explicitly enabled, read-only SMS collection. No raw body fallback or code persistence.
use super::core::{Core, Runtime};
use crate::{
    domain::{
        model::{now_ms, Incoming, Settings, Source},
        sms_policy::{self, Decision},
    },
    integrations::services,
    platform::{native, sms},
    storage::db::token_hash,
};
use serde_json::json;
use std::{
    sync::{atomic::Ordering, Arc},
    time::Duration,
};

#[expect(
    clippy::large_enum_variant,
    reason = "A sequential SMS poll owns one transient classification; boxing would add an allocation to every classified message."
)]
pub enum Prepared {
    Duplicate,
    Excluded,
    Skipped,
    Failed,
    Classified(crate::domain::mail_review::Analysis),
}
pub async fn prepare<F, Fut>(
    db: &crate::storage::db::Database,
    source: &Source,
    message: &sms::Message,
    analyze: F,
) -> Result<Prepared, String>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<Option<crate::domain::mail_review::Analysis>, String>>,
{
    if !source.enabled {
        return Ok(Prepared::Skipped);
    }
    if !db.sms_claim(&source.id, &message.guid).await? {
        return Ok(Prepared::Duplicate);
    }
    if sms_policy::excluded(source, message) {
        db.sms_finish(&message.guid, "excluded").await?;
        return Ok(Prepared::Excluded);
    }
    if !sms_policy::service_candidate(message) {
        db.sms_finish(&message.guid, "private_or_other").await?;
        return Ok(Prepared::Skipped);
    }
    match analyze().await {
        Ok(Some(analysis)) => Ok(Prepared::Classified(analysis)),
        Ok(None) => {
            db.sms_finish(&message.guid, "excluded").await?;
            Ok(Prepared::Excluded)
        }
        Err(_) => {
            db.sms_finish(&message.guid, "classification_failed")
                .await?;
            Ok(Prepared::Failed)
        }
    }
}
pub fn policy_still_allows(current: &Source, initial: &Source, message: &sms::Message) -> bool {
    current.enabled
        && current.config == initial.config
        && epoch(current) == epoch(initial)
        && !sms_policy::excluded(current, message)
}
pub fn code_allowed(_settings: &Settings, rt: &Runtime) -> bool {
    !rt.presence.locked
}
fn epoch(source: &Source) -> &str {
    source.config["sms_epoch"].as_str().unwrap_or("initial")
}
fn notice_input(message: &sms::Message, text: String, language: &str) -> Incoming {
    Incoming {
        title: format!("{} · 服务短信", sms_policy::source_label(message)),
        body: message.body.clone(),
        mail_notice: Some(text),
        notice_language: language.into(),
        event_id: Some(format!("sms:{}", token_hash(&message.guid))),
        ttl_seconds: Some(86400),
        ..Default::default()
    }
}
async fn status(core: &Core, source: Option<&Source>, mut value: serde_json::Value) {
    if let Some(source) = source {
        if let Ok(counts) = core.db.sms_counts(&source.id).await {
            value["counts"] = json!(counts);
        }
    }
    core.runtime.lock().await.sms_access = value;
    core.changed();
}
pub async fn run(core: Arc<Core>) {
    loop {
        let observed = core.refresh_epoch.load(Ordering::SeqCst);
        let sources = core.db.sources().await.unwrap_or_default();
        if let Some(source) = sources.into_iter().find(|s| s.kind == "sms") {
            if source.enabled {
                if tick(&core, &source).await.is_err() {
                    native::set_sms_codes_allowed(false);
                    status(&core,Some(&source),json!({"available":false,"status":"read_error","message":"短信读取或保存未完成，未按原文播报；稍后重试。"})).await;
                }
            } else {
                native::set_sms_codes_allowed(false);
                let previous = core.runtime.lock().await.sms_access.clone();
                if matches!(previous["status"].as_str(), Some("watching" | "needs_ai")) {
                    status(&core,Some(&source),json!({"available":previous["available"],"status":"disabled","message":"短信接收已关闭。"})).await;
                }
            }
            core.finish_refresh(&source.id, "短信状态已检查".into(), false, observed)
                .await;
        } else {
            native::set_sms_codes_allowed(false);
        }
        tokio::select! {_=core.refresh_changed.notified()=>{},_=tokio::time::sleep(Duration::from_secs(3))=>{}}
    }
}
async fn tick(core: &Arc<Core>, source: &Source) -> Result<(), String> {
    let Some(path) = sms::database_path() else {
        status(core, Some(source), sms::access_status()).await;
        return Ok(());
    };
    let check = tokio::task::spawn_blocking(sms::cached_access_status)
        .await
        .map_err(|_| "短信权限检查失败")?;
    if check["available"] != true {
        native::set_sms_codes_allowed(false);
        status(core, Some(source), check).await;
        return Ok(());
    }
    let previous = core.db.sms_watermark(&source.id, epoch(source)).await?;
    let settings = core.settings.read().await.clone();
    let has_ai = services::review_missing(
        &settings.summary,
        crate::storage::secrets::get_secret("summary")
            .ok()
            .flatten()
            .is_some(),
    )
    .is_empty();
    if !has_ai && previous.is_some() {
        native::set_sms_codes_allowed(false);
        status(core,Some(source),json!({"available":true,"status":"needs_ai","message":"读取可用，尚未配置分类 AI；开启之后的新短信等待配置，不按原文播报。"})).await;
        return Ok(());
    }
    if !code_allowed(&settings, &*core.runtime.lock().await) {
        native::set_sms_codes_allowed(false);
    }
    let batch = tokio::task::spawn_blocking(move || sms::read_batch(&path, previous, now_ms()))
        .await
        .map_err(|_| "短信读取未完成")??;
    let mut counts = core.db.sms_counts(&source.id).await?;
    counts.unsupported += batch.unsupported as u64;
    counts.skipped += batch.skipped as u64;
    for message in batch.messages {
        let current = core.db.source(&source.id).await?;
        if !current.enabled || current.config != source.config {
            native::set_sms_codes_allowed(false);
            return Ok(());
        }
        let topics = sms_policy::ignored_topics(&current);
        let analysis = match prepare(&core.db, &current, &message, || async {
            tokio::time::timeout(
                Duration::from_secs(20),
                services::analyze_sms(
                    &settings.summary,
                    &settings.output_language,
                    &message,
                    &topics,
                ),
            )
            .await
            .map_err(|_| "timeout".to_string())?
            .map_err(|_| "classification failed".to_string())
        })
        .await?
        {
            Prepared::Duplicate => continue,
            Prepared::Excluded => {
                counts.excluded += 1;
                continue;
            }
            Prepared::Skipped => {
                counts.skipped += 1;
                continue;
            }
            Prepared::Failed => {
                counts.failed += 1;
                continue;
            }
            Prepared::Classified(analysis) => analysis,
        };
        // Serialize the final effect with source changes; a late AI response cannot
        // re-enable a closed panel or enqueue speech after a disable/filter save.
        let _policy_guard = core.sms_policy.lock().await;
        let access = tokio::task::spawn_blocking(sms::access_status)
            .await
            .map_err(|_| "权限复查失败")?;
        if access["available"] != true {
            native::set_sms_codes_allowed(false);
            core.db
                .sms_finish(&message.guid, "permission_changed")
                .await?;
            status(core, Some(source), access).await;
            return Ok(());
        }
        let current = core.db.source(&source.id).await?;
        if !policy_still_allows(&current, source, &message) {
            core.db.sms_finish(&message.guid, "policy_changed").await?;
            continue;
        }
        counts.classified += 1;
        match sms_policy::decide(&message, &analysis, now_ms()) {
            Decision::Code(code) => {
                core.db.sms_finish(&message.guid, "code").await?;
                let settings = core.settings.read().await.clone();
                let allowed = code_allowed(&settings, &*core.runtime.lock().await);
                native::set_sms_codes_allowed(allowed);
                if allowed {
                    #[cfg(target_os = "macos")]
                    {
                        let id = format!("sms:{}:{}", source.id, token_hash(&message.guid));
                        let sender = sms_policy::source_label(&message);
                        let _ = core.host.dispatch(Box::new(move || {
                            let _ = native::show_code_alert(
                                &id,
                                &sender,
                                "登录或身份验证",
                                &code.code,
                                code.expires_at,
                            );
                        }));
                    }
                }
            }
            Decision::Notice(text) => {
                // Preserve useful service evidence under normal retention; only its summary is spoken.
                // All code-bearing/uncertain-code messages took the non-speech branch above.
                core.ingest(
                    current,
                    notice_input(&message, text, &settings.output_language),
                    "event",
                    None,
                )
                .await?;
                core.db.sms_finish(&message.guid, "notice").await?;
            }
            Decision::Ignore => {
                counts.skipped += 1;
                core.db.sms_finish(&message.guid, "ignored").await?;
            }
        }
    }
    core.db
        .sms_checkpoint(&source.id, epoch(source), &batch.watermark)
        .await?;
    core.db.save_sms_counts(&source.id, &counts).await?;
    status(core,Some(source),json!({"available":true,"status":if has_ai{"watching"}else{"needs_ai"},"message":if !has_ai{"已开始等待新短信，请配置分类 AI。"}else if batch.initialized{"已开始等待新收到的服务短信；历史记录不会处理。"}else{"正在只读等待新短信；不支持的格式会跳过并计数，实际转发仍需用户验收。"}})).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::db::Database;
    use std::sync::atomic::{AtomicUsize, Ordering};
    fn source() -> Source {
        Source {
            revision: 0,
            id: "sms-fixture".into(),
            name: "短信".into(),
            kind: "sms".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: json!({"sms_epoch":"one","exclude_keywords":[]}),
            created_at: 0,
        }
    }
    fn code_json() -> String {
        json!({"category":"low","summary":"登录验证码","reason":"验证码","evidence":"验证码","deadline":null,"purpose":{"kind":"verification_code","evidence":"验证码","substantive_notice":false},"verification":{"code":"482916","evidence":"验证码 482916","valid_for_seconds":300,"expiry_evidence":"5分钟内有效"}}).to_string()
    }
    #[derive(Clone, Copy)]
    enum NoticeFault {
        AfterClaim,
        IngestFailure,
        AfterEnqueue,
    }
    fn notice_analysis(message: &sms::Message) -> crate::domain::mail_review::Analysis {
        sms_policy::parse(&json!({"category":"important","summary":"账户已激活。","reason":"状态变化","evidence":"账户已激活","deadline":null,"purpose":{"kind":"account","evidence":"账户已激活","substantive_notice":true}}).to_string(),message).unwrap()
    }
    async fn interrupted_notice_recovers(fault: NoticeFault) {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("oris.sqlite");
        let chat = root.path().join("chat.db");
        let conn = rusqlite::Connection::open(&chat).unwrap();
        conn.execute_batch("CREATE TABLE message(guid TEXT,text TEXT,handle_id INTEGER,service TEXT,date INTEGER,is_from_me INTEGER);CREATE TABLE handle(id TEXT);INSERT INTO handle VALUES('10690000');").unwrap();
        let now = 1_800_000_000_000;
        let watermark = sms::read_batch(&chat, None, now).unwrap().watermark;
        let db = Database::open(&path).unwrap();
        let source = source();
        db.save_source(&source, None).await.unwrap();
        db.sms_checkpoint(&source.id, epoch(&source), &watermark)
            .await
            .unwrap();
        for (guid, body) in [
            ("fixture-code", "【测试服务】验证码 482916，5分钟内有效。"),
            ("fixture-notice", "【测试服务】账户已激活。"),
        ] {
            conn.execute(
                "INSERT INTO message VALUES(?1,?2,1,'SMS',?3,0)",
                rusqlite::params![guid, body, (now + 1000 - 978_307_200_000) * 1_000_000],
            )
            .unwrap();
        }
        let batch = sms::read_batch(&chat, Some(watermark.clone()), now + 2000).unwrap();
        assert_eq!(batch.messages.len(), 2);
        let code = &batch.messages[0];
        let message = &batch.messages[1];
        let Prepared::Classified(analysis) = prepare(&db, &source, code, || async {
            sms_policy::parse(&code_json(), code).map(Some)
        })
        .await
        .unwrap() else {
            panic!("expected code")
        };
        assert!(matches!(
            sms_policy::decide(code, &analysis, now + 2000),
            Decision::Code(_)
        ));
        // This is the production ordering: terminal ledger before ephemeral alert.
        db.sms_finish(&code.guid, "code").await.unwrap();
        let mut code_deliveries = 1;
        let mut enqueued = None;
        match fault {
            NoticeFault::AfterClaim => {
                assert!(db.sms_claim(&source.id, &message.guid).await.unwrap())
            }
            NoticeFault::IngestFailure | NoticeFault::AfterEnqueue => {
                let Prepared::Classified(analysis) = prepare(&db, &source, message, || async {
                    Ok(Some(notice_analysis(message)))
                })
                .await
                .unwrap() else {
                    panic!("expected notice")
                };
                let Decision::Notice(text) = sms_policy::decide(message, &analysis, now + 2000)
                else {
                    panic!("expected notice")
                };
                if matches!(fault, NoticeFault::IngestFailure) {
                    db.call(|c|c.execute_batch("CREATE TEMP TRIGGER fail_sms_ingest BEFORE INSERT ON events BEGIN SELECT RAISE(ABORT,'fixture ingest failure'); END;").map_err(|e|e.to_string())).await.unwrap();
                }
                let result = db
                    .ingest(
                        source.clone(),
                        notice_input(message, text, "zh"),
                        "event".into(),
                        None,
                        0,
                    )
                    .await;
                if matches!(fault, NoticeFault::IngestFailure) {
                    assert!(result.unwrap_err().contains("fixture ingest failure"));
                    assert!(db.jobs().await.unwrap().is_empty());
                } else {
                    let (job, new) = result.unwrap();
                    assert!(new);
                    enqueued = Some(job.id);
                }
            }
        }
        // Crash boundary: no notice finish or batch checkpoint was acknowledged.
        db.close().await.unwrap();
        let db = Database::open(&path).unwrap();
        let prior = db
            .sms_watermark(&source.id, epoch(&source))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(prior.row, watermark.row);
        let retry = sms::read_batch(&chat, Some(prior), now + 3000).unwrap();
        assert_eq!(retry.messages.len(), 2);
        for message in &retry.messages {
            if message.guid == code.guid {
                let result = prepare(&db, &source, message, || async {
                    code_deliveries += 1;
                    panic!("completed code must not be classified again")
                })
                .await
                .unwrap();
                assert!(matches!(result, Prepared::Duplicate));
            } else {
                let prepared = prepare(&db, &source, message, || async {
                    assert!(
                        !matches!(fault, NoticeFault::AfterEnqueue),
                        "committed receipt must avoid a second, possibly different AI result"
                    );
                    Ok(Some(notice_analysis(message)))
                })
                .await
                .unwrap();
                match prepared {
                    Prepared::Classified(analysis) => {
                        let Decision::Notice(text) =
                            sms_policy::decide(message, &analysis, now + 3000)
                        else {
                            panic!("expected notice")
                        };
                        let (job, new) = db
                            .ingest(
                                source.clone(),
                                notice_input(message, text, "zh"),
                                "event".into(),
                                None,
                                0,
                            )
                            .await
                            .unwrap();
                        assert!(new);
                        enqueued = Some(job.id);
                        db.sms_finish(&message.guid, "notice").await.unwrap();
                    }
                    Prepared::Duplicate => assert!(matches!(fault, NoticeFault::AfterEnqueue)),
                    _ => panic!("unfinished useful notice was lost"),
                }
            }
        }
        db.sms_checkpoint(&source.id, epoch(&source), &retry.watermark)
            .await
            .unwrap();
        let jobs = db.jobs().await.unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(Some(&jobs[0].id), enqueued.as_ref());
        assert_eq!(jobs[0].status, "queued");
        assert_eq!(jobs[0].event_ids.len(), 1);
        assert!(!jobs[0].original_text.contains("482916"));
        assert_eq!(code_deliveries, 1);
        let rows = db
            .call(|c| {
                let mut query = c
                    .prepare("SELECT key,state FROM sms_claims ORDER BY state")
                    .map_err(|e| e.to_string())?;
                let rows = query
                    .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                    .map_err(|e| e.to_string())?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())?;
                let receipts: u64 = c
                    .query_row("SELECT COUNT(*) FROM receipts", [], |r| r.get(0))
                    .map_err(|e| e.to_string())?;
                let mut query = c
                    .prepare("SELECT data FROM events")
                    .map_err(|e| e.to_string())?;
                let events = query
                    .query_map([], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())?;
                Ok((rows, receipts, events))
            })
            .await
            .unwrap();
        assert_eq!(
            rows.0,
            vec![
                (token_hash(&code.guid), "code".into()),
                (token_hash(&message.guid), "notice".into())
            ]
        );
        assert_eq!(rows.1, 1);
        assert_eq!(rows.2.len(), 1);
        assert!(!rows.2[0].contains("482916"));
        assert!(sms::read_batch(
            &chat,
            db.sms_watermark(&source.id, epoch(&source)).await.unwrap(),
            now + 4000
        )
        .unwrap()
        .messages
        .is_empty());
        assert!(matches!(
            prepare(&db, &source, message, || async {
                panic!("terminal notice must remain deduplicated")
            })
            .await
            .unwrap(),
            Prepared::Duplicate
        ));
        db.close().await.unwrap();
    }
    #[tokio::test]
    async fn sms_notice_recovers_after_claim_interruption() {
        interrupted_notice_recovers(NoticeFault::AfterClaim).await;
    }
    #[tokio::test]
    async fn sms_notice_recovers_after_ingest_failure() {
        interrupted_notice_recovers(NoticeFault::IngestFailure).await;
    }
    #[tokio::test]
    async fn sms_notice_recovers_after_enqueue_before_finish_and_checkpoint() {
        interrupted_notice_recovers(NoticeFault::AfterEnqueue).await;
    }
    #[tokio::test]
    async fn isolated_database_to_classifier_to_native_payload_never_creates_speech() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("messages.db");
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE message(guid TEXT,text TEXT,handle_id INTEGER,service TEXT,date INTEGER,is_from_me INTEGER);CREATE TABLE handle(id TEXT);INSERT INTO handle VALUES('10690000');").unwrap();
        let now = 1_800_000_000_000;
        let initial = sms::read_batch(&path, None, now).unwrap();
        conn.execute("INSERT INTO message VALUES('synthetic-sms','【测试服务】验证码 482916，5分钟内有效。',1,'SMS',?1,0)",[(now+1000-978_307_200_000)*1_000_000]).unwrap();
        let batch = sms::read_batch(&path, Some(initial.watermark), now + 2000).unwrap();
        let message = &batch.messages[0];
        let db = Database::open(&root.path().join("oris.db")).unwrap();
        let source = source();
        let calls = AtomicUsize::new(0);
        let analysis = match prepare(&db, &source, message, || async {
            calls.fetch_add(1, Ordering::SeqCst);
            sms_policy::parse(&code_json(), message).map(Some)
        })
        .await
        .unwrap()
        {
            Prepared::Classified(a) => a,
            _ => panic!("expected classification"),
        };
        let code = match sms_policy::decide(message, &analysis, now + 2000) {
            Decision::Code(code) => code,
            _ => panic!("expected code"),
        };
        db.sms_finish(&message.guid, "code").await.unwrap();
        assert!(matches!(
            prepare(&db, &source, message, || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Err("should not run".into())
            })
            .await
            .unwrap(),
            Prepared::Duplicate
        ));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(db.jobs().await.unwrap().is_empty());
        if let Ok(path) = std::env::var("ORIS_SMS_FIXTURE_OUTPUT") {
            std::fs::write(path,json!({"id":"sms:synthetic-pipeline","source":sms_policy::source_label(message),"subject":"登录或身份验证","code":code.code,"expires_at":code.expires_at,"fixture_now":now+2000}).to_string()).unwrap();
        }
        let mut excluded = source.clone();
        excluded.config["exclude_keywords"] = json!(["测试服务"]);
        let mut another = message.clone();
        another.guid = "excluded".into();
        assert!(matches!(
            prepare(&db, &excluded, &another, || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Err("must not run".into())
            })
            .await
            .unwrap(),
            Prepared::Excluded
        ));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(!policy_still_allows(&excluded, &source, message));
        let mut disabled = source.clone();
        disabled.enabled = false;
        assert!(!policy_still_allows(&disabled, &source, message));
        another.guid = "private".into();
        another.sender = "13800138000".into();
        another.body = "晚上一起吃饭".into();
        assert!(matches!(
            prepare(&db, &source, &another, || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Err("must not run".into())
            })
            .await
            .unwrap(),
            Prepared::Skipped
        ));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
    #[tokio::test]
    async fn useful_service_notice_enters_shared_queue_but_failures_do_not() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("oris.db")).unwrap();
        let source = source();
        db.save_source(&source, None).await.unwrap();
        let message = sms::Message {
            guid: "service-notice".into(),
            sender: "Google".into(),
            body: "【服务通知】账户已激活。请在客户端查看。".into(),
            service: "SMS".into(),
            received_at: now_ms() - 3_600_000,
        };
        let response=json!({"category":"important","summary":"账户已激活。","reason":"状态变化","evidence":"账户已激活","deadline":null,"purpose":{"kind":"account","evidence":"账户已激活","substantive_notice":true}}).to_string();
        let analysis = match prepare(&db, &source, &message, || async {
            sms_policy::parse(&response, &message).map(Some)
        })
        .await
        .unwrap()
        {
            Prepared::Classified(a) => a,
            _ => panic!("expected useful notice"),
        };
        let text = match sms_policy::decide(&message, &analysis, now_ms()) {
            Decision::Notice(text) => text,
            _ => panic!("delayed useful notice must survive"),
        };
        let (job, _) = db
            .ingest(
                source.clone(),
                Incoming {
                    title: "Google · 服务短信".into(),
                    body: message.body.clone(),
                    mail_notice: Some(text),
                    event_id: Some("service-notice".into()),
                    ..Default::default()
                },
                "event".into(),
                None,
                0,
            )
            .await
            .unwrap();
        assert_eq!(job.status, "queued");
        assert_eq!(
            job.text,
            "你收到一条署名【服务通知】的短信，里面说：账户已激活。"
        );
        assert_eq!(
            job.original_text,
            "【服务通知】账户已激活。请在客户端查看。"
        );
        assert_eq!(job.summary_mode.as_deref(), Some("notice"));
        let settings = Settings::default();
        let mut rt = Runtime::default();
        rt.presence.locked = false;
        rt.muted = true;
        assert!(super::super::core::gate(&settings, &rt, &job, false).is_some());
        assert!(code_allowed(&settings, &rt));
        rt.muted = false;
        rt.presence.microphone_busy = true;
        assert!(super::super::core::gate(&settings, &rt, &job, false).is_some());
        assert!(code_allowed(&settings, &rt));
        let mut failed = message;
        failed.guid = "failure".into();
        assert!(matches!(
            prepare(&db, &source, &failed, || async {
                Err("synthetic provider error".into())
            })
            .await
            .unwrap(),
            Prepared::Failed
        ));
        assert_eq!(db.jobs().await.unwrap().len(), 1);
    }
    #[tokio::test]
    async fn semantic_exclusion_precedes_codes_and_allowed_mentions_survive_queue_filters() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("semantic")).unwrap();
        let mut source = source();
        source.config["exclude_keywords"] = json!(["活动推广"]);
        db.save_source(&source, None).await.unwrap();
        let message = sms::Message {
            guid: "semantic-block".into(),
            sender: "10690000".into(),
            service: "SMS".into(),
            received_at: now_ms(),
            body: "【测试服务】活动报名验证码 482916".into(),
        };
        assert!(matches!(
            prepare(&db, &source, &message, || async { Ok(None) })
                .await
                .unwrap(),
            Prepared::Excluded
        ));
        assert!(matches!(
            prepare(&db, &source, &message, || async {
                panic!("must not repeat excluded classification")
            })
            .await
            .unwrap(),
            Prepared::Duplicate
        ));
        assert!(db.jobs().await.unwrap().is_empty());
        let mut kept = message.clone();
        kept.guid = "semantic-keep".into();
        kept.body = "【测试服务】您已关闭活动推广通知，设置已更新。".into();
        let raw=json!({"category":"important","summary":"活动推广通知已关闭。","reason":"设置变化","evidence":"设置已更新","deadline":null,"purpose":{"kind":"account","evidence":"设置已更新","substantive_notice":true}}).to_string();
        let Prepared::Classified(analysis) = prepare(&db, &source, &kept, || async {
            sms_policy::parse(&raw, &kept).map(Some)
        })
        .await
        .unwrap() else {
            panic!("keep expected")
        };
        let Decision::Notice(text) = sms_policy::decide(&kept, &analysis, now_ms()) else {
            panic!("notice expected")
        };
        let (job, _) = db
            .ingest(
                source.clone(),
                Incoming {
                    body: kept.body.clone(),
                    mail_notice: Some(text),
                    ..Default::default()
                },
                "event".into(),
                None,
                0,
            )
            .await
            .unwrap();
        assert_eq!(job.status, "queued");
        let mut changed = source.clone();
        changed.config["exclude_keywords"] = json!(["配送进度"]);
        assert!(!policy_still_allows(&changed, &source, &kept));
        let mut failed = kept;
        failed.guid = "semantic-failed".into();
        assert!(matches!(
            prepare(&db, &source, &failed, || async {
                Err("invalid exclusion decision".into())
            })
            .await
            .unwrap(),
            Prepared::Failed
        ));
        assert_eq!(db.jobs().await.unwrap().len(), 1);
    }
    #[test]
    fn visual_codes_ignore_voice_mute_pause_and_meetings_but_never_ignore_lock() {
        let mut rt = Runtime::default();
        rt.presence.locked = false;
        let mut settings = Settings {
            presence_enabled: false,
            ..Settings::default()
        };
        assert!(code_allowed(&settings, &rt));
        rt.muted = true;
        rt.user_paused = true;
        settings.muted = true;
        assert!(code_allowed(&settings, &rt));
        rt.muted = false;
        rt.presence.microphone_busy = true;
        assert!(code_allowed(&settings, &rt));
        rt.presence.microphone_busy = false;
        rt.presence.locked = true;
        assert!(!code_allowed(&settings, &rt));
    }
}
