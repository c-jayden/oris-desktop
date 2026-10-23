use super::*;
#[test]
fn direct_response_policy_is_scoped_to_verified_hybrid_models() {
    let mut config = SummarySettings {
        model: "qwen3.8-max-0902".into(),
        ..SummarySettings::default()
    };
    let payload = content_payload(
        &config,
        "data only".into(),
        &json!({"body":"fixture"}),
        true,
    );
    assert_eq!(payload["enable_thinking"], false);
    assert_eq!(payload["model"], config.model);
    assert!(content_payload(&config, "data".into(), &json!({}), false)
        .get("enable_thinking")
        .is_none());
    for name in ["qwen3.8-2.4t-a95b", "other-model"] {
        config.model = name.into();
        assert!(content_payload(&config, "data".into(), &json!({}), true)
            .get("enable_thinking")
            .is_none());
    }
}
