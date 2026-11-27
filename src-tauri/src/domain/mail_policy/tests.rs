use super::*;
fn message(body: &str) -> MailMessage {
    MailMessage {
        uid: 1,
        subject: "登录验证".into(),
        from: "Example <security@example.test>".into(),
        date: "2026-10-16T04:00:00Z".into(),
        body: body.into(),
    }
}
fn analysis(reason: &str) -> Analysis {
    Analysis {
        presentation: None,
        output_language: "zh".into(),
        purpose: None,
        verification: None,
        basis: "body".into(),
        fallback_reason: None,
        category: "low".into(),
        summary: "功能介绍".into(),
        reason: reason.into(),
        evidence: "功能".into(),
        deadline: None,
    }
}
fn candidate(code: &str, evidence: &str) -> CodeCandidate {
    CodeCandidate {
        code: code.into(),
        evidence: evidence.into(),
        expires_at: None,
        valid_for_seconds: None,
        expiry_evidence: None,
        expired: false,
    }
}
fn now() -> i64 {
    chrono::DateTime::parse_from_rfc3339("2026-10-16T04:01:00Z")
        .unwrap()
        .timestamp_millis()
}
#[test]
fn marketing_requires_explicit_classification_and_protects_real_account_notices() {
    let low = analysis("一般信息，无需操作");
    assert!(!is_promotion(&low, Some(&message("新功能"))));
    let promo = analysis("这是一封产品功能营销邮件");
    assert!(is_promotion(&promo, Some(&message("欢迎体验新功能"))));
    for body in [
        "优惠活动。您的账户已停用，请申诉。",
        "营销内容。您的账户申请已通过，请继续设置。",
        "Product promotion. Your application has been approved.",
        "营销邮件，但支付失败，请更新付款方式",
    ] {
        assert!(!is_promotion(&promo, Some(&message(body))));
    }
    assert!(!is_promotion(
        &analysis("This is not a promotional email"),
        Some(&message("Update"))
    ));
    let mut typed = promo.clone();
    typed.purpose = Some(Purpose {
        kind: "uncertain".into(),
        evidence: "功能".into(),
        substantive_notice: false,
    });
    assert!(!is_promotion(&typed, None));
    typed.purpose = Some(Purpose {
        kind: "promotion".into(),
        evidence: "功能".into(),
        substantive_notice: true,
    });
    assert!(!is_promotion(&typed, None));
}
#[test]
fn code_must_be_exact_and_near_its_own_verification_label_not_an_order_number() {
    let mail = message("您的验证码：482916。订单号：739104。");
    assert!(valid_code_identity(&mail, &candidate("482916", &mail.body)));
    assert!(!valid_code_identity(
        &mail,
        &candidate("739104", &mail.body)
    ));
    assert!(!valid_code_identity(
        &mail,
        &candidate("482917", &mail.body)
    ));
    assert!(!valid_code_identity(&mail, &candidate("8291", &mail.body)));
    assert!(!valid_code_identity(
        &mail,
        &candidate("482916", "验证码482916但这段话不在原文")
    ));
}
#[test]
fn common_login_labels_and_code_first_layouts_are_supported_but_ambiguity_is_not() {
    for body in [
        "123456 is your verification code.",
        "Your login code: 123456",
        "Sign-in code: 123456",
        "Authentication code: 123456",
        "123456 是您的登录代码。",
        "登录代码：123456。订单号：998877。",
        "Order number: 998877. Your verification code is 123456.",
        "Order number: 998877. 123456 is your login code.",
    ] {
        let mail = message(body);
        assert!(
            valid_code_identity(&mail, &candidate("123456", body)),
            "{body}"
        );
    }
    for body in [
        "Order number: 123456. Your verification code is 998877.",
        "123456 is your order number. Your login code is 998877.",
        "验证码：123456。备用验证码：998877。",
        "登录代码：123456 或 998877。",
    ] {
        let mail = message(body);
        assert!(
            !valid_code_identity(&mail, &candidate("123456", body)),
            "{body}"
        );
    }
    let mail = message("Your verification code is 123456. Again: 123456.");
    assert!(valid_code_identity(&mail, &candidate("123456", &mail.body)));
}
#[test]
fn freshness_expiry_forwarding_and_missing_dates_fail_closed() {
    let mut mail = message("Your verification code is 482916. Valid for 5 minutes.");
    let mut code = candidate("482916", &mail.body);
    assert!(fresh_code(&mail, &code, now()).is_some());
    assert!(fresh_code(&mail, &code, now() + 300_000).is_none());
    mail.date.clear();
    assert!(fresh_code(&mail, &code, now()).is_none());
    mail = message("您的验证码：482916。有效期30秒。");
    code = candidate("482916", &mail.body);
    assert!(fresh_code(&mail, &code, now()).is_none());
    mail = message("验证码：482916。验证码已过期。");
    code = candidate("482916", &mail.body);
    assert!(fresh_code(&mail, &code, now()).is_none());
    mail = message("Your verification code is 482916. Valid for thirty seconds.");
    code = candidate("482916", &mail.body);
    assert!(fresh_code(&mail, &code, now()).is_none());
    mail = message("验证码：482916");
    mail.subject = "Fwd: code".into();
    code = candidate("482916", &mail.body);
    assert!(fresh_code(&mail, &code, now()).is_none());
    mail.subject = "Code".into();
    code.valid_for_seconds = Some(600);
    code.expiry_evidence = Some("valid for 10 minutes".into());
    assert!(fresh_code(&mail, &code, now()).is_none());
    mail = message("验证码：482916。有效期至 2026-10-16T04:00:30Z。");
    code = candidate("482916", &mail.body);
    code.expires_at = Some("2026-10-16T04:00:30Z".into());
    assert!(fresh_code(&mail, &code, now()).is_none());
    mail = message("验证码：482916。");
    mail.date = "2026-10-16T04:05:00Z".into();
    code = candidate("482916", &mail.body);
    assert!(fresh_code(&mail, &code, now()).is_none());
}

#[test]
fn duration_parsing_and_null_flags_handle_cjk_hours_and_mixed_units() {
    assert_eq!(duration_seconds("五分钟内有效"), Some(300));
    assert_eq!(duration_seconds("半小时内有效"), Some(1_800));
    assert_eq!(duration_seconds("2个小时内有效"), Some(7_200));
    assert_eq!(duration_seconds("valid for 10 min"), Some(600));
    let mixed = message("一天内最多发送3次，验证码：482916，5分钟内有效。");
    let mut c = candidate("482916", "验证码：482916");
    c.valid_for_seconds = Some(300);
    c.expiry_evidence = Some("一天内最多发送3次，验证码：482916，5分钟内有效。".into());
    assert!(fresh_code(&mixed, &c, now()).is_some());
    let parsed_purpose: Purpose = serde_json::from_str(
        r#"{"kind":"verification_code","evidence":"验证码","substantive_notice":null}"#,
    )
    .unwrap();
    assert!(!parsed_purpose.substantive_notice);
    let parsed_code: CodeCandidate =
        serde_json::from_str(r#"{"code":"482916","evidence":"验证码 482916","expired":null}"#)
            .unwrap();
    assert!(!parsed_code.expired);
}
