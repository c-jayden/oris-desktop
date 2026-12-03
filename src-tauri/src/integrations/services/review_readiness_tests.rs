#[test]
fn configured_fields_and_usable_secret_are_all_required() {
    let mut config = super::SummarySettings {
        context_tokens: 16384,
        base_url: "".into(),
        model: "".into(),
        ..Default::default()
    };
    assert_eq!(
        super::review_missing(&config, false),
        vec!["service", "model", "key"]
    );
    config.base_url = "https://api.example.test/v1".into();
    config.model = "fixture".into();
    assert_eq!(super::review_missing(&config, false), vec!["key"]);
    assert!(super::review_missing(&config, true).is_empty());
}

#[test]
fn summary_style_and_fallback_target_resolve_cleanly() {
    assert!(crate::domain::spoken::style_policy("standard").is_empty());
    assert!(crate::domain::spoken::style_policy("concise").contains("CONCISE"));
    assert!(crate::domain::spoken::style_policy("detailed").contains("DETAILED"));

    let mut config = super::SummarySettings {
        base_url: "https://primary.example/v1".into(),
        model: "gpt-4o".into(),
        fallback_enabled: false,
        fallback_model: "gpt-4o-mini".into(),
        ..Default::default()
    };
    assert!(config.fallback_target().is_none());

    config.fallback_enabled = true;
    assert_eq!(
        config.fallback_target(),
        Some((
            "https://primary.example/v1".into(),
            "gpt-4o-mini".into(),
            "summary"
        ))
    );

    config.fallback_base_url = "https://backup.example/v1".into();
    config.fallback_reuse_key = false;
    assert_eq!(
        config.fallback_target(),
        Some((
            "https://backup.example/v1".into(),
            "gpt-4o-mini".into(),
            "summary_fallback"
        ))
    );
}
