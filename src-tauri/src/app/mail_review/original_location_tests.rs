use super::*;
#[test]
fn original_reload_is_bound_to_the_same_account_folder_and_message_identity() {
    let mut config = MailConfig {
        host: "imap.example.test".into(),
        username: "fixture@example.test".into(),
        mailbox: "INBOX".into(),
        ..Default::default()
    };
    let location: (String, String, u32, u32) = (account(&config), "INBOX".into(), 42, 7);
    let key = identity(&location.0, &location.1, location.2, location.3);
    validate_original_location(&config, &key, &location).unwrap();
    config.mailbox = "inbox".into();
    validate_original_location(&config, &key, &location).unwrap();
    config.mailbox = "Archive".into();
    assert!(validate_original_location(&config, &key, &location).is_err());
    config.mailbox = "INBOX".into();
    config.username = "other@example.test".into();
    assert!(validate_original_location(&config, &key, &location).is_err());
    config.username = "fixture@example.test".into();
    assert!(validate_original_location(&config, "wrong-message", &location).is_err());
    let wrong_uid = (location.0.clone(), location.1.clone(), location.2, 8);
    assert!(validate_original_location(&config, &key, &wrong_uid).is_err());
}

#[test]
fn multi_folder_review_uses_primary_mailbox_and_accepts_member_folders() {
    let config = MailConfig {
        host: "imap.example.test".into(),
        username: "fixture@example.test".into(),
        mailbox: "INBOX, Work, Alerts".into(),
        ..Default::default()
    };
    assert_eq!(config.primary_mailbox(), "INBOX");

    let mut run = ReviewRun {
        id: "r1".into(),
        source_id: "s1".into(),
        source_name: "Mail".into(),
        account_label: "fixture".into(),
        from: "2026-01-01".into(),
        through: "2026-01-02".into(),
        account: account(&config),
        mailbox: config.primary_mailbox(),
        uid_validity: 1,
        state: "ready".into(),
        total: 0,
        completed: 0,
        failed: 0,
        error: None,
        created_at: 1,
        updated_at: 1,
        attempt: String::new(),
        model: String::new(),
        output_language: "zh".into(),
    };
    let resolved = resolve_review_mailbox_config(&config, &run).unwrap();
    assert_eq!(resolved.mailbox, "INBOX");

    run.mailbox = "Work".into();
    let resolved_work = resolve_review_mailbox_config(&config, &run).unwrap();
    assert_eq!(resolved_work.mailbox, "Work");

    run.mailbox = "Archive".into();
    assert!(resolve_review_mailbox_config(&config, &run).is_err());
}
