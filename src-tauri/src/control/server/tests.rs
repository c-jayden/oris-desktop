#[test]
fn local_credential_comparison_handles_missing_and_changed_bytes() {
    assert!(super::same_token("owner-fixture", "owner-fixture"));
    assert!(!super::same_token("owner-fixture", "owner-fixturE"));
    assert!(!super::same_token("owner-fixture", ""));
}

#[test]
fn minimax_control_writes_compare_the_revision_for_the_requested_origin() {
    use super::*;
    for method in ["secrets.set", "secrets.remove"] {
        let mut request = Request {
            jsonrpc: "2.0".into(),
            id: json!(1),
            method: method.into(),
            params: json!({"name":"minimax", "expected_origin":"https://fixture-a.example:443/v1"}),
            request_key: None,
            expected_revision: Some(7),
        };
        let expected = configuration_expectation(&request).unwrap().unwrap();
        assert_eq!(
            expected.id,
            crate::storage::secrets::minimax_origin_slot("https://fixture-a.example").unwrap()
        );
        assert_eq!(expected.revision, 7);
        request.params = json!({"name":"minimax"});
        assert!(configuration_expectation(&request).is_err());
        request.params = json!({"name":"minimax_cn","expected_origin":"https://fixture-b.example"});
        assert!(configuration_expectation(&request).is_err());
    }
}

#[tokio::test]
async fn mcp_write_tools_succeed_against_real_control_server_and_history_lock_redacts_presence_and_replay(
) {
    use super::*;
    use crate::app::core::Core;

    let dir = tempfile::tempdir().unwrap();
    let core = Core::new_for_test(dir.path()).await;
    let (stop, _) = watch::channel(false);
    let server = Arc::new(Server {
        core: core.clone(),
        events: Arc::new(Events::new(32)),
        token: "test-server-owner-token-1234567890123456".into(),
        stop,
        workers_enabled: false,
        leases: Arc::new(crate::control::leases::Leases::default()),
        preview_control: tokio::sync::Mutex::new(()),
        request_slots: Arc::new(Semaphore::new(8)),
        safety_slots: Arc::new(Semaphore::new(4)),
        requests: Default::default(),
        preview_slots: Arc::new(Semaphore::new(2)),
    });
    let session = Session::new(uuid::Uuid::new_v4(), Arc::new(AtomicBool::new(true)));
    let sub = Arc::new(Mutex::new(None));

    let invoke_mcp = |rpc: Value| {
        let server = server.clone();
        let sub = sub.clone();
        let session = session.clone();
        async move {
            crate::mcp::handle_request(rpc, move |method, params, request_key| async move {
                let req = Request {
                    jsonrpc: "2.0".into(),
                    id: json!(1),
                    method,
                    params,
                    request_key,
                    expected_revision: None,
                };
                let call = Call {
                    session: session.clone(),
                    expected_settings_revision: None,
                    operation_id: None,
                    expected_configuration: None,
                };
                context::CALL
                    .scope(call, async {
                        server
                            .handle(&req, &sub)
                            .await
                            .map_err(|(code, msg)| format!("{code}: {msg}"))
                    })
                    .await
            })
            .await
            .unwrap()
        }
    };

    // 1. oris_speak write op
    let speak_reply = invoke_mcp(json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": "oris_speak", "arguments": { "text": "Deployment succeeded" } }
    }))
    .await;
    assert_eq!(
        speak_reply["result"]["isError"], false,
        "reply={speak_reply}"
    );

    // 2. oris_create_reminder write op
    let due = crate::domain::model::now_ms() + 300_000;
    let reminder_reply = invoke_mcp(json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {
            "name": "oris_create_reminder",
            "arguments": { "text": "Standup meeting", "at": due }
        }
    }))
    .await;
    assert_eq!(
        reminder_reply["result"]["isError"], false,
        "reply={reminder_reply}"
    );
    let reminder_payload: Value = serde_json::from_str(
        reminder_reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let reminder_id = reminder_payload["value"]["id"].as_str().unwrap().to_owned();

    // 3. oris_playback_control write op (mute / unmute)
    let mute_reply = invoke_mcp(json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": { "name": "oris_playback_control", "arguments": { "action": "mute" } }
    }))
    .await;
    assert_eq!(mute_reply["result"]["isError"], false, "reply={mute_reply}");
    assert!(core.runtime.lock().await.muted);

    // 4. oris_reminder_action write op
    let action_reply = invoke_mcp(json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "tools/call",
        "params": {
            "name": "oris_reminder_action",
            "arguments": { "id": reminder_id, "action": "handled" }
        }
    }))
    .await;
    assert_eq!(
        action_reply["result"]["isError"], false,
        "reply={action_reply}"
    );

    // 5. History lock redacts next_meeting_title/start_ms in snapshot & MCP presence, and blocks replay_last_spoken
    {
        let mut rt = core.runtime.lock().await;
        rt.presence.next_meeting_title = Some("Confidential Board Review".into());
        rt.presence.next_meeting_start_ms = Some(due);
        rt.history = crate::app::history::HistoryLock::new(Some("fake-argon2-hash".into()));
    }
    let presence_reply = invoke_mcp(json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "tools/call",
        "params": { "name": "oris_presence_status", "arguments": {} }
    }))
    .await;
    assert_eq!(presence_reply["result"]["isError"], false);
    let presence_payload: Value = serde_json::from_str(
        presence_reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert!(presence_payload["presence"]["next_meeting_title"].is_null());
    assert!(presence_payload["presence"]["next_meeting_start_ms"].is_null());
    assert!(presence_payload["playback"]["job_id"].is_null());

    // Global shortcut replay_last_spoken (no unlocked session) must fail while history lock is enabled.
    let replay_err = core.replay_last_spoken().await.unwrap_err();
    assert!(replay_err.contains("解锁"));
}

