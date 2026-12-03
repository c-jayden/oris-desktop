#[test]
fn local_credential_comparison_handles_missing_and_changed_bytes() {
    assert!(super::same_token("owner-fixture", "owner-fixture"));
    assert!(!super::same_token("owner-fixture", "owner-fixturE"));
    assert!(!super::same_token("owner-fixture", ""));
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

    // Configure history password inside session A (e.g. CLI) and also unlock session B (e.g. GUI).
    let cli_session = session.clone();
    let gui_session = Session::new(uuid::Uuid::new_v4(), Arc::new(AtomicBool::new(true)));
    context::CALL
        .scope(call, async {
            core.configure_history_password("correct-horse-battery".into())
                .await
                .unwrap();
        })
        .await;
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
async fn calendar_ics_secret_is_write_only_and_never_leaks_full_url_into_snapshot() {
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
            crate::app::actions::save_secret_for_origin(
                crate::app::actions::App::new(&core),
                "calendar_ics".into(),
                "webcal://calendar.example.com/private/super-secret-token-xyz/basic.ics".into(),
                None,
            )
            .await
            .unwrap();
            let snap = core.snapshot().await.unwrap();
            assert_eq!(snap["secret_status"]["calendar_ics"], true);
            assert!(snap["settings"].get("calendar_ics_url").is_none());
            let encoded = snap.to_string();
            assert!(
                !encoded.contains("super-secret-token-xyz"),
                "private ICS token leaked into snapshot"
            );
        })
        .await;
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

    // When the key itself also comes from process_env, startup does NOT block the paired env URL.
    let mut env_key_settings = Settings::default();
    env_key_settings.summary.base_url = "https://old-provider.example/v1".into();
    env_key_settings.summary.credential_origin = None;
    crate::app::core::pin_legacy_origins_with(
        &mut env_key_settings,
        |_| "process_env".into(),
        |key| {
            (key == "ORIS_SUMMARY_BASE_URL").then(|| "https://new-env-provider.example/v1".into())
        },
    );
    assert!(env_key_settings.summary.credential_origin.is_none());
}

#[tokio::test]
async fn global_player_skip_finalizes_subtitle_only_caption_job_without_requeue() {
    use crate::app::core::Core;
    use crate::domain::model::Incoming;

    let dir = tempfile::tempdir().unwrap();
    let core = Core::new_for_test(dir.path()).await;
    let source = core.db.source("local-ui").await.unwrap();
    let job = core
        .ingest(
            source,
            Incoming {
                text: "Pure subtitle announcement".into(),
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
    }

    core.player_action("skip").await.unwrap();
    let updated = core.db.job(&job.id).await.unwrap();
    assert_eq!(updated.status, "skipped");
    assert!(core.runtime.lock().await.caption_job_id.is_none());
}
