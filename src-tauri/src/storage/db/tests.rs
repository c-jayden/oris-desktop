// Use disposable databases to check ingestion, retention and preserved source records.
use super::*;
#[tokio::test]
async fn unlimited_retention_preserves_old_records_but_finite_retention_expires_them() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("retention")).unwrap();
    db.save_source(&src(), None).await.unwrap();
    let (job, _) = db
        .ingest(
            src(),
            Incoming {
                text: "retention fixture".into(),
                ..Default::default()
            },
            "speak".into(),
            None,
            0,
        )
        .await
        .unwrap();
    let id = job.id.clone();
    db.edit_job(&id, |j| {
        j.status = "completed".into();
        j.created_at = 1;
        Ok(())
    })
    .await
    .unwrap();
    db.call(move |c| {
        c.execute("UPDATE jobs SET created_at=1 WHERE id=?1", [id])
            .map(|_| ())
            .map_err(error)
    })
    .await
    .unwrap();
    db.prune(0).await.unwrap();
    assert_eq!(db.jobs().await.unwrap().len(), 1);
    db.prune(1).await.unwrap();
    assert!(db.jobs().await.unwrap().is_empty());
}
fn src() -> Source {
    Source {
        revision: 0,
        id: "a".into(),
        name: "测试".into(),
        kind: "webhook".into(),
        enabled: true,
        sensitivity: "private".into(),
        summary_enabled: false,
        token_hint: None,
        config: serde_json::json!({}),
        created_at: now_ms(),
    }
}
#[tokio::test]
async fn legacy_event_kind_is_resolved_from_source_without_rewriting_evidence() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let source = src();
    db.save_source(&source, None).await.unwrap();
    let (job, _) = db
        .ingest(
            source,
            Incoming {
                body: "发件人：not actually mail".into(),
                ..Default::default()
            },
            "event".into(),
            None,
            0,
        )
        .await
        .unwrap();
    db.call(|c| {
        c.execute(
            "UPDATE events SET data=json_remove(data,'$.source_kind')",
            [],
        )
        .map(|_| ())
        .map_err(error)
    })
    .await
    .unwrap();
    let events = db.job_events(&job).await.unwrap();
    assert_eq!(events[0].source_kind, "webhook");
    assert_eq!(events[0].body, "发件人：not actually mail");
    let stored: Option<String> = db
        .call(|c| {
            c.query_row(
                "SELECT json_extract(data,'$.source_kind') FROM events LIMIT 1",
                [],
                |r| r.get(0),
            )
            .map_err(error)
        })
        .await
        .unwrap();
    assert!(stored.is_none());
}
#[tokio::test]
async fn automation_history_pages_all_records_with_stable_ties() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
    for index in 0..123 {
        db.record_run(AutomationRun {
            id: format!("run-{index:03}"),
            rule_id: "rule".into(),
            rule_name: "Fixture".into(),
            event: "speech.completed".into(),
            started_at: 100 + index / 3,
            finished_at: None,
            success: false,
            output: String::new(),
            error: None,
            operation_id: None,
            state: String::new(),
            event_id: None,
            rule_version: None,
        })
        .await
        .unwrap();
    }
    let mut cursor = None;
    let mut ids = std::collections::HashSet::new();
    let mut previous = None;
    loop {
        let mut page = db.runs_page(cursor).await.unwrap();
        let more = page.len() > 50;
        page.truncate(50);
        for run in &page {
            let key = (run.started_at, run.id.clone());
            if let Some(old) = &previous {
                assert!(&key < old);
            }
            previous = Some(key);
            assert!(ids.insert(run.id.clone()));
        }
        if !more {
            break;
        }
        cursor = page.last().map(|run| (run.started_at, run.id.clone()));
    }
    assert_eq!(ids.len(), 123);
}
#[tokio::test]
async fn sample_milestone_requires_the_registered_job_and_survives_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db.sqlite")).unwrap();
    db.save_source(&src(), None).await.unwrap();
    let (unrelated, _) = db
        .ingest(
            src(),
            Incoming {
                text: "other".into(),
                ..Default::default()
            },
            "speak".into(),
            None,
            5,
        )
        .await
        .unwrap();
    db.edit_job(&unrelated.id, |job| {
        job.status = "completed".into();
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(db.meta("sample_completed").await.unwrap(), None);
    let (sample, _) = db
        .ingest(
            src(),
            Incoming {
                text: "sample".into(),
                ..Default::default()
            },
            "speak".into(),
            None,
            5,
        )
        .await
        .unwrap();
    db.register_sample(&sample.id).await.unwrap();
    assert_eq!(db.meta("sample_completed").await.unwrap(), None);
    db.edit_job(&sample.id, |job| {
        job.status = "completed".into();
        Ok(())
    })
    .await
    .unwrap();
    db.clear_history().await.unwrap();
    assert_eq!(
        db.meta("sample_completed").await.unwrap().as_deref(),
        Some("true")
    );
}
#[tokio::test]
async fn receipt_is_durable_and_source_scoped() {
    let d = tempfile::tempdir().unwrap();
    let db = Database::open(&d.path().join("db.sqlite")).unwrap();
    db.save_source(&src(), None).await.unwrap();
    let v = Incoming {
        text: "hello".into(),
        ..Default::default()
    };
    let (a, new) = db
        .ingest(src(), v.clone(), "speak".into(), Some("key".into()), 5)
        .await
        .unwrap();
    assert!(new);
    let (b, new) = db
        .ingest(src(), v, "speak".into(), Some("key".into()), 5)
        .await
        .unwrap();
    assert!(!new);
    assert_eq!(a.id, b.id);
    assert!(db
        .ingest(
            src(),
            Incoming {
                text: "changed".into(),
                ..Default::default()
            },
            "speak".into(),
            Some("key".into()),
            5
        )
        .await
        .is_err());
}
#[tokio::test]
async fn tray_counts_only_unspoken_unhandled_unexpired_jobs() {
    let d = tempfile::tempdir().unwrap();
    let db = Database::open(&d.path().join("db.sqlite")).unwrap();
    db.save_source(&src(), None).await.unwrap();
    assert_eq!(db.unspoken_count().await.unwrap(), 0);
    let (job, _) = db
        .ingest(
            src(),
            Incoming {
                text: "hello".into(),
                ..Default::default()
            },
            "speak".into(),
            None,
            5,
        )
        .await
        .unwrap();
    for status in [
        "pending_summary",
        "queued",
        "synthesizing",
        "playing",
        "paused",
        "failed",
        "interrupted",
    ] {
        db.edit_job(&job.id, move |job| {
            job.status = status.into();
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(db.unspoken_count().await.unwrap(), 1, "{status}");
    }
    for status in ["completed", "cancelled", "skipped", "expired"] {
        db.edit_job(&job.id, move |job| {
            job.status = status.into();
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(db.unspoken_count().await.unwrap(), 0, "{status}");
    }
    db.edit_job(&job.id, |job| {
        job.status = "queued".into();
        job.handled = true;
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(db.unspoken_count().await.unwrap(), 0);
    db.edit_job(&job.id, |job| {
        job.handled = false;
        job.expires_at = Some(now_ms() - 1);
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(db.unspoken_count().await.unwrap(), 0);
    db.edit_job(&job.id, |job| {
        job.expires_at = None;
        Ok(())
    })
    .await
    .unwrap();
    db.recover().await.unwrap();
    assert_eq!(db.unspoken_count().await.unwrap(), 1);
}
#[tokio::test]
async fn unfinished_audio_is_not_replayed_after_restart() {
    let d = tempfile::tempdir().unwrap();
    let db = Database::open(&d.path().join("db.sqlite")).unwrap();
    db.save_source(&src(), None).await.unwrap();
    let (j, _) = db
        .ingest(
            src(),
            Incoming {
                text: "hello".into(),
                ..Default::default()
            },
            "speak".into(),
            None,
            5,
        )
        .await
        .unwrap();
    db.edit_job(&j.id, |j| {
        j.status = "playing".into();
        Ok(())
    })
    .await
    .unwrap();
    db.recover().await.unwrap();
    assert_eq!(db.job(&j.id).await.unwrap().status, "interrupted");
}

#[tokio::test]
async fn reminders_keep_schedule_and_unhandled_state_across_restart_and_history_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reminders");
    let db = Database::open(&path).unwrap();
    db.save_source(&src(), None).await.unwrap();
    let at = now_ms() + 3_600_000;
    let (job, _) = db
        .ingest(
            src(),
            Incoming {
                text: "Reminder fixture".into(),
                reminder_at: Some(at),
                ttl_seconds: None,
                ..Default::default()
            },
            "reminder".into(),
            Some("reminder-fixture".into()),
            0,
        )
        .await
        .unwrap();
    assert_eq!(job.ready_at, at);
    assert_eq!(job.text, "Reminder fixture");
    assert!(job.expires_at.is_none());
    db.edit_job(&job.id, |job| {
        job.status = "completed".into();
        job.created_at = 1;
        Ok(())
    })
    .await
    .unwrap();
    let id = job.id.clone();
    db.call(move |c| {
        c.execute("UPDATE jobs SET created_at=1 WHERE id=?1", [id])
            .map(|_| ())
            .map_err(error)
    })
    .await
    .unwrap();
    db.prune(1).await.unwrap();
    assert!(!db.job(&job.id).await.unwrap().handled);
    db.clear_history().await.unwrap();
    assert_eq!(db.reminders().await.unwrap().len(), 1);
    let reopened = Database::open(&path).unwrap();
    assert_eq!(reopened.job(&job.id).await.unwrap().ready_at, at);
    reopened.mark_handled(&job.id, true).await.unwrap();
    assert!(reopened.job(&job.id).await.unwrap().handled);
}