#[tokio::test]
async fn secret_origin_binding_rejects_mismatch_ignores_blank_writes_and_blocks_reused_or_fallback_cross_origin(
) {
    use super::*;
    use crate::app::core::Core;

    let dir = tempfile::tempdir().unwrap();
    let core = Core::new_for_test(dir.path()).await;
    let session = Session::new(uuid::Uuid::new_v4(), Arc::new(AtomicBool::new(true)));
    let call = Call {
        session,
        expected_settings_revision: None,
        operation_id: None,
        expected_configuration: None,
    };

    context::CALL
        .scope(call, async {
            // 1. Configure primary summary URL + save matching key with expected_origin.
            core.update_settings(json!({
                "summary": {
                    "base_url": "https://primary.example/v1",
                    "model": "gpt-4o-mini"
                },
                "speech": {
                    "provider": "openai",
                    "openai": {
                        "reuse_summary_credentials": true,
                        "model": "tts-1"
                    }
                }
            }))
            .await
            .unwrap();
            crate::app::actions::save_secret_for_origin(
                crate::app::actions::App::new(&core),
                "summary".into(),
                "sk-primary-secret-12345".into(),
                Some("https://primary.example/v1".into()),
            )
            .await
            .unwrap();
            assert_eq!(
                core.settings
                    .read()
                    .await
                    .summary
                    .credential_origin
                    .as_deref(),
                Some("https://primary.example")
            );

            // 2. Mismatched expected_origin is rejected before writing.
            let mismatch = crate::app::actions::save_secret_for_origin(
                crate::app::actions::App::new(&core),
                "summary".into(),
                "sk-other-host-secret".into(),
                Some("https://stale.example/v1".into()),
            )
            .await
            .unwrap_err();
            assert!(
                mismatch.contains("CONFIGURATION_CONFLICT"),
                "err={mismatch}"
            );

            // 3. Changing summary base_url keeps credential_origin pinned to old origin.
            core.update_settings(json!({
                "summary": {
                    "base_url": "https://new-host.example/v1"
                }
            }))
            .await
            .unwrap();
            assert_eq!(
                core.settings
                    .read()
                    .await
                    .summary
                    .credential_origin
                    .as_deref(),
                Some("https://primary.example")
            );

            // 4. Whitespace/blank secret write must NOT rebind credential_origin to new-host.
            crate::app::actions::save_secret_for_origin(
                crate::app::actions::App::new(&core),
                "summary".into(),
                "   ".into(),
                Some("https://new-host.example/v1".into()),
            )
            .await
            .unwrap();
            assert_eq!(
                core.settings
                    .read()
                    .await
                    .summary
                    .credential_origin
                    .as_deref(),
                Some("https://primary.example")
            );

            // 5. Both summary test AND reused OpenAI TTS refuse to send old key to new-host.
            let settings = core.settings.read().await.clone();
            let sum_err = crate::integrations::services::test_summary(&settings.summary, "zh")
                .await
                .unwrap_err();
            assert!(sum_err.contains("已更换"), "sum_err={sum_err}");
            let tts_err =
                crate::integrations::services::synthesize_for_settings(&settings, "zh", "你好")
                    .await
                    .unwrap_err();
            assert!(
                tts_err.message.contains("已更换"),
                "tts_err={}",
                tts_err.message
            );

            // 6. Fallback model with separate key enforces fallback_credential_origin and snapshots upfront.
            core.update_settings(json!({
                "summary": {
                    "fallback_enabled": true,
                    "fallback_model": "gpt-4o-mini",
                    "fallback_base_url": "https://fb-a.example/v1",
                    "fallback_reuse_key": false
                }
            }))
            .await
            .unwrap();
            crate::app::actions::save_secret_for_origin(
                crate::app::actions::App::new(&core),
                "summary_fallback".into(),
                "sk-fallback-a-secret".into(),
                Some("https://fb-a.example/v1".into()),
            )
            .await
            .unwrap();
            let fb_settings = core.settings.read().await.summary.clone();
            assert_eq!(
                fb_settings.fallback_credential_origin.as_deref(),
                Some("https://fb-a.example")
            );
            let snap = crate::integrations::services::snapshot_fallback_credentials_with(
                &fb_settings,
                |slot| {
                    assert_eq!(slot, "summary_fallback");
                    Ok(Some("sk-fallback-a-secret".into()))
                },
            );
            assert!(snap.is_some());
            let (snap_cfg, snap_key) = snap.unwrap();
            assert_eq!(snap_cfg.base_url, "https://fb-a.example/v1");
            assert_eq!(snap_key, "sk-fallback-a-secret");

            // Changing fallback_base_url without saving a new fallback key invalidates fallback snapshot.
            core.update_settings(json!({
                "summary": {
                    "fallback_base_url": "https://fb-b.example/v1"
                }
            }))
            .await
            .unwrap();
            let rotated = core.settings.read().await.summary.clone();
            assert!(
                crate::integrations::services::snapshot_fallback_credentials_with(
                    &rotated,
                    |_| Ok(Some("sk-fallback-a-secret".into())),
                )
                .is_none()
            );
            let fb_err = crate::integrations::services::test_summary_fallback(&rotated, "zh")
                .await
                .unwrap_err();
            assert!(fb_err.contains("已更换"), "fb_err={fb_err}");
        })
        .await;
}

