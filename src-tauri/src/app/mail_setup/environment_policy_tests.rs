#[test]
fn environment_owned_mail_can_be_tested_without_allowing_an_ineffective_gui_save() {
    assert!(super::authorize_mode("mail-env", false, Some("imap.example.com".into())).is_ok());
    assert!(super::authorize_mode("mail-env", true, Some("imap.example.com".into())).is_err());
    assert!(super::authorize_mode("mail-env", true, None).is_ok());
}
