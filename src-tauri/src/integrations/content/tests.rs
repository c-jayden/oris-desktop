// Inject model replies to check content budgets, evidence validation and resumable stage caches.
use super::*;
use std::sync::{Arc, Mutex};
async fn fixture(
    body: String,
) -> (
    tempfile::TempDir,
    Database,
    Job,
    SummaryAttempt,
    Vec<EventRecord>,
) {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("db")).unwrap();
    let source = Source {
        revision: 0,
        id: "mail".into(),
        name: "Fixture".into(),
        kind: "mail".into(),
        enabled: true,
        sensitivity: "normal".into(),
        summary_enabled: true,
        token_hint: None,
        config: serde_json::json!({"host":"imap.example.test","username":"fixture@example.test"}),
        created_at: 1,
    };
    db.save_source(&source, None).await.unwrap();
    let job = db
        .ingest(
            source,
            Incoming {
                title: "Fixture update".into(),
                body: format!("发件人：Fixture Team <sender@example.test>\n{body}"),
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
    (dir, db, job, attempt, events)
}
fn extracted(input: &Value, summary: &str) -> Value {
    let body = input["body"].as_str().unwrap_or("");
    let quote = body.split('。').next().unwrap_or("");
    json!({"title":"状态更新","sender":"测试团队 <sender@example.test>","summary":summary,"facts":if quote.is_empty(){json!([])}else{json!([{"quote":quote,"text":"邮件说明了状态变化。","kind":"status"}])}})
}
#[tokio::test]
async fn short_constraints_need_one_request_and_parallel_failure_reuses_successful_neighbor() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (_dir, db, _, attempt, events) =
        fixture("金额500元。截止2026-10-31。不得付款，除非审批通过。".into()).await;
    let count = Arc::new(AtomicUsize::new(0));
    let n = count.clone();
    let short = run(
        &db,
        &attempt,
        "fast-short",
        "zh",
        &events,
        CHUNK_BYTES,
        move |prompt, input| {
            n.fetch_add(1, Ordering::SeqCst);
            assert!(prompt.contains("Extract key facts"));
            std::future::ready(Ok(extracted(
                &input,
                "测试团队来信，涉及500元，截止2026-10-31；审批通过前不得付款。",
            )))
        },
    )
    .await
    .unwrap();
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert!(short
        .content
        .unwrap()
        .facts
        .iter()
        .any(|f| f.quote.contains("500")));
    let (_dir, db, _, attempt, events) = fixture("普通正文。".repeat(700)).await;
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let a = active.clone();
    let p = peak.clone();
    let seen1 = seen.clone();
    let failed = run(
        &db,
        &attempt,
        "parallel",
        "zh",
        &events,
        CHUNK_BYTES,
        move |_, input| {
            let a = a.clone();
            let p = p.clone();
            let seen = seen1.clone();
            async move {
                let start = input["range"][0].as_u64().unwrap();
                seen.lock().unwrap().push(start);
                let current = a.fetch_add(1, Ordering::SeqCst) + 1;
                p.fetch_max(current, Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                a.fetch_sub(1, Ordering::SeqCst);
                if start > 0 {
                    Err(SummaryFailure::timeout())
                } else {
                    Ok(extracted(&input, "测试团队报告了普通进展。"))
                }
            }
        },
    )
    .await;
    assert!(failed.is_err());
    assert_eq!(peak.load(Ordering::SeqCst), 2);
    assert_eq!(seen.lock().unwrap().len(), 2);
    let seen2 = Arc::new(Mutex::new(Vec::new()));
    let second = seen2.clone();
    let result = run(
        &db,
        &attempt,
        "parallel",
        "zh",
        &events,
        CHUNK_BYTES,
        move |prompt, input| {
            if prompt.contains("Extract key facts") {
                second
                    .lock()
                    .unwrap()
                    .push(input["range"][0].as_u64().unwrap());
            }
            std::future::ready(Ok(if input.get("body").is_some() {
                extracted(&input, "测试团队报告了普通进展。")
            } else {
                json!({"summary":"测试团队报告了普通进展。"})
            }))
        },
    )
    .await
    .unwrap();
    assert!(result.content.unwrap().coverage[0].complete);
    assert!(!seen2.lock().unwrap().contains(&0));
    assert!(db.pending_summary_work().await.unwrap());
}
#[tokio::test]
async fn short_mail_has_ready_speech_before_full_translation_and_cached_steps_do_not_repeat() {
    let (_dir, db, job, attempt, events) = fixture("你好，测试消息。".into()).await;
    let calls = Arc::new(Mutex::new(0));
    let n = calls.clone();
    let result = run(
        &db,
        &attempt,
        "key",
        "zh",
        &events,
        CHUNK_BYTES,
        move |_, input| {
            *n.lock().unwrap() += 1;
            std::future::ready(Ok(extracted(&input, "测试团队来信，说明测试消息已送达。")))
        },
    )
    .await
    .unwrap();
    assert_eq!(*calls.lock().unwrap(), 1);
    assert_eq!(
        result.content.as_ref().unwrap().translation_state,
        "pending"
    );
    assert!(result.mail_presentations[0].body.is_empty());
    assert!(!result.text.is_empty());
    let again = run(
        &db,
        &attempt,
        "key",
        "zh",
        &events,
        CHUNK_BYTES,
        |_, _| async { panic!("Completed extraction must be cached") },
    )
    .await
    .unwrap();
    assert_eq!(again.text, result.text);
    db.save_summary_attempt(&attempt, result).await.unwrap();
    let ready = db.job(&job.id).await.unwrap();
    assert_eq!(ready.status, "queued");
    let token = db
        .claim_translation(
            &ready.id,
            &ready.content.input_key,
            "translation-key".into(),
            now_ms(),
        )
        .await
        .unwrap()
        .unwrap();
    let ready = db.job(&job.id).await.unwrap();
    let error = translate_with(&db, &ready, &token, "zh", &events, |_, _| async {
        Err(SummaryFailure::timeout())
    })
    .await
    .unwrap_err();
    assert_eq!(error.kind, FailureKind::Timeout);
    assert_eq!(db.job(&job.id).await.unwrap().status, "queued");
    assert!(!db.job(&job.id).await.unwrap().text.is_empty());
}
#[tokio::test]
async fn long_mail_tail_constraints_and_source_ranges_reach_merging_without_prefix_truncation() {
    let body = format!(
        "{}\n截止2026-10-31。金额500元。不得付款，除非审核通过。",
        "普通说明。\n".repeat(5000)
    );
    let (_dir, db, _job, attempt, events) = fixture(body).await;
    let inputs = Arc::new(Mutex::new(Vec::new()));
    let records = inputs.clone();
    let result=run(&db,&attempt,"long","zh",&events,CHUNK_BYTES,move|prompt,input|{
            records.lock().unwrap().push(input.clone());
            let value=if prompt.contains("Extract key facts"){extracted(&input,"测试团队发来了进展说明。")}
                else{json!({"summary":"测试团队来信，截止2026-10-31，涉及金额500元；审核通过前不得付款。"})};std::future::ready(Ok(value))
        }).await.unwrap();
    let state = result.content.unwrap();
    assert!(state.coverage[0].complete);
    assert!(state.facts.iter().any(|f| f.quote.contains("不得付款")));
    assert!(state.facts.iter().any(|f| f.quote.contains("2026-10-31")));
    assert!(inputs
        .lock()
        .unwrap()
        .iter()
        .any(|v| v.to_string().contains("不得付款")));
    assert!(result.text.contains("不得付款"));
    for fact in state.facts {
        assert_eq!(&events[0].body[fact.start..fact.end], fact.quote);
    }
}
#[tokio::test]
async fn over_target_summary_is_compressed_once_or_kept_as_complete_segmented_sentences() {
    for unsafe_compression in [false, true] {
        let (_dir, db, _, attempt, events) = fixture("普通邮件。".into()).await;
        let draft = format!("{}不得付款500元，除非审核通过。", "状态说明。".repeat(90));
        let expected = draft.clone();
        let counts = Arc::new(Mutex::new(0));
        let n = counts.clone();
        let result=run(&db,&attempt,"compress","zh",&events,CHUNK_BYTES,move|prompt,input|{let value=if prompt.contains("Extract key facts"){extracted(&input,&draft)}else{*n.lock().unwrap()+=1;json!({"summary":if unsafe_compression{"付款500元。"}else{"审核通过前不得付款500元。"}})};std::future::ready(Ok(value))}).await.unwrap();
        assert_eq!(*counts.lock().unwrap(), 1);
        if unsafe_compression {
            assert_eq!(result.text, expected);
            assert!(result.content.as_ref().unwrap().extended);
            assert!(speech_parts(&result.text, 400).unwrap().len() > 1);
        } else {
            assert!(result.text.chars().count() < 180);
            assert!(!result.content.as_ref().unwrap().extended);
        }
    }
}
#[tokio::test]
async fn translation_failure_preserves_successful_pieces_and_a_new_language_fences_old_results() {
    let (_dir, db, job, attempt, events) = fixture("段落内容。".repeat(1000)).await;
    let result = run(
        &db,
        &attempt,
        "input",
        "zh",
        &events,
        CHUNK_BYTES,
        |prompt, input| {
            std::future::ready(Ok(if prompt.contains("Extract key facts") {
                extracted(&input, "测试团队说明进展。")
            } else {
                json!({"summary":"测试团队说明了进展。"})
            }))
        },
    )
    .await
    .unwrap();
    db.save_summary_attempt(&attempt, result).await.unwrap();
    let token = db
        .claim_translation(&job.id, "input", "trans-zh".into(), now_ms())
        .await
        .unwrap()
        .unwrap();
    let current = db.job(&job.id).await.unwrap();
    let calls = Arc::new(Mutex::new(0));
    let n = calls.clone();
    let result = translate_with(&db, &current, &token, "zh", &events, move |_, input| {
        let mut count = n.lock().unwrap();
        *count += 1;
        std::future::ready(if *count == 2 {
            Err(SummaryFailure::timeout())
        } else {
            Ok(json!({"text":input["core"]}))
        })
    })
    .await;
    assert!(result.is_err());
    assert_eq!(db.job(&job.id).await.unwrap().content.translation_done, 1);
    assert_eq!(db.job(&job.id).await.unwrap().status, "queued");
    db.retry_translation(&job.id).await.unwrap();
    let token2 = db
        .claim_translation(&job.id, "input", "trans-zh".into(), now_ms())
        .await
        .unwrap()
        .unwrap();
    let current = db.job(&job.id).await.unwrap();
    let resumed = Arc::new(Mutex::new(0));
    let n = resumed.clone();
    translate_with(&db, &current, &token2, "zh", &events, move |_, input| {
        *n.lock().unwrap() += 1;
        std::future::ready(Ok(json!({"text":input["core"]})))
    })
    .await
    .unwrap();
    assert_eq!(
        *resumed.lock().unwrap(),
        current.content.translation_total - 1
    );
    db.edit_job(&job.id, |job| {
        job.content.input_key = "new-language".into();
        job.output_language = "en".into();
        Ok(())
    })
    .await
    .unwrap();
    assert!(!db
        .update_translation(&job.id, "input", &token, Vec::new(), 99, 99, None)
        .await
        .unwrap());
}
#[test]
fn language_model_configuration_and_body_changes_invalidate_cache_keys() {
    let config = SummarySettings::default();
    let event:EventRecord=serde_json::from_value(json!({"id":"e","source_id":"s","source":"s","title":"Title","body":"Body","conversation_id":"c","priority":"normal","sensitivity":"normal","created_at":1,"handled":false})).unwrap();
    let zh = context_key(&config, "zh", std::slice::from_ref(&event), "credential");
    assert_ne!(
        zh,
        context_key(&config, "en", std::slice::from_ref(&event), "credential")
    );
    let mut changed = event.clone();
    changed.body.push_str(" tail");
    assert_ne!(zh, context_key(&config, "zh", &[changed], "credential"));
    let mut c = config.clone();
    c.model = "new-model".into();
    assert_ne!(zh, context_key(&c, "zh", &[event], "credential"));
}

#[tokio::test]
async fn extraction_repairs_bad_quotes_once_and_caches_only_verified_source_ranges() {
    let (_dir, db, _, attempt, events) =
        fixture("Dot 会主动\n  跟进各项细节。金额 500 元。".into()).await;
    let calls = Arc::new(Mutex::new(0));
    let count = calls.clone();
    let result = run(
        &db,
        &attempt,
        "repair",
        "zh",
        &events,
        CHUNK_BYTES,
        move |prompt, input| {
            let mut count = count.lock().unwrap();
            *count += 1;
            let mut value = extracted(&input, "测试团队介绍了任务跟进功能，金额为500元。");
            value["facts"][0]["quote"] = json!(if *count == 1 {
                "Fixture update"
            } else {
                "Dot 会主动 跟进各项细节。"
            });
            assert_eq!(
                prompt.contains("previous extraction failed validation"),
                *count == 2
            );
            std::future::ready(Ok(value))
        },
    )
    .await
    .unwrap();
    assert_eq!(*calls.lock().unwrap(), 2);
    let facts = &result.content.as_ref().unwrap().facts;
    assert!(!facts.is_empty());
    for fact in facts {
        assert_eq!(
            events[0].body.get(fact.start..fact.end),
            Some(fact.quote.as_str())
        );
    }
    assert!(facts.iter().any(|fact| fact.quote.contains("主动\n  跟进")));
    let cached = run(
        &db,
        &attempt,
        "repair",
        "zh",
        &events,
        CHUNK_BYTES,
        |_, _| async { panic!("Validated extraction must be reused") },
    )
    .await
    .unwrap();
    assert_eq!(cached.text, result.text);
}

#[tokio::test]
async fn ungrounded_extraction_stops_after_one_correction_without_caching() {
    let (_dir, db, _, attempt, events) = fixture("实际金额 500 元。".into()).await;
    let calls = Arc::new(Mutex::new(0));
    let count = calls.clone();
    let error = run(
        &db,
        &attempt,
        "unverified",
        "zh",
        &events,
        CHUNK_BYTES,
        move |_, input| {
            *count.lock().unwrap() += 1;
            let mut value = extracted(&input, "测试团队说明金额。");
            value["facts"][0]["quote"] = json!("实际金额 50 元。");
            std::future::ready(Ok(value))
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.kind, FailureKind::InvalidResponse);
    assert_eq!(*calls.lock().unwrap(), 2);
    let chunk = &chunks(body_parts(&events[0]).1, CHUNK_BYTES)[0];
    let name = format!("extracting:{}:{}:{}", events[0].id, chunk.start, chunk.end);
    assert!(db
        .content_step(&attempt.job_id, "unverified", &name)
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn background_only_fragment_can_correct_metadata_quotes_to_no_body_facts() {
    let (_dir, db, _, attempt, events) = fixture("隐私 条款\nCopyright Example".into()).await;
    let mut calls = 0;
    let result = run(
        &db,
        &attempt,
        "footer",
        "zh",
        &events,
        CHUNK_BYTES,
        move |_, input| {
            calls += 1;
            let mut value = extracted(
                &input,
                "这一片段仅包含邮件页脚及隐私条款导航，没有新增事项。",
            );
            value["facts"] = if calls == 1 {
                json!([{"quote":"Fixture update","text":"主题更新","kind":"fact"}])
            } else {
                json!([])
            };
            std::future::ready(Ok(value))
        },
    )
    .await
    .unwrap();
    assert!(result.text.contains("页脚"));
    assert!(result.content.unwrap().coverage[0].complete);
}

#[tokio::test]
async fn provider_failures_do_not_spend_the_local_validation_correction() {
    let (_dir, db, _, attempt, events) = fixture("普通正文。".into()).await;
    let calls = Arc::new(Mutex::new(0));
    let count = calls.clone();
    let error = run(
        &db,
        &attempt,
        "network",
        "zh",
        &events,
        CHUNK_BYTES,
        move |_, _| {
            *count.lock().unwrap() += 1;
            std::future::ready(Err(SummaryFailure::timeout()))
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.kind, FailureKind::Timeout);
    assert_eq!(*calls.lock().unwrap(), 1);
}

#[tokio::test]
async fn invalid_cached_step_is_replaced_without_discarding_verified_neighbors() {
    let (_dir, db, _, attempt, events) = fixture("真实通知内容。".into()).await;
    let chunk = &chunks(body_parts(&events[0]).1, CHUNK_BYTES)[0];
    let name = format!("extracting:{}:{}:{}", events[0].id, chunk.start, chunk.end);
    db.content_stage(
        &attempt.job_id,
        &attempt.token,
        "repair-cache",
        "extracting",
    )
    .await
    .unwrap();
    let invalid = json!({"title":"状态更新","sender":"测试团队 <sender@example.test>","summary":"原文没有说过的内容。","facts":[{"quote":"Invented quote","text":"内容","kind":"fact"}]});
    db.save_content_step(
        &attempt.job_id,
        "repair-cache",
        &name,
        invalid,
        Some(&attempt.token),
    )
    .await
    .unwrap();
    db.save_content_step(
        &attempt.job_id,
        "repair-cache",
        "verified-neighbor",
        json!({"summary":"已核实步骤"}),
        Some(&attempt.token),
    )
    .await
    .unwrap();
    let result = run(
        &db,
        &attempt,
        "repair-cache",
        "zh",
        &events,
        CHUNK_BYTES,
        |_, input| std::future::ready(Ok(extracted(&input, "测试团队发来真实通知。"))),
    )
    .await
    .unwrap();
    assert!(result.text.contains("真实通知"));
    assert!(db
        .content_step(&attempt.job_id, "repair-cache", "verified-neighbor")
        .await
        .unwrap()
        .is_some());
    let value = db
        .content_step(&attempt.job_id, "repair-cache", &name)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(value["facts"][0]["quote"], "真实通知内容");
}

#[test]
fn spoken_validation_rejects_invented_links_before_the_step_is_cached() {
    let event = EventRecord {
        id: "e".into(),
        source_id: "s".into(),
        source: "Test".into(),
        source_kind: "notification".into(),
        title: "消息".into(),
        body: "普通内容".into(),
        created_at: 0,
        handled: false,
        mail_date: None,
        mail_identity: None,
        conversation_id: String::new(),
        priority: "normal".into(),
        sensitivity: "normal".into(),
    };
    assert!(validate_speech("请访问 https://invented.example.test", "zh", &[event]).is_err());
}

#[tokio::test]
async fn summary_style_changes_context_key_and_reaches_production_prompt() {
    let (_dir, db, _job, attempt, events) = fixture("测试服务已完成升级。".into()).await;
    let concise_cfg = SummarySettings {
        style: "concise".into(),
        ..Default::default()
    };
    let detailed_cfg = SummarySettings {
        style: "detailed".into(),
        ..Default::default()
    };
    assert_ne!(
        context_key(&concise_cfg, "zh", &events, "cred"),
        context_key(&detailed_cfg, "zh", &events, "cred")
    );

    let seen_prompt = Arc::new(Mutex::new(String::new()));
    let capture = seen_prompt.clone();
    let result = run_with_style(
        &db,
        &attempt,
        "style-key",
        "zh",
        "concise",
        &events,
        CHUNK_BYTES,
        move |prompt, input| {
            *capture.lock().unwrap() = prompt;
            std::future::ready(Ok(extracted(&input, "测试团队通知服务已完成升级。")))
        },
    )
    .await
    .unwrap();
    assert!(result.text.contains("升级"));
    assert!(seen_prompt
        .lock()
        .unwrap()
        .contains(crate::domain::spoken::style_policy("concise").trim()));
}
