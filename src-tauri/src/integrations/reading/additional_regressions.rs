use super::*;
#[test]
fn source_ranges_keep_body_numbers_distinct_from_footer_numbers() {
    let body = "500 USD is due.\n500 Main St\n© 2026 Example\nPrivacy Policy | Terms of Service";
    let event = EventRecord {
        id: "e".into(),
        source_id: "s".into(),
        source: "Synthetic".into(),
        source_kind: "mail".into(),
        mail_identity: None,
        mail_date: None,
        title: "Synthetic".into(),
        body: body.into(),
        conversation_id: String::new(),
        priority: "normal".into(),
        sensitivity: "normal".into(),
        created_at: 1,
        handled: false,
    };
    let mut job:Job=serde_json::from_value(json!({"id":"j","source_id":"s","source_name":"s","kind":"event","title":"Synthetic","text":"Brief","original_text":body,"event_ids":["e"],"status":"completed","wait_reason":null,"error":null,"priority":"normal","sensitivity":"normal","created_at":1,"updated_at":1,"ready_at":1,"expires_at":null,"handled":false})).unwrap();
    job.content.facts = vec![
        Fact {
            event_id: "e".into(),
            start: 0,
            end: 3,
            quote: "500".into(),
            text: "500".into(),
            kind: "critical_source".into(),
        },
        Fact {
            event_id: "e".into(),
            start: body.find("500 Main").unwrap(),
            end: body.find("500 Main").unwrap() + 11,
            quote: "500 Main St".into(),
            text: "500 Main St".into(),
            kind: "critical_source".into(),
        },
    ];
    let result = relevant(&job, &[event]);
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].0, 0);
}
#[test]
fn dates_support_target_language_formatting_without_accepting_a_changed_deadline() {
    let f = Fact {
        event_id: "e".into(),
        start: 0,
        end: 1,
        quote: "Pay 500 USD by 2026-12-31 only if approved.".into(),
        text: String::new(),
        kind: "critical_source".into(),
    };
    let good = json!({"points":[{"topic":"Invoice deadline","summary":"The source sets December 31, 2026 as the deadline for 500 USD; pay only if approval is confirmed.","evidence":[0]}]});
    assert!(validate(&good, &[(0, f.clone())], "en").is_ok());
    let mut bad = good;
    bad["points"][0]["summary"]=json!("The source sets November 31, 2026 as the deadline for 500 USD; pay only if approval is confirmed.");
    assert!(validate(&bad, &[(0, f)], "en").is_err());
}
