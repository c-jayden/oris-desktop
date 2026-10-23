
use super::*;
fn rule() -> AutomationRule {
    AutomationRule {
        revision: 0,
        id: "fixture-rule".into(),
        name: "Fixture".into(),
        trigger: "message.received".into(),
        source_id: None,
        enabled: true,
        executable: "/fixture/executable".into(),
        args: vec![],
        timeout_seconds: 10,
    }
}
#[test]
fn legacy_rule_version_keeps_its_existing_event_tombstones() {
    let rule = rule();
    let mut legacy = serde_json::to_value(&rule).unwrap();
    legacy.as_object_mut().unwrap().remove("revision");
    assert_eq!(
        rule_version(&rule).unwrap(),
        operations::fingerprint("automation.rule", &legacy)
    );
    let mut revised = rule;
    revised.revision = 1;
    assert_ne!(
        rule_version(&revised).unwrap(),
        operations::fingerprint("automation.rule", &legacy)
    );
}
#[tokio::test]
async fn configuration_aba_never_revives_an_unstarted_intent() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(&root.path().join("fixture.sqlite")).unwrap();
    let original = rule();
    db.save_automation(&original).await.unwrap();
    db.publish_automation_event(
        "old-event".into(),
        "message.received".into(),
        None,
        serde_json::json!({}),
    )
    .await
    .unwrap();
    let mut changed = original.clone();
    changed.args.push("changed".into());
    db.save_automation(&changed).await.unwrap();
    db.save_automation(&original).await.unwrap();
    assert!(db.claim_script().await.unwrap().is_none());
    assert_eq!(db.runs().await.unwrap()[0].state, "cancelled");
    let mut source = Source {
        revision: 0,
        id: "fixture".into(),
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
    db.publish_automation_event(
        "source-event".into(),
        "message.received".into(),
        Some(source.id.clone()),
        serde_json::json!({}),
    )
    .await
    .unwrap();
    source.enabled = false;
    db.save_source(&source, None).await.unwrap();
    source.enabled = true;
    db.save_source(&source, None).await.unwrap();
    assert!(db.claim_script().await.unwrap().is_none());
    assert!(db
        .runs()
        .await
        .unwrap()
        .iter()
        .all(|run| run.state == "cancelled"));
    db.publish_automation_event(
        "new-event".into(),
        "message.received".into(),
        Some(source.id),
        serde_json::json!({}),
    )
    .await
    .unwrap();
    assert!(db.claim_script().await.unwrap().is_some());
}
#[tokio::test]
async fn event_and_rule_claim_survive_restart_without_repeating_started_work() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("fixture.sqlite");
    let db = Database::open(&path).unwrap();
    db.save_automation(&rule()).await.unwrap();
    for _ in 0..2 {
        db.publish_automation_event(
            "durable-event".into(),
            "message.received".into(),
            None,
            serde_json::json!({"fixture":true}),
        )
        .await
        .unwrap();
    }
    assert_eq!(db.runs().await.unwrap().len(), 1);
    let reopened = Database::open(&path).unwrap();
    reopened.recover_scripts().await.unwrap();
    let intent = reopened.claim_script().await.unwrap().unwrap();
    assert_eq!(intent.run.state, "running");
    assert!(db.claim_script().await.unwrap().is_none());
    reopened.recover_scripts().await.unwrap();
    assert!(reopened.claim_script().await.unwrap().is_none());
    assert_eq!(reopened.runs().await.unwrap()[0].state, "outcome_unknown");
    let mut updated = rule();
    updated.args.push("new-version".into());
    db.save_automation(&updated).await.unwrap();
    db.publish_automation_event(
        "new-event".into(),
        "message.received".into(),
        None,
        serde_json::json!({}),
    )
    .await
    .unwrap();
    updated.enabled = false;
    db.save_automation(&updated).await.unwrap();
    assert!(db.claim_script().await.unwrap().is_none());
    assert!(db
        .runs()
        .await
        .unwrap()
        .iter()
        .any(|run| run.state == "cancelled"));
}
#[tokio::test]
async fn real_ingest_persists_one_intent_with_receipt_and_clear_does_not_resurrect_output() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(&root.path().join("fixture.sqlite")).unwrap();
    db.save_automation(&rule()).await.unwrap();
    let source = Source {
        revision: 0,
        id: "fixture".into(),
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
    for _ in 0..2 {
        db.ingest(
            source.clone(),
            Incoming {
                text: "private-fixture-body".into(),
                ..Default::default()
            },
            "speak".into(),
            Some("stable-input".into()),
            0,
        )
        .await
        .unwrap();
    }
    assert_eq!(db.runs().await.unwrap().len(), 1);
    let mut intent = db.claim_script().await.unwrap().unwrap();
    assert_eq!(intent.payload["data"]["text"], "private-fixture-body");
    db.clear_history().await.unwrap();
    intent.run.success = true;
    intent.run.output = "Must stay cleared".into();
    db.finish_script(intent.run).await.unwrap();
    assert!(db.runs().await.unwrap().is_empty());
}
#[tokio::test]
async fn uncommitted_business_change_has_no_script_intent() {
    let root = tempfile::tempdir().unwrap();
    let db = Database::open(&root.path().join("fixture.sqlite")).unwrap();
    db.save_automation(&rule()).await.unwrap();
    db.call(|conn| {
        let tx = conn.transaction().map_err(error)?;
        publish(
            &tx,
            "rolled-back-event",
            "message.received",
            None,
            serde_json::json!({}),
        )?;
        Ok(())
    })
    .await
    .unwrap();
    assert!(db.runs().await.unwrap().is_empty());
    assert!(db.claim_script().await.unwrap().is_none());
}