#[tokio::test]
async fn global_shortcut_replay_follows_gui_unlock_and_blocks_when_locked_or_screen_locked() {
    use super::*;
    use crate::app::core::Core;

    let dir = tempfile::tempdir().unwrap();
    let core = Core::new_for_test(dir.path()).await;
    let session = Session::new(uuid::Uuid::new_v4(), Arc::new(AtomicBool::new(true)));
    let call = Call {
        session: session.clone(),
        expected_settings_revision: None,
        operation_id: None,
        expected_configuration: None,
    };

    // Configure history password inside session A (CLI) and unlock session B (GUI).
    let cli_session = session.clone();
    let gui_session = Session::new_gui(uuid::Uuid::new_v4(), Arc::new(AtomicBool::new(true)));
    context::CALL
        .scope(call, async {
            core.configure_history_password("correct-horse-battery".into())
                .await
                .unwrap();
        })
        .await;

    // CLI-only unlock MUST NOT enable the local desktop replay shortcut!
    {
        let mut rt = core.runtime.lock().await;
        rt.presence.locked = false;
        assert!(!rt.history.is_unlocked_for_local_shortcut());
    }
    let err = core.replay_last_spoken().await.unwrap_err();
    assert!(
        err.contains("解锁"),
        "CLI-only unlock leaked shortcut: {err}"
    );

    context::CALL
        .scope(
            Call {
                session: gui_session.clone(),
                expected_settings_revision: None,
                operation_id: None,
                expected_configuration: None,
            },
            async {
                core.unlock_history("correct-horse-battery".into())
                    .await
                    .unwrap();
            },
        )
        .await;

    // Outside any session (global hotkey), screen unlocked + GUI unlocked -> passes history lock!
    {
        let mut rt = core.runtime.lock().await;
        rt.presence.locked = false;
        assert!(rt.history.is_unlocked_for_local_shortcut());
    }
    // A second CLI session unlocking and disconnecting must NOT hijack or revoke GUI's shortcut grant.
    let transient_cli = Session::new(uuid::Uuid::new_v4(), Arc::new(AtomicBool::new(true)));
    context::CALL
        .scope(
            Call {
                session: transient_cli.clone(),
                expected_settings_revision: None,
                operation_id: None,
                expected_configuration: None,
            },
            async {
                core.unlock_history("correct-horse-battery".into())
                    .await
                    .unwrap();
            },
        )
        .await;
    core.runtime
        .lock()
        .await
        .history
        .revoke_connection(transient_cli.id());
    assert!(core
        .runtime
        .lock()
        .await
        .history
        .is_unlocked_for_local_shortcut());
    let err = core.replay_last_spoken().await.unwrap_err();
    assert!(
        err.contains("暂无可重听"),
        "expected no-spoken-job error after passing history gate, got: {err}"
    );

    // Screen lock immediately blocks global shortcut replay.
    core.runtime.lock().await.presence.locked = true;
    let err = core.replay_last_spoken().await.unwrap_err();
    assert!(err.contains("解锁"), "err={err}");

    // Dual-client scenario: GUI clicks manual "Lock History" while CLI session is still unlocked.
    // Global shortcut replay MUST be blocked immediately even though CLI keeps its own grant!
    core.runtime.lock().await.presence.locked = false;
    context::CALL
        .scope(
            Call {
                session: gui_session,
                expected_settings_revision: None,
                operation_id: None,
                expected_configuration: None,
            },
            async {
                core.lock_history().await;
            },
        )
        .await;
    assert!(!core
        .runtime
        .lock()
        .await
        .history
        .is_unlocked_for_local_shortcut());
    let err = core.replay_last_spoken().await.unwrap_err();
    assert!(err.contains("解锁"), "err={err}");
    // Meanwhile CLI session still holds its own per-connection grant until revoked or locked.
    context::CALL
        .scope(
            Call {
                session: cli_session,
                expected_settings_revision: None,
                operation_id: None,
                expected_configuration: None,
            },
            async {
                assert!(core.require_history_unlocked().await.is_ok());
            },
        )
        .await;
}

#[tokio::test]
async fn calendar_ics_secret_round_trips_through_control_server_and_never_leaks_full_url() {
    use super::*;
    use crate::app::core::Core;

    let dir = tempfile::tempdir().unwrap();
    let core = Core::new_for_test(dir.path()).await;
    let (stop, _) = watch::channel(false);
    let server = Arc::new(Server {
        core: core.clone(),
        events: Arc::new(Events::new(32)),
        token: "test-server-owner-token-1234567890123456".into(),
        stop,
        workers_enabled: false,
        leases: Arc::new(crate::control::leases::Leases::default()),
        preview_control: tokio::sync::Mutex::new(()),
        request_slots: Arc::new(Semaphore::new(8)),
        safety_slots: Arc::new(Semaphore::new(4)),
        requests: Default::default(),
        preview_slots: Arc::new(Semaphore::new(2)),
    });
    let session = Session::new_gui(uuid::Uuid::new_v4(), Arc::new(AtomicBool::new(true)));
    let sub = Arc::new(Mutex::new(None));

    let rpc = |method: &str, params: Value, key: Option<&str>, expected: Option<u64>| {
        let server = server.clone();
        let sub = sub.clone();
        let session = session.clone();
        let method = method.to_owned();
        let key = key.map(str::to_owned);
        async move {
            let req = Request {
                jsonrpc: "2.0".into(),
                id: json!(1),
                method,
                params,
                request_key: key,
                expected_revision: expected,
            };
            let call = Call {
                session,
                expected_settings_revision: None,
                operation_id: None,
                expected_configuration: None,
            };
            context::CALL
                .scope(call, async { server.handle(&req, &sub).await })
                .await
        }
    };

    // 1. Seed legacy plaintext URL first to verify unrelated theme save migrates (never drops) it.
    {
        let mut s = core.settings.write().await;
        s.calendar_ics_url = "https://legacy.example.com/old-secret-999/cal.ics".into();
    }
    // Unrelated theme update must migrate & preserve the legacy ICS subscription (never lose it).
    core.update_settings(json!({"theme": "dark"}))
        .await
        .unwrap();
    let after_theme = core.snapshot().await.unwrap();
    assert_eq!(after_theme["secret_status"]["calendar_ics"], true);
    assert_eq!(after_theme["calendar_ics_host"], "legacy.example.com");
    assert!(after_theme["settings"].get("calendar_ics_url").is_none());
    assert!(!after_theme.to_string().contains("old-secret-999"));
    assert!(
        core.settings.read().await.calendar_ics_url.is_empty(),
        "legacy field should be cleared once secret storage confirms migration"
    );
    let rev_before_set = after_theme["secret_revisions"]["calendar_ics"]
        .as_u64()
        .unwrap();

    // 2. Replace via real `Server::handle` (`secrets.set`) — verifies server allowlist accepts `calendar_ics`.
    let set_res = rpc(
        "secrets.set",
        json!({
            "name": "calendar_ics",
            "value": "webcal://calendar.example.com/private/super-secret-token-xyz/basic.ics"
        }),
        Some("ics-save-1"),
        Some(rev_before_set),
    )
    .await
    .expect("Server::handle must accept secrets.set for calendar_ics");
    assert_eq!(set_res["value"]["configured"], true);
    let rev_after_set = set_res["value"]["revision"].as_u64().unwrap();

    let snap = rpc("get_snapshot", json!({}), None, None).await.unwrap();
    assert_eq!(snap["secret_status"]["calendar_ics"], true);
    assert_eq!(snap["calendar_ics_host"], "calendar.example.com");
    assert!(snap["settings"].get("calendar_ics_url").is_none());
    let encoded = snap.to_string();
    assert!(
        !encoded.contains("super-secret-token-xyz"),
        "private ICS token leaked into snapshot"
    );
    assert!(
        !encoded.contains("old-secret-999"),
        "legacy ICS token leaked into snapshot"
    );

    // 3. Remove via real `Server::handle` (`secrets.remove`) — must clear both secret and legacy URL.
    let rm_res = rpc(
        "secrets.remove",
        json!({ "name": "calendar_ics" }),
        Some("ics-remove-1"),
        Some(rev_after_set),
    )
    .await
    .expect("Server::handle must accept secrets.remove for calendar_ics");
    assert_eq!(rm_res["value"]["configured"], false);
    assert!(core.settings.read().await.calendar_ics_url.is_empty());
    let snap_after_rm = rpc("get_snapshot", json!({}), None, None).await.unwrap();
    assert_eq!(snap_after_rm["secret_status"]["calendar_ics"], false);
    assert!(snap_after_rm["calendar_ics_host"].is_null());
}

