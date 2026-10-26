// Opt-in provider timing checks use synthetic mail and a temporary database, without audio playback.
use super::*;
struct TimingLog(Mutex<Vec<String>>);
static TIMINGS: TimingLog = TimingLog(Mutex::new(Vec::new()));
impl log::Log for TimingLog {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        let text = record.args().to_string();
        if ["PROVIDER_", "CONTENT_"]
            .iter()
            .any(|prefix| text.starts_with(prefix))
        {
            self.0.lock().unwrap().push(text);
        }
    }
    fn flush(&self) {}
}
#[tokio::test]
#[ignore = "Explicit opt-in: synthetic remote AI calls; no mail access or audio playback"]
async fn real_synthetic_pipeline_no_mail_no_playback() {
    assert_eq!(
        std::env::var("ORIS_REAL_SYNTHETIC").ok().as_deref(),
        Some("1")
    );
    log::set_logger(&TIMINGS).unwrap();
    log::set_max_level(log::LevelFilter::Info);
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap()).join(".oris");
    let mut process: std::collections::BTreeMap<String, String> =
        dotenvy::from_path_iter(home.join(".env"))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
    for key in [
        "ORIS_SUMMARY_API_KEY",
        "ORIS_SUMMARY_MODEL",
        "ORIS_SUMMARY_BASE_URL",
    ] {
        if let Ok(value) = std::env::var(key) {
            process.insert(key.into(), value);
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
    process.retain(|key, _| key == "ORIS_SUMMARY_API_KEY");
    let dir = tempfile::tempdir().unwrap();
    let env = crate::storage::env_file::EnvStore::open(dir.path(), process).unwrap();
    crate::storage::env_file::install(env).unwrap();
    let db = Database::open(&dir.path().join("synthetic.sqlite")).unwrap();
    let source = Source {
        revision: 0,
        id: "synthetic".into(),
        name: "Synthetic source".into(),
        kind: "mail".into(),
        enabled: true,
        sensitivity: "normal".into(),
        summary_enabled: true,
        token_hint: None,
        config: json!({"host":"imap.example.test","username":"fixture@example.test"}),
        created_at: 1,
    };
    db.save_source(&source, None).await.unwrap();
    let body="发件人：Synthetic Service Team <sender@example.test>\nA synthetic invoice is for 500 USD due 2026-10-31. Do not pay unless approved. Open [Service Portal](<https://example.test/portal?a=1&b=2>). Contact support@example.test.";
    let job = db
        .ingest(
            source,
            Incoming {
                title: "Synthetic invoice update".into(),
                body: body.into(),
                ..Default::default()
            },
            "event".into(),
            None,
            0,
        )
        .await
        .unwrap()
        .0;
    let events = db.job_events(&job).await.unwrap();
    let attempt = db
        .claim_summary(&job.id, job.event_ids.clone(), now_ms() + 1)
        .await
        .unwrap()
        .unwrap();
    let started = std::time::Instant::now();
    let output_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../docs/verification-2026-10-21/performance/real-pipeline.json");
    let result = summarize(&db, &attempt, &settings, "zh", &events).await;
    let mut report = json!({"synthetic_only":true,"real_mail_sent":false,"audio_played":false,"summary_elapsed_ms":started.elapsed().as_millis(),"steps":services::REAL_CALL_METRICS.get().map(|m|m.lock().unwrap().clone()).unwrap_or_default()});
    if let Ok(result) = result {
        report["summary_ready"] = json!(true);
        report["summary_characters"] = json!(result.text.chars().count());
        report["facts_count"] = json!(result.content.as_ref().unwrap().facts.len());
        report["all_source_ranges_valid"] =
            json!(result.content.as_ref().unwrap().facts.iter().all(|f| events
                .iter()
                .find(|e| e.id == f.event_id)
                .is_some_and(|e| e.body.get(f.start..f.end) == Some(f.quote.as_str()))));
        db.save_summary_attempt(&attempt, result).await.unwrap();
        let job = db.job(&job.id).await.unwrap();
        let key = "synthetic-translation".to_owned();
        let token = db
            .claim_translation(&job.id, &job.content.input_key, key, now_ms())
            .await
            .unwrap()
            .unwrap();
        let job = db.job(&job.id).await.unwrap();
        let translated = translate(&db, &job, &token, &settings, "zh", &events).await;
        let ready = db.job(&job.id).await.unwrap();
        report["translation_completed"] = json!(translated.is_ok());
        report["summary_remains_queued"] =
            json!(ready.status == "queued" && !ready.text.is_empty());
        if let Err(error) = translated {
            report["translation_failure_kind"] = json!(error.kind.name());
        } else {
            report["url_preserved"] = json!(ready.mail_presentations[0]
                .body
                .contains("https://example.test/portal?a=1&b=2"));
            report["email_preserved"] = json!(ready.mail_presentations[0]
                .body
                .contains("support@example.test"));
        }
        std::fs::write(&output_path, serde_json::to_string_pretty(&report).unwrap()).unwrap();
        report["diagnostic_timings"] = json!(TIMINGS.0.lock().unwrap().clone());
        std::fs::write(&output_path, serde_json::to_string_pretty(&report).unwrap()).unwrap();
        assert!(report["all_source_ranges_valid"].as_bool().unwrap());
        assert!(report["summary_remains_queued"].as_bool().unwrap());
    } else {
        let failure = result.unwrap_err();
        report["summary_ready"] = json!(false);
        report["failure_kind"] = json!(failure.kind.name());
        std::fs::write(&output_path, serde_json::to_string_pretty(&report).unwrap()).unwrap();
        panic!("Synthetic remote pipeline did not complete; see redacted report");
    }
}
