// Derive reading points from synthetic evidence with injected provider replies.
use super::*;
async fn fixture() -> (tempfile::TempDir, Database, Job, Vec<EventRecord>) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let source = Source {
        revision: 0,
        id: "local-ui".into(),
        name: "Synthetic local".into(),
        kind: "local".into(),
        enabled: true,
        summary_enabled: false,
        sensitivity: "normal".into(),
        token_hint: None,
        config: json!({}),
        created_at: 1,
    };
    db.save_source(&source, None).await.unwrap();
    let job = db
        .ingest(
            source,
            Incoming {
                text: "Synthetic body.".into(),
                title: "Synthetic notice".into(),
                ..Default::default()
            },
            "speak".into(),
            None,
            0,
        )
        .await
        .unwrap()
        .0;
    let events = db.job_events(&job).await.unwrap();
    (dir, db, job, events)
}
fn fact(quote: &str, kind: &str, index: usize) -> Fact {
    Fact {
        event_id: "e".into(),
        start: index,
        end: index + quote.len(),
        quote: quote.into(),
        text: quote.into(),
        kind: kind.into(),
    }
}
#[tokio::test]
async fn legacy_constraints_become_localized_cached_points_without_raw_footer_fallback() {
    let (_dir, db, mut job, mut events) = fixture().await;
    events[0].id = "e".into();
    let quote = "A credit of 500 USD expires on 2027-01-20. Do not pay unless approved.";
    events[0].body=format!("{quote}\n1455 Market Street\n© 2026 Example\nPrivacy Policy | Terms of Service\nhttps://track.example.test/?p=abcdef1234567890abcdef1234567890");
    job.content.facts = vec![
        fact(quote, "critical_source", 0),
        fact(
            "© 2026 Example",
            "critical_source",
            events[0].body.find("©").unwrap(),
        ),
        fact("https://track.example.test/?", "critical_source", 140),
        fact("p=abcdef1234567890abcdef1234567890", "critical_source", 170),
    ];
    let facts = job.content.facts.clone();
    db.edit_job(&job.id, move |j| {
        j.content.facts = facts;
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(relevant(&job, &events).len(), 1);
    let token = db
        .claim_reading(&job.id, "key".into(), "zh".into(), false)
        .await
        .unwrap()
        .unwrap();
    let result=derive(&db,&job,"key",&token,&events,"zh",|_,input|async move {assert_eq!(input["reading_points"].as_array().unwrap().len(),1);Ok(json!({"points":[{"topic":"补偿与期限","summary":"原邮件说明获得500美元补偿，有效期至2027年1月20日；审批通过前不得付款。","evidence":[0]}]}))}).await.unwrap();
    db.finish_reading(&job.id, "key", &token, Ok(result))
        .await
        .unwrap();
    assert!(db
        .claim_reading(&job.id, "key".into(), "zh".into(), false)
        .await
        .unwrap()
        .is_none());
    let ready = db.job(&job.id).await.unwrap();
    assert_eq!(ready.content.facts.len(), 4);
    assert_eq!(ready.content.reading.points.len(), 1);
    assert!(ready.content.reading.points[0].summary.contains("不得"));
    assert_eq!(ready.status, job.status);
}
#[test]
fn validation_requires_target_prose_all_evidence_and_numeric_conditions() {
    let facts = vec![(
        0,
        fact("Do not pay 500 USD unless approved.", "critical_source", 0),
    )];
    for value in [
        json!({"points":[{"topic":"付款","summary":"Do not pay 500 USD unless approved.","evidence":[0]}]}),
        json!({"points":[{"topic":"付款","summary":"可以直接支付500美元。","evidence":[0]}]}),
        json!({"points":[{"topic":"付款","summary":"审批通过前不得付款。","evidence":[0]}]}),
    ] {
        assert!(validate(&value, &facts, "zh").is_err());
    }
    assert!(validate(&json!({"points":[{"topic":"Payment condition","summary":"The message requires approval before paying 500 USD; do not pay beforehand.","evidence":[0]}]}),&facts,"en").is_ok());
}
#[tokio::test]
async fn a_replaced_derived_generation_rejects_old_cached_results() {
    let (_dir, db, job, _) = fixture().await;
    let old = db
        .claim_reading(&job.id, "old".into(), "zh".into(), false)
        .await
        .unwrap()
        .unwrap();
    let new = db
        .claim_reading(&job.id, "new".into(), "en".into(), false)
        .await
        .unwrap()
        .unwrap();
    assert_ne!(old, new);
    assert!(!db
        .save_reading_step(&job.id, "old", &old, 0, json!({"points":[]}))
        .await
        .unwrap());
    assert!(!db
        .finish_reading(&job.id, "old", &old, Ok(vec![]))
        .await
        .unwrap());
    assert_eq!(
        db.job(&job.id).await.unwrap().content.reading.language,
        "en"
    );
}
