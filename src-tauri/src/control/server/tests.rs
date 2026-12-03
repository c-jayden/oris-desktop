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
