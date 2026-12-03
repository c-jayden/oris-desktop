use super::*;
#[test]
fn pronunciation_rules_are_sent_without_rewriting_original_text() {
    let mut settings = SpeechSettings::default();
    let payload = speech_payload(&settings, "zh", "ORIS is ready.");
    assert_eq!(payload["text"], "ORIS is ready.");
    assert_eq!(payload["voice_setting"]["speed"], json!(1.1));
    assert_eq!(payload["voice_setting"]["pitch"], json!(-1));
    assert_eq!(payload["pronunciation_dict"]["tone"][0], "ORIS/Oris");
    settings.pronunciation_dict.tone.clear();
    assert!(speech_payload(&settings, "zh", "ORIS")
        .get("pronunciation_dict")
        .is_none());
}

fn fixture_event(kind: &str, id: &str, body: &str) -> EventRecord {
    serde_json::from_value(json!({"id":id,"source_id":"source","source_kind":kind,"source":"receiving-account@example.test","title":"测试邮件","body":body,"conversation_id":format!("session-{id}"),"priority":"normal","sensitivity":"normal","created_at":1,"handled":false})).unwrap()
}
#[test]
fn actual_request_projection_routes_single_same_kind_and_mixed_events() {
    let mail=fixture_event("mail","m","发件人：Jayden Huang <sender@example.test>\n你好，测试 ORIS。\nSent from my iPhone\n请于10月20日17点前联系签名中的 support@example.test。");
    let notification = fixture_event(
        "notification",
        "n",
        "发件人：这是应用通知内容，不是邮件格式依据",
    );
    let webhook = fixture_event("webhook", "w", "Codex 本轮处理已结束");
    for event in [&mail, &notification, &webhook] {
        let inputs = summary_inputs(std::slice::from_ref(event));
        assert_eq!(inputs[0]["kind"], event.source_kind);
        let same = summary_inputs(&[
            event.clone(),
            fixture_event(&event.source_kind, "second", "Another update"),
        ]);
        assert_eq!(same.len(), 2);
        assert_eq!(same[1]["kind"], event.source_kind);
    }
    let mixed = summary_inputs(&[mail.clone(), notification.clone(), webhook]);
    assert_eq!(mixed[0]["sender"], "Jayden Huang");
    assert!(mixed[0].get("source").is_none());
    assert!(mixed[0]["body"]
        .as_str()
        .unwrap()
        .contains("10月20日17点前联系签名中的 support@example.test"));
    assert!(mixed[0]["body"]
        .as_str()
        .unwrap()
        .contains("Sent from my iPhone"));
    assert_eq!(mixed[1]["body"], notification.body);
    assert!(mixed[1].get("sender").is_none());
    assert_eq!(mixed[2]["conversation_id"], "session-w");
    assert_eq!(mixed.len(), 3);
    assert!(mail
        .body
        .contains("发件人：Jayden Huang <sender@example.test>"));
}
#[test]
fn missing_mail_body_is_explicit_and_unknown_types_are_not_guessed() {
    let unavailable = summary_inputs(&[fixture_event(
        "mail",
        "m",
        "发件人：Sender\n[Text body could not be decoded. Attachments were not fetched.]",
    )]);
    assert_eq!(unavailable[0]["body_available"], false);
    assert_eq!(unavailable[0]["body"], "");
    let unknown = summary_inputs(&[fixture_event("", "old", "发件人：Some sender\nmessage")]);
    assert_eq!(unknown[0]["kind"], "");
    assert!(unknown[0].get("sender").is_none());
}
#[test]
fn briefing_rejects_omitted_unknown_and_duplicate_events() {
    let allowed = HashSet::from(["a".to_string(), "b".to_string()]);
    assert!(parse_summary(
        json!({"summary":"One update","source_ids":["a"]}),
        &allowed,
        true
    )
    .is_err());
    assert!(parse_summary(
        json!({"summary":"Updates","source_ids":["a","b","b"]}),
        &allowed,
        true
    )
    .is_err());
    assert!(parse_summary(
        json!({"summary":"Updates","source_ids":["a","other"]}),
        &allowed,
        true
    )
    .is_err());
    let complete = parse_summary(
        json!({"summary":"Two updates","source_ids":["b","a"]}),
        &allowed,
        true,
    )
    .unwrap();
    assert_eq!(complete.covered_event_ids, ["b", "a"]);
    assert_eq!(complete.text, "Two updates");
    assert!(parse_summary(
        json!({"summary":"One update","source_ids":["a"]}),
        &allowed,
        false
    )
    .is_ok());
}
