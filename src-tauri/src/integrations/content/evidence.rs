// Match formatting-only whitespace changes while preserving exact source bytes.
pub(super) fn original_quote<'a>(body: &'a str, quote: &str) -> Option<&'a str> {
    crate::domain::content::match_source_quote(body, quote)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_only_whitespace_and_keeps_exact_utf8_source() {
        let body = "前言。Dot 会主动\n\t跟进各项细节。金额 500 元。";
        assert_eq!(
            original_quote(body, "Dot 会主动 跟进各项细节"),
            Some("Dot 会主动\n\t跟进各项细节")
        );
        assert_eq!(original_quote(body, "金额 500 元。"), Some("金额 500 元。"));
        for quote in [
            "",
            " \n",
            "金额 50 元。",
            "金额500元。",
            "Dot 会主动…金额 500 元。",
            "邮件说金额 500 元。",
        ] {
            assert!(original_quote(body, quote).is_none(), "{quote}");
        }
    }
}
