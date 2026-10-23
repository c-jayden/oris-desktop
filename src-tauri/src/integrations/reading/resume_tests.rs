use super::*;
#[tokio::test]
async fn failed_derived_step_resumes_cached_success_then_semantically_consolidates() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let source = Source {
        revision: 0,
        id: "s".into(),
        name: "Synthetic".into(),
        kind: "local".into(),
        enabled: true,
        sensitivity: "normal".into(),
        summary_enabled: false,
        token_hint: None,
        config: json!({}),
        created_at: 1,
    };
    db.save_source(&source, None).await.unwrap();
    let job = db
        .ingest(
            source,
            Incoming {
                text: "Test data.".into(),
                ..Default::default()
            },
            "speak".into(),
            None,
            0,
        )
        .await
        .unwrap()
        .0;
    let mut events = db.job_events(&job).await.unwrap();
    events[0].body = "A source statement. ".repeat(120);
    let id = events[0].id.clone();
    let quote = "A source statement. ".repeat(80);
    let facts = (0..3)
        .map(|_| Fact {
            event_id: id.clone(),
            start: 0,
            end: quote.len(),
            quote: quote.clone(),
            text: quote.clone(),
            kind: "critical_source".into(),
        })
        .collect::<Vec<_>>();
    db.edit_job(&job.id, move |j| {
        j.content.facts = facts;
        j.content.chunk_bytes = 2000;
        Ok(())
    })
    .await
    .unwrap();
    let job = db.job(&job.id).await.unwrap();
    let first = db
        .claim_reading(&job.id, "resume".into(), "zh".into(), false)
        .await
        .unwrap()
        .unwrap();
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = calls.clone();
    let failed=derive(&db,&job,"resume",&first,&events,"zh",move|_,input|{let index=input["reading_points"][0]["index"].as_u64().unwrap() as usize;seen.lock().unwrap().push(index);std::future::ready(if index==1{Err("Injected timeout".into())}else{Ok(json!({"points":[{"topic":"项目进展","summary":"原邮件说明了测试项目的进展。","evidence":[index]}]}))})}).await;
    assert!(failed.is_err());
    db.finish_reading(&job.id, "resume", &first, Err("Injected".into()))
        .await
        .unwrap();
    let token = db
        .claim_reading(&job.id, "resume".into(), "zh".into(), true)
        .await
        .unwrap()
        .unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    let points=derive(&db,&job,"resume",&token,&events,"zh",move|_,input|{let rows=input["reading_points"].as_array().unwrap();let mut ids=Vec::new();for row in rows{if let Some(i)=row["index"].as_u64(){log.lock().unwrap().push(i as usize);ids.push(i as usize)}else{ids.extend(row["evidence"].as_array().unwrap().iter().map(|n|n.as_u64().unwrap() as usize));}}std::future::ready(Ok(json!({"points":[{"topic":"项目进展","summary":"原邮件说明了测试项目的整体进展。","evidence":ids}]})))}).await.unwrap();
    assert_eq!(points.len(), 1);
    assert_eq!(points[0].evidence.len(), 3);
    assert_eq!(*seen.lock().unwrap(), vec![1, 2]);
    assert_eq!(*calls.lock().unwrap(), vec![0, 1]);
}