#[tokio::test]
async fn startup_env_override_pins_legacy_summary_origin_for_persisted_keys_only() {
    use crate::domain::model::Settings;

    let mut persisted_key_settings = Settings::default();
    persisted_key_settings.summary.base_url = "https://old-provider.example/v1".into();
    persisted_key_settings.summary.model = "gpt-4o-mini".into();
    persisted_key_settings.summary.credential_origin = None;
    crate::app::core::pin_legacy_origins_with(
        &mut persisted_key_settings,
        |_| "env_file".into(),
        |key| {
            (key == "ORIS_SUMMARY_BASE_URL").then(|| "https://new-env-provider.example/v1".into())
        },
    );
    assert_eq!(
        persisted_key_settings.summary.credential_origin.as_deref(),
        Some("https://old-provider.example")
    );
    persisted_key_settings.summary.base_url = "https://new-env-provider.example/v1".into();
    let err = crate::integrations::services::test_summary(&persisted_key_settings.summary, "zh")
        .await
        .unwrap_err();
    assert!(err.contains("已更换"), "err={err}");

    // Standalone legacy fallback key inheriting blank fallback_base_url MUST ALSO be pinned when
    // process_env replaces both ORIS_SUMMARY_BASE_URL and ORIS_SUMMARY_API_KEY!
    let mut env_primary_persisted_fb = Settings::default();
    env_primary_persisted_fb.summary.base_url = "https://old-provider.example/v1".into();
    env_primary_persisted_fb.summary.model = "gpt-4o-mini".into();
    env_primary_persisted_fb.summary.fallback_enabled = true;
    env_primary_persisted_fb.summary.fallback_reuse_key = false;
    env_primary_persisted_fb.summary.fallback_base_url = String::new();
    env_primary_persisted_fb.summary.fallback_model = "gpt-4o-fallback".into();
    crate::app::core::pin_legacy_origins_with(
        &mut env_primary_persisted_fb,
        |slot| {
            if slot == "summary" {
                "process_env".into()
            } else {
                "env_file".into()
            }
        },
        |key| {
            (key == "ORIS_SUMMARY_BASE_URL").then(|| "https://new-env-provider.example/v1".into())
        },
    );
    assert!(env_primary_persisted_fb.summary.credential_origin.is_none());
    assert_eq!(
        env_primary_persisted_fb
            .summary
            .fallback_credential_origin
            .as_deref(),
        Some("https://old-provider.example")
    );
    env_primary_persisted_fb.summary.base_url = "https://new-env-provider.example/v1".into();
    assert!(
        crate::integrations::services::snapshot_fallback_credentials_with(
            &env_primary_persisted_fb.summary,
            |_| Ok(Some("legacy-fb-key".into())),
        )
        .is_none(),
        "stale persisted fallback key must not be sent to env-overridden primary host"
    );
    let fb_err = crate::integrations::services::test_summary_fallback(
        &env_primary_persisted_fb.summary,
        "zh",
    )
    .await
    .unwrap_err();
    assert!(fb_err.contains("已更换"), "fb_err={fb_err}");

    // Crash recovery heals `credential_origin` from the atomic `.env` companion origin.
    let mut crashed = Settings::default();
    crashed.summary.base_url = "https://new.example/v1".into();
    crashed.summary.credential_origin = Some("https://old.example".into());
    assert!(crate::app::core::reconcile_credential_origins_with(
        &mut crashed,
        |slot| if slot == "summary" {
            "env_file".into()
        } else {
            "missing".into()
        },
        |var| (var == "ORIS_SUMMARY_API_KEY_ORIGIN").then(|| "https://new.example".into()),
    ));
    assert_eq!(
        crashed.summary.credential_origin.as_deref(),
        Some("https://new.example")
    );
}

