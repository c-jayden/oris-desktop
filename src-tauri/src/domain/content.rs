// Content-processing models and pure rules for chunking, evidence coverage and speech segments.
use serde::{Deserialize, Serialize};

pub(crate) fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

// Match formatting-only whitespace changes (including around CJK punctuation)
// while resolving back to exact original UTF-8 bytes in `source`.
pub(crate) fn match_source_quote<'a>(source: &'a str, quote: &str) -> Option<&'a str> {
    let trimmed = quote.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(start) = source.find(quote) {
        return source.get(start..start + quote.len());
    }
    if let Some(start) = source.find(trimmed) {
        return source.get(start..start + trimmed.len());
    }
    fn cjk_punct(ch: char) -> bool {
        matches!(
            ch,
            '：' | '，' | '。' | '；' | '！' | '？' | '（' | '）' | '【' | '】' | '、'
        )
    }
    fn normalized(text: &str) -> (String, Vec<usize>) {
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let mut output = String::new();
        let mut offsets = Vec::new();
        let mut index = 0;
        while index < chars.len() {
            let (start, ch) = chars[index];
            if ch.is_whitespace() {
                let prev_cjk = output.chars().last().is_some_and(cjk_punct);
                let mut next = index + 1;
                while next < chars.len() && chars[next].1.is_whitespace() {
                    next += 1;
                }
                let next_cjk = chars.get(next).is_some_and(|(_, c)| cjk_punct(*c));
                if !output.is_empty() && next < chars.len() && !prev_cjk && !next_cjk {
                    output.push(' ');
                    offsets.push(start);
                }
                index = next;
            } else {
                output.push(ch);
                offsets.extend((0..ch.len_utf8()).map(|i| start + i));
                index += 1;
            }
        }
        offsets.push(text.len());
        (output, offsets)
    }
    let (haystack, offsets) = normalized(source);
    let (needle, _) = normalized(trimmed);
    if needle.is_empty() {
        return None;
    }
    let start = haystack.find(&needle)?;
    source.get(offsets[start]..offsets[start + needle.len()])
}

