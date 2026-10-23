#[test]
fn configured_fields_and_usable_secret_are_all_required() {
    let mut config = super::SummarySettings {
        context_tokens: 16384,
        base_url: "".into(),
        model: "".into(),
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