#[tokio::test]
async fn global_player_skip_stop_and_pause_handle_subtitle_only_jobs_without_requeue_or_completion()
{
    use crate::app::core::Core;
    use crate::domain::model::Incoming;

    let dir = tempfile::tempdir().unwrap();
    let core = Core::new_for_test(dir.path()).await;
    let source = core.db.source("local-ui").await.unwrap();

    let spawn_active_subtitle = |text: &str| {
        let core = core.clone();
        let source = source.clone();
        let text = text.to_owned();
        async move {
            let job = core
                .ingest(
                    source,
                    Incoming {
                        text,
                        ..Default::default()
                    },
                    "speak",
                    None,
                )
                .await
                .unwrap();
            core.db
                .edit_job(&job.id, |j| {
                    j.status = "playing".into();
                    j.delivery_mode = Some("subtitle_only".into());
                    Ok(())
                })
                .await
                .unwrap();
            {
                let mut rt = core.runtime.lock().await;
                rt.caption_job_id = Some(job.id.clone());
                rt.playback.job_id = None;
                rt.user_paused = false;
            }
            job
        }
    };

    // 1. Skip -> stays `skipped` even after `mark_subtitle_interrupted` runs on teardown.
    let job_skip = spawn_active_subtitle("Skip subtitle").await;
    core.player_action("skip").await.unwrap();
    crate::app::scheduler::mark_subtitle_interrupted(&core, &job_skip.id).await;
    assert_eq!(core.db.job(&job_skip.id).await.unwrap().status, "skipped");
    assert!(core.runtime.lock().await.caption_job_id.is_none());

    // 2. Stop -> stays `interrupted` (MUST NOT be rewritten back to `queued`!).
    let job_stop = spawn_active_subtitle("Stop subtitle").await;
    core.player_action("stop").await.unwrap();
    crate::app::scheduler::mark_subtitle_interrupted(&core, &job_stop.id).await;
    assert_eq!(
        core.db.job(&job_stop.id).await.unwrap().status,
        "interrupted"
    );
    assert!(core.runtime.lock().await.caption_job_id.is_none());

    // 3. Pause -> clears active caption, marks `paused` (never completed/queued), and resume requeues.
    let job_pause = spawn_active_subtitle("Pause subtitle").await;
    core.player_action("pause").await.unwrap();
    crate::app::scheduler::mark_subtitle_interrupted(&core, &job_pause.id).await;
    assert_eq!(core.db.job(&job_pause.id).await.unwrap().status, "paused");
    assert!(core.runtime.lock().await.caption_job_id.is_none());
    assert_eq!(
        core.runtime.lock().await.paused_caption_job_id.as_deref(),
        Some(job_pause.id.as_str())
    );
    core.player_action("resume").await.unwrap();
    assert_eq!(core.db.job(&job_pause.id).await.unwrap().status, "queued");

    // 4. Pause pure subtitle A, then manually play audio B -> skipping B MUST NOT also skip A!
    let job_a = spawn_active_subtitle("Paused subtitle A").await;
    core.player_action("pause").await.unwrap();
    assert_eq!(core.db.job(&job_a.id).await.unwrap().status, "paused");
    let job_b = core
        .ingest(
            source.clone(),
            Incoming {
                text: "Manual audio B".into(),
                ..Default::default()
            },
            "speak",
            None,
        )
        .await
        .unwrap();
    // Manually switch playback to B (unlock screen first for job_action("play")).
    core.runtime.lock().await.presence.locked = false;
    let _ = core
        .job_action(job_b.id.clone(), "play".into(), false)
        .await;
    // Even if manual play couldn't run because native lock snapshot is true in headless test,
    // verify `player_action("skip")` while B is active NEVER also skips paused subtitle A.
    {
        let mut rt = core.runtime.lock().await;
        rt.playback.job_id = Some(job_b.id.clone());
        rt.playback.status = "playing".into();
        rt.caption_job_id = None;
    }
    core.player_action("skip").await.unwrap();
    assert_eq!(core.db.job(&job_b.id).await.unwrap().status, "skipped");
    assert_eq!(
        core.db.job(&job_a.id).await.unwrap().status,
        "paused",
        "skipping active audio B must NEVER also skip previously paused subtitle A"
    );
}

#[tokio::test]
async fn legacy_ics_migration_distinguishes_temp_env_persisted_tombstone_and_unconfigured() {
    use crate::app::core::{
        decide_legacy_ics_migration, resolve_legacy_calendar_ics, Core, LegacyIcsDecision,
    };

    let legacy = "webcal://legacy.example.com/private/token-123/basic.ics";
    // 1. Temporary launch-env override with no persisted file entry -> KEEP legacy untouched!
    assert_eq!(
        decide_legacy_ics_migration(legacy, true, None),
        LegacyIcsDecision::Keep
    );
    // 2. Explicit deletion tombstone (`Some("")`) -> CLEAR legacy, NEVER resurrect!
    assert_eq!(
        decide_legacy_ics_migration(legacy, false, Some("")),
        LegacyIcsDecision::Clear
    );
    // 3. Persisted value (`Some("https://...")`) -> CLEAR legacy, preserve newer secret!
    assert_eq!(
        decide_legacy_ics_migration(legacy, false, Some("https://new.example.com/cal.ics")),
        LegacyIcsDecision::Clear
    );
    // 4. Never configured (`None`, no process_env) -> MIGRATE normalized HTTPS URL!
    assert_eq!(
        decide_legacy_ics_migration(legacy, false, None),
        LegacyIcsDecision::Migrate("https://legacy.example.com/private/token-123/basic.ics".into())
    );

    // End-to-end tombstone check: explicit removal writes an empty tombstone; legacy settings
    // still holding an old URL must NOT resurrect it during migration or snapshot!
    let dir = tempfile::tempdir().unwrap();
    let core = Core::new_for_test(dir.path()).await;
    core.db
        .write_provider_with_settings(
            "calendar_ics",
            Some("https://first.example.com/cal.ics".into()),
            None,
            None,
            None,
        )
        .await
        .unwrap();
    // Explicitly remove -> writes empty tombstone `""` in `.env`.
    core.db
        .write_provider_with_settings("calendar_ics", None, None, None, None)
        .await
        .unwrap();
    let mut legacy_settings = core.settings.read().await.clone();
    legacy_settings.calendar_ics_url = legacy.into();
    resolve_legacy_calendar_ics(&core.db, &mut legacy_settings, false).await;
    assert!(
        legacy_settings.calendar_ics_url.is_empty(),
        "legacy URL should be cleared against explicit deletion tombstone"
    );
    let snap = core.snapshot().await.unwrap();
    assert_eq!(snap["secret_status"]["calendar_ics"], false);
    assert!(snap["calendar_ics_host"].is_null());
}

