// Shared application copy. Protocol values and user content never pass through this module.
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
};
static ENGLISH: AtomicBool = AtomicBool::new(false);
pub fn set(language: &str) {
    ENGLISH.store(language == "en", Ordering::SeqCst);
}
#[cfg(target_os = "windows")]
pub fn current() -> &'static str {
    if ENGLISH.load(Ordering::SeqCst) {
        "en"
    } else {
        "zh"
    }
}
fn english() -> &'static HashMap<String, String> {
    static CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../../src/locales/en.json"))
            .expect("validated application language catalog")
    })
}
pub fn text(language: &str, key: &str, args: &[&str]) -> String {
    let template = if language == "en" {
        english().get(key).map(String::as_str).unwrap_or(key)
    } else {
        key
    };
    // Scan the template once: user arguments containing {0} must remain literal.
    let mut output = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        output.push_str(&rest[..start]);
        if let Some(end) = rest[start..].find('}') {
            if let Ok(index) = rest[start + 1..start + end].parse::<usize>() {
                if let Some(value) = args.get(index) {
                    output.push_str(value);
                    rest = &rest[start + end + 1..];
                    continue;
                }
            }
        }
        output.push('{');
        rest = &rest[start + 1..];
    }
    output.push_str(rest);
    output
}
#[cfg(any(target_os = "macos", test))]
pub fn native_catalog(language: &str) -> serde_json::Value {
    let keys = [
        "跳过",
        "已处理",
        "延后 10 分钟",
        "稍后提醒我",
        "5 分钟后",
        "10 分钟后",
        "30 分钟后",
        "自定义",
        "确定",
        "取消",
        "复制",
        "重试复制",
        "关闭",
        "关闭验证码提醒",
        "验证码",
        "复制验证码",
        "已复制到剪贴板",
        "复制失败，请重试",
        "来自 {0} · 验证码",
        "邮件",
        "身份验证",
        "登录或身份验证",
        "还有 {0} 条新提醒",
        "选择要运行的脚本或程序",
        "选择",
    ];
    let strings: HashMap<_, _> = keys
        .iter()
        .map(|key| (*key, text(language, key, &[])))
        .collect();
    serde_json::json!({"language":language,"strings":strings})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arguments_and_identifiers_stay_literal() {
        assert_eq!(
            text("en", "来自 {0} · 验证码", &["设置 {0}"]),
            "From 设置 {0} · Verification code"
        );
        assert_eq!(text("zh", "复制", &[]), "复制");
        assert_eq!(text("en", "打开 ORIS", &[]), "Open ORIS");
        assert_eq!(native_catalog("en")["strings"]["复制"], "Copy");
    }
}