pub const POLICY_VERSION: &str = "content-v2-fast";
pub const CHUNK_BYTES: usize = 4000;
pub const MAX_CHUNKS: usize = 64;
pub const MAX_CALLS: usize = 96;
pub const MAX_FACTS: usize = 512;
pub const MAX_BRIEF_CHARS: usize = 12000;
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ContentState {
    pub reading: super::reading::Reading,
    pub input_key: String,
    pub chunk_bytes: usize,
    pub stage: String,
    pub completed_steps: usize,
    pub stage_started_at: Option<i64>,
    pub stage_attempt_id: String,
    pub translation_key: String,
    pub coverage: Vec<Coverage>,
    pub facts: Vec<Fact>,
    pub extended: bool,
    pub translation_state: String,
    pub translation_scope_complete: bool,
    pub translation_done: usize,
    pub translation_total: usize,
    pub translation_attempts: u32,
    pub translation_ready_at: i64,
    pub translation_error: Option<String>,
    pub translation_claim: Option<String>,
    pub translation_started_at: Option<i64>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Coverage {
    pub event_id: String,
    pub total_bytes: usize,
    pub ranges: Vec<(usize, usize)>,
    pub complete: bool,
    pub notes: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fact {
    pub event_id: String,
    pub start: usize,
    pub end: usize,
    pub quote: String,
    pub text: String,
    pub kind: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextChunk {
    pub start: usize,
    pub end: usize,
    pub context_start: usize,
    pub context_end: usize,
    pub text: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeechProgress {
    pub key: String,
    pub text_key: String,
    pub parts: Vec<SpeechPart>,
    pub next: usize,
    pub welcome_token: Option<i64>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeechPart {
    pub text: String,
    pub key: String,
    pub welcome: bool,
}

pub fn chunks(text: &str, max_bytes: usize) -> Vec<TextChunk> {
    assert!(max_bytes >= 256);
    let mut result = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let mut end = (start + max_bytes).min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        if end < text.len() {
            let lower = start + (end - start) * 2 / 3;
            if let Some((at, ch)) = text[start..end].char_indices().rfind(|(at, ch)| {
                start + *at >= lower && matches!(ch, '\n' | '。' | '！' | '？' | ';' | '；')
            }) {
                end = start + at + ch.len_utf8();
            }
        }
        if end < text.len() {
            let token_start = text[..end]
                .rfind(|c: char| c.is_whitespace() || matches!(c, '<' | '>'))
                .map(|n| n + 1)
                .unwrap_or(0);
            let token_start = token_start.max(start);
            let folded = text[token_start..end].to_ascii_lowercase();
            if folded.starts_with("http://")
                || folded.starts_with("https://")
                || folded.starts_with("mailto:")
            {
                let anchor = text[start..token_start]
                    .rfind('[')
                    .map(|n| start + n)
                    .filter(|at| text[*at..token_start].contains("](<"));
                let begin = anchor.unwrap_or(token_start);
                if begin > start {
                    end = begin;
                } else {
                    end = text[end..]
                        .find(|c: char| c.is_whitespace() || c == '>')
                        .map(|n| end + n)
                        .unwrap_or(text.len());
                    if text[end..].starts_with(">)") {
                        end += 2;
                    }
                }
            }
        }
        let mut context_start = start.saturating_sub(180);
        while !text.is_char_boundary(context_start) {
            context_start += 1;
        }
        let mut context_end = (end + 180).min(text.len());
        while !text.is_char_boundary(context_end) {
            context_end -= 1;
        }
        result.push(TextChunk {
            start,
            end,
            context_start,
            context_end,
            text: text[context_start..context_end].into(),
        });
        start = end;
    }
    result
}
pub fn selected_chunks(all: &[TextChunk], budget: usize) -> Vec<TextChunk> {
    if all.len() <= budget {
        return all.to_vec();
    }
    let head = budget / 2;
    let tail = budget - head;
    all[..head]
        .iter()
        .chain(&all[all.len() - tail..])
        .cloned()
        .collect()
}
pub fn target_chars(language: &str) -> usize {
    if language == "en" {
        500
    } else {
        180
    }
}
pub fn sentences(text: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut start = 0;
    let mut links = Vec::new();
    let mut cursor = 0;
    while cursor < text.len() {
        let tail = &text[cursor..];
        let found = [
            tail.find("https://"),
            tail.find("http://"),
            tail.find("mailto:"),
        ]
        .into_iter()
        .flatten()
        .min();
        let Some(at) = found else { break };
        let from = cursor + at;
        let end = text[from..]
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"'))
            .map(|n| from + n)
            .unwrap_or(text.len());
        links.push((from, end));
        cursor = end.max(from + 1);
    }
    let chars: Vec<_> = text.char_indices().collect();
    for (n, (at, ch)) in chars.iter().enumerate() {
        let next = chars.get(n + 1).map(|(_, ch)| *ch);
        let boundary = matches!(ch, '。' | '！' | '？' | '!' | '?' | '\n' | '；' | ';')
            || (*ch == '.' && next.is_none_or(char::is_whitespace));
        if boundary && !links.iter().any(|(start, end)| *at >= *start && *at < *end) {
            let end = at + ch.len_utf8();
            if !text[start..end].trim().is_empty() {
                result.push(text[start..end].into());
            }
            start = end;
        }
    }
    if start < text.len() && !text[start..].trim().is_empty() {
        result.push(text[start..].into());
    }
    result
}
pub fn speech_parts(text: &str, max_chars: usize) -> Result<Vec<String>, String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    for sentence in sentences(text) {
        if sentence.chars().count() > 10000 {
            return Err("单句超过语音安全上限，需精简后重试".into());
        }
        if current.chars().count() + sentence.chars().count() > max_chars && !current.is_empty() {
            parts.push(std::mem::take(&mut current));
        }
        current.push_str(&sentence);
    }
    if !current.is_empty() {
        parts.push(current);
    }
    if parts.is_empty() || parts.len() > 32 {
        return Err("语音分段超出资源预算，未截断正文".into());
    }
    Ok(parts)
}
pub fn critical_facts(event_id: &str, body: &str) -> Vec<Fact> {
    let mut result = Vec::new();
    let mut offset = 0;
    for sentence in sentences(body) {
        let start = body[offset..]
            .find(&sentence)
            .map(|n| offset + n)
            .unwrap_or(offset);
        let end = start + sentence.len();
        offset = end;
        let folded = sentence.to_lowercase();
        if sentence.chars().any(|c| c.is_ascii_digit())
            || [
                "not ", "unless", "until", "deadline", "must", "before", " if ", "不得", "不能",
                "不要", "除非", "否则", "截止", "金额", "条件", "需要",
            ]
            .iter()
            .any(|word| folded.contains(word))
        {
            result.push(Fact {
                event_id: event_id.into(),
                start,
                end,
                quote: sentence.clone(),
                text: sentence,
                kind: "critical_source".into(),
            });
        }
    }
    result
}

// Conservative compression guard: a shorter draft may rephrase prose, but it
// cannot silently erase numeric values, negation, or conditional meaning.
pub fn preserves_constraints(original: &str, compressed: &str) -> bool {
    fn numbers(text: &str) -> std::collections::HashSet<String> {
        text.split(|c: char| !c.is_ascii_digit() && c != ',' && c != '.')
            .map(|s| s.trim_matches('.').replace(',', ""))
            .filter(|s| s.chars().any(|c| c.is_ascii_digit()))
            .collect()
    }
    let source = numbers(original);
    let target = numbers(compressed);
    if !source.is_subset(&target) {
        return false;
    }
    let a = original.to_lowercase();
    let b = compressed.to_lowercase();
    for words in [
        &["不", "未", "无", "not ", "no ", "never", "cannot", "don't"][..],
        &[
            "除非", "如果", "仅", "条件", "否则", "前", "unless", "until", "if ", "only",
            "without", "before",
        ][..],
    ] {
        if words.iter().any(|w| a.contains(w)) && !words.iter().any(|w| b.contains(w)) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn semantic_chunks_cover_the_tail_without_gaps_and_expose_budget_omissions() {
        let text = format!(
            "{}\n\n截止2026-10-31；金额500元。不得付款，除非确认条件。",
            "普通说明。\n".repeat(5000)
        );
        let all = chunks(&text, CHUNK_BYTES);
        assert_eq!(all.first().unwrap().start, 0);
        assert_eq!(all.last().unwrap().end, text.len());
        for pair in all.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
        }
        assert_eq!(
            all.iter()
                .map(|c| &text[c.start..c.end])
                .collect::<String>(),
            text
        );
        let selected = selected_chunks(&all, 4);
        assert_eq!(selected.len(), 4);
        assert!(selected.last().unwrap().text.contains("不得付款"));
        assert!(all.len() > selected.len());
        let facts = critical_facts("mail", &text);
        assert!(facts.iter().any(|f| f.quote.contains("500")));
        assert!(facts.iter().any(|f| f.quote.contains("除非")));
    }
    #[test]
    fn speech_segmentation_never_cuts_conditions_and_compression_cannot_erase_them() {
        let text = "金额为500元。不得付款，除非确认截止日期。".repeat(100);
        let parts = speech_parts(&text, 400).unwrap();
        assert!(parts.len() > 1);
        assert_eq!(parts.concat(), text);
        assert!(!preserves_constraints(
            "不得付款500元，除非确认。",
            "支付500元。"
        ));
        assert!(!preserves_constraints(
            "截止2026-10-31，金额500元。",
            "金额50元。"
        ));
        assert!(preserves_constraints(
            "不得付款500元，除非确认。",
            "除非确认，否则不付款500元。"
        ));
        assert!(speech_parts(&"字".repeat(10001), 400).is_err());
    }
}

pub fn model_chunk_bytes(context_tokens: u32) -> usize {
    (context_tokens.saturating_sub(3072) as usize).clamp(512, CHUNK_BYTES)
}

pub fn prose_language(text: &str, language: &str) -> bool {
    if language == "zh" {
        text.chars()
            .any(|c| (c as u32) >= 0x4e00 && (c as u32) <= 0x9fff)
    } else {
        text.chars().any(|c| c.is_ascii_alphabetic())
    }
}

// Preserve footer evidence internally; only suppress clearly generic footer
// lines when selecting foreground briefing topics. Ambiguous/action text wins.
pub fn generic_footer_lines(body: &str) -> std::collections::HashSet<String> {
    let protected = |line: &str| {
        let text = line.to_lowercase();
        text.split(|c: char| !c.is_alphanumeric()).any(|w| {
            [
                "pay",
                "payment",
                "invoice",
                "refund",
                "credit",
                "deadline",
                "due",
                "expires",
                "unless",
                "must",
                "not",
                "never",
                "approved",
                "confirm",
                "effective",
                "changed",
            ]
            .contains(&w)
        }) || [
            "付款", "支付", "金额", "退款", "积分", "截止", "期限", "到期", "除非", "不得", "不要",
            "必须", "确认", "生效", "变更",
        ]
        .iter()
        .any(|word| text.contains(word))
    };
    let signals = |line: &str| {
        let text = line.to_lowercase();
        if protected(line) {
            return vec![];
        }
        [
            text.contains('©') || text.contains("copyright") || text.contains("版权所有"),
            text.contains("privacy policy")
                || text.contains("[privacy](")
                || text.contains("隐私政策"),
            text.contains("[terms](")
                || text.contains("terms of service")
                || text.contains("terms of use")
                || text.contains("服务条款"),
            text.contains("unsubscribe") || text.contains("退订"),
            text.contains("app store") || text.contains("google play"),
        ]
        .into_iter()
        .enumerate()
        .filter_map(|(i, yes)| yes.then_some(i))
        .collect::<Vec<_>>()
    };
    let known = |line: &str| {
        let folded = line.to_lowercase();
        line.trim().is_empty()
            || !signals(line).is_empty()
            || (!protected(line)
                && line
                    .split_whitespace()
                    .next()
                    .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
                && folded.split_whitespace().any(|word| {
                    [
                        "st", "st.", "street", "ave", "ave.", "avenue", "rd", "rd.", "road",
                        "suite",
                    ]
                    .contains(&word)
                }))
            || ((line.trim().starts_with("https://") || line.trim().starts_with("http://"))
                && !line.trim().contains(char::is_whitespace))
            || (!protected(line)
                && line.chars().any(|c| c.is_ascii_digit())
                && [
                    " street",
                    " avenue",
                    " road",
                    " suite",
                    "san francisco",
                    "california",
                    "new york",
                ]
                .iter()
                .any(|w| folded.contains(w)))
    };
    let lines: Vec<_> = body.lines().collect();
    let mut start = lines.len();
    let mut kinds = std::collections::HashSet::new();
    for (index, line) in lines.iter().enumerate().rev() {
        if protected(line) && !kinds.is_empty() {
            break;
        }
        if !known(line) && !protected(line) {
            break;
        }
        kinds.extend(signals(line));
        start = index;
    }
    if kinds.len() < 2 {
        return Default::default();
    }
    lines[start..]
        .iter()
        .filter(|line| known(line) && !line.trim().is_empty())
        .map(|line| line.trim().to_owned())
        .collect()
}
#[cfg(test)]
mod footer_tests {
    use super::*;
    #[test]
    fn footer_is_only_background_and_conditions_stay_protected() {
        let body="Please confirm the invoice.\n1455 Market Street\n© 2026 Example\nPrivacy Policy | Terms of Service\nDo not pay 500 USD unless approved by 2026-10-31.";
        let footer = generic_footer_lines(body);
        assert!(footer.contains("1455 Market Street"));
        assert!(footer.contains("© 2026 Example"));
        assert!(!footer.iter().any(|line| line.contains("500")));
        assert!(
            generic_footer_lines("Privacy Policy\nPlease confirm new terms by 2026-10-31.")
                .is_empty()
        );
        assert!(critical_facts("e", body)
            .iter()
            .any(|f| f.quote.contains("© 2026")));
    }
}
#[cfg(test)]
mod url_boundary_tests {
    use super::*;
    #[test]
    fn a_query_string_is_not_a_separate_safety_fact() {
        let body =
            "See https://track.example.test/a?p=abcdef123456&x=2.\nDo not pay 500 unless approved.";
        let facts = critical_facts("e", body);
        assert!(!facts.iter().any(|f| f.quote.trim_start().starts_with("p=")));
        assert!(facts
            .iter()
            .any(|f| f.quote.contains("500") && f.quote.contains("unless")));
    }
}

// Accept a complete Markdown JSON wrapper, never repair or invent JSON fields.
pub fn model_json_text(text: &str) -> &str {
    let text = text.trim();
    let Some((opening, rest)) = text.split_once('\n') else {
        return text;
    };
    if !matches!(opening.trim_end(), "```json" | "```") {
        return text;
    }
    rest.strip_suffix("```").map(str::trim).unwrap_or(text)
}

#[cfg(test)]
mod model_json_tests {
    use super::model_json_text;
    #[test]
    fn only_complete_wrappers_are_removed() {
        let json = r#"{"facts":[],"summary":"完整内容"}"#;
        assert_eq!(model_json_text(&format!("```json\n{json}\n```")), json);
        assert_eq!(model_json_text(&format!("```\r\n{json}\r\n```")), json);
        for text in [
            "```json\n{}",
            "{} trailing prose",
            "```json\n{}\n``` trailing prose",
        ] {
            assert_eq!(model_json_text(text), text);
        }
    }
}