#[tokio::test]
async fn summary_auth_snapshot_aborts_on_primary_or_fallback_provider_or_key_rotation() {
    use crate::app::core::Core;

    let dir = tempfile::tempdir().unwrap();
    let core = Core::new_for_test(dir.path()).await;
    core.db
        .write_provider_with_settings("summary", Some("primary-key-a".into()), None, None, None)
        .await
        .unwrap();
    core.db
        .write_provider_with_settings(
            "summary_fallback",
            Some("fallback-key-a".into()),
            None,
            None,
            None,
        )
        .await
        .unwrap();
    {
        let mut s = core.settings.write().await;
        s.summary.base_url = "https://primary-a.example/v1".into();
        s.summary.model = "gpt-4o-mini".into();
        s.summary.credential_origin = Some("https://primary-a.example".into());
        s.summary.fallback_enabled = true;
        s.summary.fallback_reuse_key = false;
        s.summary.fallback_base_url = "https://fallback-a.example/v1".into();
        s.summary.fallback_model = "fallback-model-a".into();
        s.summary.fallback_credential_origin = Some("https://fallback-a.example".into());
    }

    let initial_fp = core.summary_auth_fingerprint().await;
    let auth = core
        .snapshot_summary_auth(Some(&initial_fp))
        .await
        .expect("initial auth snapshot must succeed");
    assert_eq!(auth.primary_secret, "primary-key-a");
    let (fb_cfg, fb_secret) = auth.fallback.expect("fallback snapshot must be present");
    assert_eq!(fb_cfg.base_url, "https://fallback-a.example/v1");
    assert_eq!(fb_secret, "fallback-key-a");

    // Rotating ONLY the independent fallback key mid-task MUST invalidate the expected fingerprint
    // so multi-stage summary, translation, reading points, mail review, and SMS batches abort.
    core.db
        .write_provider_with_settings(
            "summary_fallback",
            Some("fallback-key-b".into()),
            None,
            None,
            None,
        )
        .await
        .unwrap();
    let err = match core.snapshot_summary_auth(Some(&initial_fp)).await {
        Ok(_) => panic!("expected fingerprint mismatch after fallback key rotation"),
        Err(err) => err,
    };
    assert_eq!(
        err.kind,
        crate::domain::summary_retry::FailureKind::Configuration
    );

    // Switching fallback URL without rebinding fallback key MUST also be refused even on a fresh snapshot!
    {
        let mut s = core.settings.write().await;
        s.summary.fallback_base_url = "https://fallback-b.example/v1".into();
    }
    let fresh = core.snapshot_summary_auth(None).await.unwrap();
    assert!(
        fresh.fallback.is_none(),
        "mismatched fallback origin must drop fallback rather than send old key to new host"
    );
}

#[tokio::test]
async fn process_env_ics_override_boot_then_unset_reboot_restores_legacy_subscription() {
    use crate::app::core::resolve_legacy_calendar_ics;
    use crate::domain::model::Settings;
    use crate::storage::{db::Database, env_file::EnvStore};

    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("oris.sqlite");
    let legacy_a = "https://legacy-a.example.com/private/a-token/basic.ics";
    let temp_b = "https://temp-b.example.com/private/b-token/basic.ics";

    // Pre-upgrade state: legacy plaintext `calendar_ics_url` saved in `config.toml`.
    {
        let env0 = EnvStore::open(dir.path(), Default::default()).unwrap();
        let db0 = Database::open(&db_path)
            .unwrap()
            .with_files(dir.path(), env0)
            .await
            .unwrap();
        let s = Settings {
            calendar_ics_url: legacy_a.into(),
            ..Default::default()
        };
        db0.save_settings_intent(&s, None, false, false)
            .await
            .unwrap();
    }

    // Boot #1: started with temporary launch-env override B (and an unrelated OS var that must be filtered out).
    let filtered = crate::storage::config::filter_process_overrides([
        ("ORIS_CALENDAR_ICS_URL", temp_b),
        ("UNRELATED_SHELL_SECRET", "must-ignore"),
    ]);
    assert_eq!(
        filtered.get("ORIS_CALENDAR_ICS_URL").map(String::as_str),
        Some(temp_b)
    );
    assert!(!filtered.contains_key("UNRELATED_SHELL_SECRET"));
    {
        let env1 = EnvStore::open(dir.path(), filtered).unwrap();
        let db1 = Database::open(&db_path)
            .unwrap()
            .with_files(dir.path(), env1.clone())
            .await
            .unwrap();
        let mut settings1 = db1.settings().await.unwrap();
        assert_eq!(settings1.calendar_ics_url, legacy_a);
        resolve_legacy_calendar_ics(&db1, &mut settings1, true).await;
        // Temporary override B stays active, while legacy A is preserved in config.toml!
        assert_eq!(env1.get("ORIS_CALENDAR_ICS_URL").as_deref(), Some(temp_b));
        assert_eq!(settings1.calendar_ics_url, legacy_a);
        assert_eq!(db1.settings().await.unwrap().calendar_ics_url, legacy_a);
    }

    // Boot #2: restarted WITHOUT temporary env override B -> legacy A migrates and is restored!
    {
        let env2 = EnvStore::open(dir.path(), Default::default()).unwrap();
        let db2 = Database::open(&db_path)
            .unwrap()
            .with_files(dir.path(), env2.clone())
            .await
            .unwrap();
        let mut settings2 = db2.settings().await.unwrap();
        assert_eq!(settings2.calendar_ics_url, legacy_a);
        resolve_legacy_calendar_ics(&db2, &mut settings2, true).await;
        assert_eq!(env2.get("ORIS_CALENDAR_ICS_URL").as_deref(), Some(legacy_a));
        assert!(settings2.calendar_ics_url.is_empty());
        assert!(db2.settings().await.unwrap().calendar_ics_url.is_empty());
    }
}

