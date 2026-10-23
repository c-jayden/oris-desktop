use super::*;
#[tokio::test]
async fn multiple_originals_share_one_briefing_and_every_fact_remains_traceable() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let source = Source {
        revision: 0,
        id: "m".into(),
        name: "Fixture".into(),
        kind: "mail".into(),
        enabled: true,
        sensitivity: "normal".into(),
        summary_enabled: true,
        token_hint: None,
        config: json!({"host":"imap.example.test","username":"fixture@example.test"}),
        created_at: 1,
    };
    db.save_source(&source, None).await.unwrap();
    for body in ["第一封说明进展。", "第二封要求确认。"] {
        db.ingest(
            source.clone(),
            Incoming {
                title: "Update".into(),
                body: format!("发件人：Fixture Team <sender@example.test>\n{body}"),
                ..Default::default()
            },
            "event".into(),
            None,
            0,
        )
        .await
        .unwrap();
    }
    db.begin_backlog().await.unwrap();
    let job = db.prepare_briefings().await.unwrap().remove(0);
    let events = db.job_events(&job).await.unwrap();
    assert_eq!(events.len(), 2);
    let attempt = db
        .claim_summary(&job.id, job.event_ids.clone(), now_ms() + 1)
        .await
        .unwrap()
        .unwrap();
    let result=run(&db,&attempt,"combined","zh",&events,CHUNK_BYTES,|prompt,input|{
            let value=if prompt.contains("Extract key facts"){let quote=input["body"].as_str().unwrap().split('。').next().unwrap();json!({"title":"进展更新","sender":"测试团队 <sender@example.test>","summary":"测试团队说明进展。","facts":[{"quote":quote,"text":"这封邮件说明进展。","kind":"status"}]})}else{json!({"summary":"两封邮件说明了进展，并请求确认。"})};std::future::ready(Ok(value))
        }).await.unwrap();
    assert_eq!(result.covered_event_ids.len(), 2);
    assert_eq!(result.mail_presentations.len(), 2);
    assert_eq!(
        result
            .content
            .as_ref()
            .unwrap()
            .facts
            .iter()
            .map(|f| &f.event_id)
            .collect::<std::collections::HashSet<_>>()
            .len(),
        2
    );
    db.save_summary_attempt(&attempt, result).await.unwrap();
    assert_eq!(db.jobs().await.unwrap().len(), 1);
    assert_eq!(db.job_events(&job).await.unwrap().len(), 2);
}
