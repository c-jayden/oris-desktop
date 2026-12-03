// Use synthetic SMS rows and controlled classifier results to check collection and recovery boundaries.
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
    db.sms_checkpoint(&source.id, epoch(&source), &watermark, 0, 0)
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
    db.sms_finish(&source.id, &code.guid, "code", None)
        .await
        .unwrap();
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
            let Decision::Notice(text) = sms_policy::decide(message, &analysis, now + 2000) else {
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
                    let Decision::Notice(text) = sms_policy::decide(message, &analysis, now + 3000)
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
                    db.sms_finish(&source.id, &message.guid, "notice", None)
                        .await
                        .unwrap();
                }
                Prepared::Duplicate => assert!(matches!(fault, NoticeFault::AfterEnqueue)),
                _ => panic!("unfinished useful notice was lost"),
            }
        }
    }
    db.sms_checkpoint(
        &source.id,
        epoch(&source),
        &retry.watermark,
        retry.skipped,
        retry.unsupported,
    )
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
    assert_eq!(db.sms_counts(&source.id).await.unwrap().classified, 2);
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
    db.sms_finish(&source.id, &message.guid, "code", None)
        .await
        .unwrap();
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
        Prepared::Failed(_)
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
        Prepared::Failed(_)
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

#[tokio::test]
async fn stale_successful_classification_retries_instead_of_excluding_the_message() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::new_for_test(dir.path()).await;
    let source = source();
    let message = sms::Message {
        guid: "rotated-provider".into(),
        sender: "10690000".into(),
        service: "SMS".into(),
        body: "【测试服务】账户已激活。".into(),
        received_at: now_ms(),
    };
    let before = core.summary_auth_fingerprint().await;
    core.settings.write().await.summary.model = "replacement-model".into();
    let stale = prepare_with_retry(&core.db, &source, &message, || {
        map_sms_analyze_outcome(&core, &before, Ok(Ok(None)))
    })
    .await
    .unwrap();
    assert!(matches!(stale, Prepared::RetryLater));
    assert!(core.db.sms_claim(&source.id, &message.guid).await.unwrap());
    assert_eq!(core.db.sms_counts(&source.id).await.unwrap().excluded, 0);
}
