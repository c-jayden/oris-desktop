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
