use super::*;
#[test]
fn mixed_business_localization_cannot_repeat_codes_but_keeps_order_numbers() {
    let mail = MailMessage {
        uid: 1,
        subject: "Account update".into(),
        from: "Fixture".into(),
        date: String::new(),
        body: "Your account settings changed. Verification code: 482916. Order number: 773311."
            .into(),
    };
    assert!(reject_spoken_codes(
        &mail,
        "The email says account settings changed. Use 482916."
    )
    .is_err());
    assert!(reject_spoken_codes(&mail, "邮件提到账户设置更新，验证码为482916。").is_err());
    assert!(reject_spoken_codes(
        &mail,
        "The email reports an account update for order 773311."
    )
    .is_ok());
    for code in ["aBcDef", "abcdef"] {
        let mut mail = mail.clone();
        mail.body = format!("Account update. Verification code: {code}. Order number: 773311.");
        assert!(reject_spoken_codes(&mail, &format!("Use {code}.")).is_err());
        assert!(reject_spoken_codes(&mail, "Account update for order 773311.").is_ok());
    }
}