#[tokio::test]
async fn speech_auth_snapshot_reusing_summary_key_blocks_cross_origin_and_tracks_rotation() {
    use crate::app::core::Core;

    let dir = tempfile::tempdir().unwrap();
    let core = Core::new_for_test(dir.path()).await;
    core.db
        .write_provider_with_settings("summary", Some("summary-key-a".into()), None, None, None)
        .await
        .unwrap();
    {
        let mut s = core.settings.write().await;
        s.speech.provider = "openai".into();
        s.speech.openai.reuse_summary_credentials = true;
        s.summary.base_url = "https://gateway-a.example/v1".into();
        s.summary.credential_origin = Some("https://gateway-a.example".into());
    }

    let auth_a = core.snapshot_speech_auth().await.unwrap();
    assert_eq!(
        auth_a.settings.summary.base_url,
        "https://gateway-a.example/v1"
    );
    assert_eq!(auth_a.secret, "summary-key-a");

    // Switching summary URL without saving a matching key must be rejected immediately.
    {
        let mut s = core.settings.write().await;
        s.summary.base_url = "https://gateway-b.example/v1".into();
    }
    let err = match core.snapshot_speech_auth().await {
        Ok(_) => panic!("expected origin mismatch error for reused summary TTS key"),
        Err(err) => err,
    };
    assert!(err.message.contains("已更换"), "err={}", err.message);

    // After saving matching key-b for gateway-b, foreground retry gets paired (gateway-b, key-b)
    // and a new account fingerprint so stale prefetch from gateway-a aborts.
    core.db
        .write_provider_with_settings("summary", Some("summary-key-b".into()), None, None, None)
        .await
        .unwrap();
    {
        let mut s = core.settings.write().await;
        s.summary.credential_origin = Some("https://gateway-b.example".into());
    }
    let auth_b = core.snapshot_speech_auth().await.unwrap();
    assert_eq!(
        auth_b.settings.summary.base_url,
        "https://gateway-b.example/v1"
    );
    assert_eq!(auth_b.secret, "summary-key-b");
    assert_ne!(auth_a.account_fingerprint, auth_b.account_fingerprint);
}

#[tokio::test]
async fn sms_prepare_with_retry_keeps_claim_retryable_when_provider_changes_mid_batch() {
    use crate::app::live_sms::{prepare_with_retry, PrepareFailure, Prepared};
    use crate::domain::mail_policy::Purpose;
    use crate::domain::mail_review::Analysis;
    use crate::platform::sms::Message;

    let dir = tempfile::tempdir().unwrap();
    let core = crate::app::core::Core::new_for_test(dir.path()).await;
    let source = crate::domain::model::Source {
        id: "sms-source".into(),
        name: "SMS".into(),
        kind: "sms".into(),
        enabled: true,
        summary_enabled: true,
        sensitivity: "normal".into(),
        token_hint: None,
        created_at: 1,
        config: serde_json::json!({}),
        revision: 0,
    };
    let message = Message {
        guid: "sms-guid-retry-1".into(),
        sender: "Bank".into(),
        service: "SMS".into(),
        received_at: crate::domain::model::now_ms(),
        body: "【银行】您的账单已出，请于本周五前核对。".into(),
    };

    // First pass: provider switches between sms_claim and analyze -> RetryLater keeps claim open!
    let first = prepare_with_retry(&core.db, &source, &message, || async {
        Err(PrepareFailure::RetryLater)
    })
    .await
    .unwrap();
    assert!(matches!(first, Prepared::RetryLater));

    // Next poll cycle: MUST re-claim and classify (NOT return Duplicate!).
    let second = prepare_with_retry(&core.db, &source, &message, || async {
        Ok(Some(Analysis {
            category: "important".into(),
            summary: "银行账单提醒，需本周五前核对。".into(),
            reason: "银行账单通知".into(),
            evidence: "账单已出".into(),
            deadline: None,
            basis: "body".into(),
            output_language: "zh".into(),
            fallback_reason: None,
            purpose: Some(Purpose {
                kind: "service_notice".into(),
                substantive_notice: true,
                evidence: "账单已出".into(),
            }),
            verification: None,
            presentation: None,
        }))
    })
    .await
    .unwrap();
    assert!(
        matches!(second, Prepared::Classified(_)),
        "RetryLater SMS was permanently dropped instead of being retried"
    );
}

#[test]
fn subtitle_teardown_never_clears_another_jobs_manual_grant() {
    let mut rt = crate::app::core::Runtime {
        caption_job_id: Some("subtitle-a".into()),
        manual_grant: Some("replay-b".into()),
        user_paused: false,
        ..Default::default()
    };

    crate::app::scheduler::release_subtitle_runtime(&mut rt, "subtitle-a", true);
    assert!(rt.caption_job_id.is_none());
    assert_eq!(
        rt.manual_grant.as_deref(),
        Some("replay-b"),
        "subtitle A teardown must not clear replay B's manual_grant"
    );

    // When the grant belongs to subtitle A itself, teardown DOES clear it.
    rt.manual_grant = Some("subtitle-a".into());
    crate::app::scheduler::release_subtitle_runtime(&mut rt, "subtitle-a", false);
    assert!(rt.manual_grant.is_none());
}

