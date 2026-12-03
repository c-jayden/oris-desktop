// Deterministic metadata rules, checked against MiniMax's full system catalog on 2026-10-16.
// https://platform.minimax.cn/docs/faq/system-voice-id
// Language namespaces classify new voices automatically. Countries/person names do not.
pub fn supported_language(id: &str, descriptions: &[String]) -> Option<&'static str> {
    if id.starts_with("English_") {
        return Some("en");
    }
    if descriptions.iter().all(|text| text.trim().is_empty()) {
        return None;
    }
    let foreign_namespaces = [
        "Japanese_",
        "Korean_",
        "Spanish_",
        "Portuguese_",
        "French_",
        "German_",
        "Russian_",
        "Italian_",
        "Indonesian_",
        "Hindi_",
        "Arabic_",
        "Turkish_",
        "Ukrainian_",
        "Dutch_",
        "Vietnamese_",
        "Thai_",
        "Polish_",
        "Romanian_",
        "Greek_",
        "Czech_",
        "Finnish_",
    ];
    if foreign_namespaces
        .iter()
        .any(|prefix| id.starts_with(prefix))
    {
        return None;
    }

    if id.starts_with("Cantonese_")
        || id.starts_with("Chinese_")
        || id.strip_prefix("Chinese (").is_some_and(|rest| {
            rest.split_once(")_")
                .is_some_and(|(language, name)| !language.is_empty() && !name.is_empty())
        })
    {
        return Some("zh");
    }

    // Some official legacy IDs (e.g. Arrogant_Miss and Robot_Armor) have no language namespace.
    // Require an explicit language statement, never merely Chinese-written prose or "English" in a name.
    let text = descriptions.join(" ").to_lowercase();
    let foreign_labels = [
        "日语",
        "日文",
        "韩语",
        "韩文",
        "法语",
        "法文",
        "德语",
        "德文",
        "西班牙语",
        "葡萄牙语",
        "俄语",
        "印地语",
        "印尼语",
        "印度尼西亚语",
        "意大利语",
        "阿拉伯语",
        "泰语",
        "越南语",
        "japanese",
        "korean",
        "french",
        "german",
        "spanish",
        "portuguese",
        "russian",
        "hindi",
        "indonesian",
        "italian",
        "arabic",
        "thai",
        "vietnamese",
    ];
    if foreign_labels.iter().any(|label| text.contains(label)) {
        return None;
    }
    let chinese = [
        "标准普通话",
        "中文音色",
        "中文声音",
        "汉语音色",
        "普通话音色",
        "普通话声音",
        "粤语音色",
        "粤语声音",
        "语言：中文",
        "语言:中文",
        "语言：粤语",
        "语言:粤语",
        "language: chinese",
        "language: mandarin",
        "language: cantonese",
        "chinese voice",
        "mandarin voice",
        "cantonese voice",
        "四川话声音",
        "四川话音色",
        "东北话声音",
        "东北话音色",
        "上海话声音",
        "上海话音色",
        "闽南语声音",
        "闽南语音色",
        "客家话声音",
        "客家话音色",
    ];
    let english = [
        "英语音色",
        "英语声音",
        "英文音色",
        "英文声音",
        "语言：英语",
        "语言:英语",
        "语言：英文",
        "语言:英文",
        "language: english",
        "english voice",
        "english-language voice",
    ];
    if [
        "non-english",
        "not english",
        "非英语",
        "不是英语",
        "不是中文",
        "非中文",
    ]
    .iter()
    .any(|label| text.contains(label))
    {
        return None;
    }
    let zh = chinese.iter().any(|label| text.contains(label));
    let en = english.iter().any(|label| text.contains(label));
    match (zh, en) {
        (true, false) => Some("zh"),
        (false, true) => Some("en"),
        _ => None,
    }
}
