// Exercise cached content and playback checkpoints against disposable database records.
use super::*;
async fn fixture() -> (tempfile::TempDir, Database, Job) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let source = Source {
        revision: 0,
        id: "voice".into(),
        name: "Fixture".into(),
        kind: "webhook".into(),
        enabled: true,
        sensitivity: "normal".into(),
        summary_enabled: false,
        token_hint: None,
        config: serde_json::json!({}),
        created_at: 1,
    };
    db.save_source(&source, None).await.unwrap();
    let job = db
        .ingest(
            source,
            Incoming {
                text: "第一段。第二段。第三段。".into(),
                ..Default::default()
            },
            "speak".into(),
            None,
            0,
        )
        .await
        .unwrap()
        .0;
    (dir, db, job)
}
fn parts(voice: &str) -> Vec<SpeechPart> {
    ["第一段。", "第二段。", "第三段。"]
        .iter()
        .enumerate()
        .map(|(i, t)| SpeechPart {
            text: (*t).into(),
            key: format!("{voice}-{i}"),
            welcome: false,
        })
        .collect()
}
#[tokio::test]
async fn middle_piece_failure_reuses_successful_audio_and_never_repeats_completed_body_or_welcome()
{
    let (_dir, db, job) = fixture().await;
    let plan = db
        .speech_plan(
            &job.id,
            "voice1".into(),
            parts("v1"),
            Some((1, "欢迎回来，Jayden H。".into())),
        )
        .await
        .unwrap();
    assert!(plan.parts[0].welcome);
    db.cache_speech_audio(&job.id, &plan.parts[0].key, vec![7])
        .await
        .unwrap();
    assert!(!db
        .speech_checkpoint(&job.id, "voice1", 0, true)
        .await
        .unwrap());
    assert!(!db
        .speech_checkpoint(&job.id, "voice1", 0, false)
        .await
        .unwrap());
    db.cache_speech_audio(&job.id, "v1-0", vec![1])
        .await
        .unwrap();
    assert!(!db
        .speech_checkpoint(&job.id, "voice1", 1, false)
        .await
        .unwrap());
    db.edit_job(&job.id, |job| {
        job.status = "failed".into();
        job.error = Some("Synthetic piece 2 failure".into());
        Ok(())
    })
    .await
    .unwrap();
    db.retry_job(&job.id, now_ms()).await.unwrap();
    let resumed = db
        .speech_plan(&job.id, "voice1".into(), parts("v1"), None)
        .await
        .unwrap();
    assert_eq!(resumed.next, 2);
    assert_eq!(resumed.parts[resumed.next].text, "第二段。");
    assert_eq!(
        db.speech_audio(&job.id, "v1-0").await.unwrap(),
        Some(vec![1])
    );
    assert!(db.speech_audio(&job.id, "v1-1").await.unwrap().is_none());
    db.cache_speech_audio(&job.id, "v1-1", vec![2])
        .await
        .unwrap();
    assert!(!db
        .speech_checkpoint(&job.id, "voice1", 2, false)
        .await
        .unwrap());
    db.cache_speech_audio(&job.id, "v1-2", vec![3])
        .await
        .unwrap();
    assert!(db
        .speech_checkpoint(&job.id, "voice1", 3, false)
        .await
        .unwrap());
    assert!(db.complete_job(&job.id).await.unwrap());
    assert!(!db.complete_job(&job.id).await.unwrap());
    assert_eq!(db.jobs().await.unwrap().len(), 1);
}
#[tokio::test]
async fn restart_and_voice_changes_resume_unfinished_pieces_but_language_changes_get_a_new_plan() {
    let (dir, db, job) = fixture().await;
    db.speech_plan(&job.id, "voice1".into(), parts("v1"), None)
        .await
        .unwrap();
    db.speech_checkpoint(&job.id, "voice1", 0, false)
        .await
        .unwrap();
    db.edit_job(&job.id, |j| {
        j.status = "playing".into();
        Ok(())
    })
    .await
    .unwrap();
    let reopened = Database::open(&dir.path().join("db")).unwrap();
    reopened.recover().await.unwrap();
    assert_eq!(reopened.job(&job.id).await.unwrap().status, "interrupted");
    reopened.retry_job(&job.id, now_ms()).await.unwrap();
    let plan = reopened
        .speech_plan(&job.id, "voice2".into(), parts("v2"), None)
        .await
        .unwrap();
    assert_eq!(plan.next, 1);
    assert_eq!(plan.parts[plan.next].text, "第二段。");
    assert!(!reopened
        .speech_checkpoint(&job.id, "voice1", 1, false)
        .await
        .unwrap());
    reopened
        .edit_job(&job.id, |j| {
            j.output_language = "en".into();
            j.text = "New English text.".into();
            Ok(())
        })
        .await
        .unwrap();
    let plan = reopened
        .speech_plan(
            &job.id,
            "english".into(),
            vec![SpeechPart {
                text: "New English text.".into(),
                key: "en".into(),
                welcome: false,
            }],
            None,
        )
        .await
        .unwrap();
    assert_eq!(plan.next, 0);
}
#[tokio::test]
async fn content_and_translation_results_are_fenced_by_owner_and_input_configuration() {
    let (_dir, db, job) = fixture().await;
    db.edit_job(&job.id, |j| {
        j.kind = "event".into();
        j.status = "pending_summary".into();
        j.text.clear();
        Ok(())
    })
    .await
    .unwrap();
    let job = db.job(&job.id).await.unwrap();
    let attempt = db
        .claim_summary(&job.id, job.event_ids.clone(), now_ms() + 1)
        .await
        .unwrap()
        .unwrap();
    db.content_stage(&job.id, &attempt.token, "old", "extracting")
        .await
        .unwrap();
    assert!(db
        .save_content_step(
            &job.id,
            "old",
            "extract-1",
            serde_json::json!({"summary":"ok"}),
            Some(&attempt.token)
        )
        .await
        .unwrap());
    db.retry_job(&job.id, now_ms() + 100000).await.unwrap();
    let new = db
        .claim_summary(&job.id, job.event_ids.clone(), now_ms() + 100001)
        .await
        .unwrap()
        .unwrap();
    db.content_stage(&job.id, &new.token, "new", "extracting")
        .await
        .unwrap();
    assert!(db
        .content_step(&job.id, "old", "extract-1")
        .await
        .unwrap()
        .is_none());
    assert!(!db
        .save_content_step(
            &job.id,
            "old",
            "late",
            serde_json::json!({}),
            Some(&attempt.token)
        )
        .await
        .unwrap());
}
