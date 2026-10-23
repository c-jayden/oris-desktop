use super::*;
#[test]
fn translated_fields_preserve_original_destinations_and_match_every_mail() {
    let original = json!({"id":"mail-1","subject":"Identity Verification Request Update","sender":"Amazon Solution Provider Services Team <donotreply@amazon.com>","body":"Sign in to [Solution Provider Portal](<https://example.test/Portal?a=1&b=2>)."});
    let translated = json!({"event_id":"mail-1","title":"身份验证申请进展","sender":"亚马逊解决方案提供商服务团队 <donotreply@amazon.com>","body":"登录[解决方案提供商平台](<https://example.test/Portal?a=1&b=2>)。"});
    let mut value: crate::domain::model::MailPresentation =
        serde_json::from_value(translated).unwrap();
    validate_presentations(
        std::slice::from_ref(&value),
        std::slice::from_ref(&original),
    )
    .unwrap();
    assert!(validate_presentations(&[], std::slice::from_ref(&original)).is_err());
    value.body = "登录 https://attacker.invalid".into();
    assert!(validate_presentations(
        std::slice::from_ref(&value),
        std::slice::from_ref(&original)
    )
    .is_err());
    value.event_id = "unknown".into();
    assert!(validate_presentations(&[value], &[original]).is_err());
    for language in ["zh", "en"] {
        assert!(crate::domain::spoken::language_policy(language).contains("translate organization"));
    }
}
