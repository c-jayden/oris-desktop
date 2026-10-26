// Opt-in checks use fictional provider inputs; existing local evidence is inspected read-only.
use super::*;
fn inspect_legacy_read_only(home: &std::path::Path) -> Value {
    let result = (|| -> Result<Value, String> {
        use rusqlite::{Connection, OpenFlags, OptionalExtension};
        let db =
            Connection::open_with_flags(home.join("oris.sqlite"), OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|_| "read-only database unavailable")?;
        let mut q=db.prepare("SELECT data FROM jobs WHERE COALESCE(json_extract(data,'$.deleted'),0)=0 AND json_array_length(json_extract(data,'$.content.facts'))>0").map_err(|_|"query unavailable")?;
        let rows = q
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|_| "query unavailable")?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "read unavailable")?;
        let mut shapes = Vec::new();
        for raw in rows {
            let job: Job = serde_json::from_str(&raw).map_err(|_| "legacy shape unavailable")?;
            let mut events = Vec::new();
            for id in &job.event_ids {
                let raw: Option<String> = db
                    .query_row("SELECT data FROM events WHERE id=?1", [id], |r| r.get(0))
                    .optional()
                    .map_err(|_| "source unavailable")?;
                if let Some(raw) = raw {
                    let mut event: EventRecord =
                        serde_json::from_str(&raw).map_err(|_| "source shape unavailable")?;
                    let refreshed:Option<String>=db.query_row("SELECT message_json FROM mail_summary_inputs WHERE job_id=?1 AND event_id=?2",rusqlite::params![job.id,id],|r|r.get(0)).optional().unwrap_or(None);
                    if let Some(raw) = refreshed {
                        if let Ok(mail) =
                            serde_json::from_str::<super::super::mail::MailMessage>(&raw)
                        {
                            event.body = format!("发件人：{}\n{}", mail.from, mail.body);
                        }
                    }
                    events.push(event);
                }
            }
            let kept = relevant(&job, &events);
            shapes.push(json!({"internal_facts":job.content.facts.len(),"internal_raw_constraints":job.content.facts.iter().filter(|f|f.kind=="critical_source").count(),"eligible_derived_inputs":kept.len(),"excluded_footer_or_tracking_inputs":job.content.facts.len()-kept.len(),"remaining_standalone_queries":kept.iter().filter(|(_,f)|f.quote.trim_start().starts_with("p=")).count()}));
        }
        Ok(json!({"read_only":true,"model_requests":0,"shapes":shapes}))
    })();
    result.unwrap_or_else(|error| json!({"read_only":true,"model_requests":0,"diagnostic":error}))
}
#[tokio::test]
#[ignore = "Explicit opt-in: configured provider with fictional inputs; local legacy inspection is read-only"]
async fn real_synthetic_reading_points_no_mail_no_audio() {
    assert_eq!(
        std::env::var("ORIS_REAL_SYNTHETIC").ok().as_deref(),
        Some("1")
    );
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap()).join(".oris");
    let local = inspect_legacy_read_only(&home);
    let mut process: std::collections::BTreeMap<String, String> =
        dotenvy::from_path_iter(home.join(".env"))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
    for name in [
        "ORIS_SUMMARY_API_KEY",
        "ORIS_SUMMARY_BASE_URL",
        "ORIS_SUMMARY_MODEL",
    ] {
        if let Ok(value) = std::env::var(name) {
            process.insert(name.into(), value);
        }
    }
    let config: toml::Value =
        toml::from_str(&std::fs::read_to_string(home.join("config.toml")).unwrap()).unwrap();
    let mut settings: SummarySettings = config["settings"]["summary"].clone().try_into().unwrap();
    if let Some(value) = process.get("ORIS_SUMMARY_MODEL") {
        settings.model = value.clone();
    }
    if let Some(value) = process.get("ORIS_SUMMARY_BASE_URL") {
        settings.base_url = value.clone();
    }
    process.retain(|k, _| k == "ORIS_SUMMARY_API_KEY");
    let dir = tempfile::tempdir().unwrap();
    crate::storage::env_file::install(
        crate::storage::env_file::EnvStore::open(dir.path(), process).unwrap(),
    )
    .unwrap();
    let db = Database::open(&dir.path().join("synthetic.sqlite")).unwrap();
    let source = Source {
        revision: 0,
        id: "synthetic".into(),
        name: "Fictional source".into(),
        kind: "local".into(),
        enabled: true,
        sensitivity: "normal".into(),
        summary_enabled: false,
        token_hint: None,
        config: json!({}),
        created_at: 1,
    };
    db.save_source(&source, None).await.unwrap();
    let quote="The fictional service team reports an invoice for 500 USD due on 2026-12-31. Do not pay unless approval has been confirmed.";
    let body=format!("{quote}\nExample Team\n1455 3rd St\nSan Francisco CA 94158\n[Privacy](<https://track.example.test/privacy?p=abc123abc123abc123abc123>) · [Terms](<https://track.example.test/terms?p=abc123abc123abc123abc123>)\n© 2026 Example Team");
    let job = db
        .ingest(
            source,
            Incoming {
                text: body.clone(),
                title: "Fictional invoice".into(),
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
    let footer = "© 2026 Example Team";
    let mut facts = vec![Fact {
        event_id: events[0].id.clone(),
        start: 0,
        end: quote.len(),
        quote: quote.into(),
        text: "虚构服务团队发来500美元账单，截止2026年12月31日；审批通过前不得付款。".into(),
        kind: "fact".into(),
    }];
    let mut raw = facts[0].clone();
    raw.kind = "critical_source".into();
    raw.text = quote.into();
    facts.push(raw);
    facts.push(Fact {
        event_id: events[0].id.clone(),
        start: body.find(footer).unwrap(),
        end: body.find(footer).unwrap() + footer.len(),
        quote: footer.into(),
        text: footer.into(),
        kind: "critical_source".into(),
    });
    db.edit_job(&job.id, move |j| {
        j.content.facts = facts;
        Ok(())
    })
    .await
    .unwrap();
    let mut report = json!({"synthetic_only_remote":true,"real_mail_sent":false,"audio_played":false,"local_legacy_shape":local,"samples":[]});
    for language in ["zh", "en"] {
        let mut job = db.job(&job.id).await.unwrap();
        job.content.chunk_bytes =
            crate::domain::content::model_chunk_bytes(settings.context_tokens);
        let key = format!("synthetic-{language}");
        let token = db
            .claim_reading(&job.id, key.clone(), language.into(), false)
            .await
            .unwrap()
            .unwrap();
        let started = std::time::Instant::now();
        let result = derive(
            &db,
            &job,
            &key,
            &token,
            &events,
            language,
            |prompt, input| {
                let settings = settings.clone();
                async move {
                    super::super::services::content_json(&settings, prompt, input)
                        .await
                        .map_err(|e| e.message)
                }
            },
        )
        .await;
        let mut sample = json!({"language":language,"elapsed_ms":started.elapsed().as_millis(),"source_facts_retained":job.content.facts.len()});
        match result {
            Ok(points) => {
                sample["ready"] = json!(true);
                sample["points"] = json!(&points);
                db.finish_reading(&job.id, &key, &token, Ok(points))
                    .await
                    .unwrap();
            }
            Err(error) => {
                sample["ready"] = json!(false);
                sample["error"] = json!(error);
            }
        }
        report["samples"].as_array_mut().unwrap().push(sample);
    }
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../docs/verification-2026-10-21/replay-reading-v6/real-points.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_string_pretty(&report).unwrap()).unwrap();
    assert!(report["samples"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["ready"] == true));
}
