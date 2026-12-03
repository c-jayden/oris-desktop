use super::*;

#[test]
fn model_specific_request_options_preserve_the_stage_budget() {
    for (model, limit_key, fast) in [
        ("gpt-6.1-terra", "max_completion_tokens", false),
        ("gpt-5-mini", "max_completion_tokens", false),
        ("openai/o3-mini", "max_completion_tokens", false),
        ("gpt-4o", "max_tokens", false),
        ("gpt-oss-20b", "max_tokens", false),
        ("qwen3.8-max-0902", "max_tokens", true),
        ("qwen3.8-flash", "max_tokens", true),
        ("qwen3.8-2.4t-a95b", "max_tokens", false),
        ("other-model", "max_tokens", false),
    ] {
        let config = SummarySettings {
            model: model.into(),
            ..SummarySettings::default()
        };
        let payload = content_payload(
            &config,
            "data only".into(),
            &json!({"body":"fixture"}),
            1536,
        );
        assert_eq!(payload["model"], model);
        assert_eq!(payload[limit_key], 1536);
        assert_ne!(
            payload.get("max_tokens").is_some(),
            payload.get("max_completion_tokens").is_some()
        );
        assert_eq!(
            payload.get("enable_thinking").and_then(Value::as_bool),
            fast.then_some(false)
        );
    }
}