#[tokio::test]
async fn test_connection_uses_synchronized_auth_snapshot_for_tts_and_fallback() {
    use crate::app::core::Core;

    let dir = tempfile::tempdir().unwrap();
    let core = Core::new_for_test(dir.path()).await;
    core.db
        .write_provider_with_settings("summary", Some("summary-key-a".into()), None, None, None)
        .await
        .unwrap();
    core.db
        .write_provider_with_settings(
            "summary_fallback",
            Some("fallback-key-a".into()),
            None,
            None,
            None,
        )
        .await
        .unwrap();
    {
        let mut s = core.settings.write().await;
        s.speech.provider = "openai".into();
        s.speech.openai.reuse_summary_credentials = true;
        s.summary.base_url = "https://gateway-b.example/v1".into();
        s.summary.credential_origin = Some("https://gateway-a.example".into());
        s.summary.fallback_enabled = true;
        s.summary.fallback_reuse_key = false;
        s.summary.fallback_base_url = "https://fallback-b.example/v1".into();
        s.summary.fallback_model = "fallback-model".into();
        s.summary.fallback_credential_origin = Some("https://fallback-a.example".into());
    }

    let tts_err = core
        .test_connection("tts_openai", None)
        .await
        .expect_err("tts_openai test_connection must refuse cross-origin reused summary key");
    assert!(tts_err.contains("已更换"), "tts_err={tts_err}");

    let fb_err = core
        .test_connection("summary_fallback", None)
        .await
        .expect_err("summary_fallback test_connection must refuse cross-origin fallback key");
    assert!(fb_err.contains("已更换"), "fb_err={fb_err}");
}

#[tokio::test]
async fn sms_inflight_failure_after_provider_switch_stays_retryable_instead_of_dropping() {
    use crate::app::live_sms::{map_sms_analyze_outcome, prepare_with_retry, Prepared};
    use crate::domain::mail_policy::Purpose;
    use crate::domain::mail_review::Analysis;
    use crate::domain::summary_retry::{FailureKind, SummaryFailure};
    use crate::integrations::services::MailAnalysisError;
    use crate::platform::sms::Message;

    let dir = tempfile::tempdir().unwrap();
    let core = crate::app::core::Core::new_for_test(dir.path()).await;
    core.db
        .write_provider_with_settings("summary", Some("key-a".into()), None, None, None)
        .await
        .unwrap();
    let batch_auth_fp = core.summary_auth_fingerprint().await;

    let source = crate::domain::model::Source {
        id: "sms-source-inflight".into(),
        name: "SMS".into(),
        kind: "sms".into(),
        enabled: true,
        summary_enabled: true,
        sensitivity: "normal".into(),
        token_hint: None,
        created_at: 1,
        config: serde_json::json!({}),
        revision: 0,
    };
    let message = Message {
        guid: "sms-guid-inflight-rotate".into(),
        sender: "Bank".into(),
        service: "SMS".into(),
        received_at: crate::domain::model::now_ms(),
        body: "【银行】您的账单已出，请查收。".into(),
    };

    // Simulate an in-flight failure from provider A AFTER the user rotated to provider B key:
    // `map_sms_analyze_outcome` must classify it as `RetryLater` so the SMS is NOT dropped!
    let first = prepare_with_retry(&core.db, &source, &message, || async {
        core.db
            .write_provider_with_settings("summary", Some("key-b".into()), None, None, None)
            .await
            .unwrap();
        let stale_err = MailAnalysisError {
            message: "old provider 401".into(),
            failure: SummaryFailure::new(FailureKind::Authentication, "old provider 401"),
            content: false,
        };
        map_sms_analyze_outcome(&core, &batch_auth_fp, Ok(Err(stale_err))).await
    })
    .await
    .unwrap();
    assert!(matches!(first, Prepared::RetryLater));

    // Next poll cycle MUST re-claim and classify the SMS (not treat it as Duplicate).
    let second = prepare_with_retry(&core.db, &source, &message, || async {
        Ok(Some(Analysis {
            category: "important".into(),
            summary: "银行账单已出，请查收。".into(),
            reason: "银行账单通知".into(),
            evidence: "账单已出".into(),
            deadline: None,
            basis: "body".into(),
            output_language: "zh".into(),
            fallback_reason: None,
            purpose: Some(Purpose {
                kind: "service_notice".into(),
                substantive_notice: true,
                evidence: "账单已出".into(),
            }),
            verification: None,
            presentation: None,
        }))
    })
    .await
    .unwrap();
    assert!(
        matches!(second, Prepared::Classified(_)),
        "SMS whose in-flight request failed during provider rotation must stay retryable"
    );
}

#[tokio::test]
async fn delivery_speech_cache_scope_rejects_mid_prefetch_account_or_voice_rotation() {
    use crate::app::core::Core;

    let dir = tempfile::tempdir().unwrap();
    let core = Core::new_for_test(dir.path()).await;
    core.db
        .write_provider_with_settings("summary", Some("key-a".into()), None, None, None)
        .await
        .unwrap();
    {
        let mut s = core.settings.write().await;
        s.speech.provider = "openai".into();
        s.speech.openai.reuse_summary_credentials = true;
        s.summary.base_url = "https://gateway-a.example/v1".into();
        s.summary.credential_origin = Some("https://gateway-a.example".into());
    }
    let initial_settings = core.settings.read().await.clone();
    let auth_a = core.snapshot_speech_auth().await.unwrap();
    assert!(crate::app::scheduler::speech_cache_scope_matches(
        &initial_settings,
        &auth_a.account_fingerprint,
        &auth_a,
    ));

    // 1. Account/gateway rotation invalidates cache scope so foreground retry requeues for a fresh key.
    core.db
        .write_provider_with_settings("summary", Some("key-b".into()), None, None, None)
        .await
        .unwrap();
    let auth_b = core.snapshot_speech_auth().await.unwrap();
    assert!(!crate::app::scheduler::speech_cache_scope_matches(
        &initial_settings,
        &auth_a.account_fingerprint,
        &auth_b,
    ));

    // 2. Voice setting change under the same account also invalidates cache scope.
    let mut auth_voice_changed = auth_a.clone();
    auth_voice_changed.settings.speech.openai.instructions = "Speak faster.".into();
    assert!(!crate::app::scheduler::speech_cache_scope_matches(
        &initial_settings,
        &auth_a.account_fingerprint,
        &auth_voice_changed,
    ));
}
