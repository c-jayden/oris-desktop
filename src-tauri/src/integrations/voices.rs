// Read-only system voice discovery. Never synthesize audio to activate a voice.
use super::{endpoint, request_json};
use crate::{domain::model::SpeechSettings, storage::secrets::get_secret};
use reqwest::Url;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Voice {
    pub id: String,
    pub name: String,
    pub description: Vec<String>,
    pub kind: String,
    pub language: String,
}

#[path = "voice_language.rs"]
mod language_policy;
use language_policy::supported_language;

fn voice_endpoint(base: &str) -> Result<Url, String> {
    // Keep the configured region, proxy prefix and query; replace only the synthesis operation.
    let mut url = endpoint(base, "t2a_v2")?;
    let prefix = url
        .path()
        .strip_suffix("t2a_v2")
        .ok_or("音色服务地址无效")?;
    let path = format!("{prefix}get_voice");
    url.set_path(&path);
    Ok(url)
}

pub async fn available_voices(
    config: &SpeechSettings,
    refresh: bool,
) -> Result<Vec<Voice>, String> {
    let url = voice_endpoint(&config.base_url)?;
    let secret = get_secret(config.credential())?.ok_or("请先保存 MiniMax API Key")?;
    cached_voices(url, &secret, refresh, |url, secret| async move {
        query_voices(url, &secret).await
    })
    .await
}

// Keep only the latest successful provider/account list. The fingerprint never
// exposes credentials, and a failed refresh invalidates the prior entry.
async fn cached_voices<F, Fut>(
    url: Url,
    secret: &str,
    refresh: bool,
    query: F,
) -> Result<Vec<Voice>, String>
where
    F: FnOnce(Url, String) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<Voice>, String>>,
{
    type VoiceCache = tokio::sync::Mutex<Option<(String, Vec<Voice>)>>;
    static CACHE: std::sync::OnceLock<VoiceCache> = std::sync::OnceLock::new();
    let key = crate::storage::db::token_hash(&format!("{}\n{}", url, secret));
    let mut cache = CACHE.get_or_init(Default::default).lock().await;
    if !refresh {
        if let Some((_, voices)) = cache.as_ref().filter(|(saved, _)| saved == &key) {
            return Ok(voices.clone());
        }
    }
    *cache = None;
    let voices = query(url, secret.to_owned()).await?;
    *cache = Some((key, voices.clone()));
    Ok(voices)
}

async fn query_voices(url: Url, secret: &str) -> Result<Vec<Voice>, String> {
    let response =
        request_json(url, secret, json!({"voice_type":"system"}), 2 * 1024 * 1024).await?;
    parse_voices(&response)
}

fn parse_voices(response: &Value) -> Result<Vec<Voice>, String> {
    match response
        .pointer("/base_resp/status_code")
        .and_then(Value::as_i64)
    {
        Some(0) => {}
        Some(code) => {
            return Err(format!(
                "音色列表查询失败（服务状态 {code}），请检查已保存的密钥和服务地址"
            ))
        }
        None => return Err("音色服务未返回有效状态".into()),
    }
    let mut seen = HashSet::new();
    let mut voices = Vec::new();
    let mut present = false;
    for (field, kind) in [("system_voice", "system")] {
        let Some(value) = response.get(field) else {
            continue;
        };
        present = true;
        if value.is_null() {
            continue;
        }
        let rows = value.as_array().ok_or("音色列表格式无效")?;
        for row in rows {
            let id = row["voice_id"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or("音色缺少有效标识")?;
            let name = row["voice_name"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("");
            let description = match &row["description"] {
                Value::Array(parts) => parts
                    .iter()
                    .filter_map(Value::as_str)
                    .filter(|text| !text.trim().is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
                Value::String(text) if !text.trim().is_empty() => vec![text.clone()],
                _ => Vec::new(),
            };
            if description.is_empty() {
                continue;
            }
            let Some(language) = supported_language(id, &description) else {
                continue;
            };
            if !seen.insert(id.to_owned()) {
                continue;
            }
            voices.push(Voice {
                id: id.into(),
                name: name.chars().take(120).collect(),
                description,
                kind: kind.into(),
                language: language.into(),
            });
        }
    }
    if !present {
        return Err("音色服务未返回列表".into());
    }
    Ok(voices)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn discovery_posts_only_the_list_request_with_backend_authorization() {
        use axum::{http::HeaderMap, routing::post, Json, Router};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = Router::new().route(
            "/v1/get_voice",
            post(|headers: HeaderMap, Json(body): Json<Value>| async move {
                assert_eq!(
                    headers.get("authorization").unwrap(),
                    "Bearer fixture-not-a-real-key"
                );
                assert_eq!(body, json!({"voice_type":"system"}));
                Json(json!({"base_resp":{"status_code":0},"system_voice":[]}))
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let result = query_voices(
            voice_endpoint(&format!("http://{address}/v1/t2a_v2")).unwrap(),
            "fixture-not-a-real-key",
        )
        .await;
        server.abort();
        assert!(result.unwrap().is_empty());
    }
    #[test]
    fn discovery_keeps_region_proxy_and_query_without_changing_configuration() {
        for (base, expected) in [
            (
                "https://api.minimax.cn/v1/t2a_v2",
                "https://api.minimax.cn/v1/get_voice",
            ),
            (
                "https://api.minimaxi.com/v1/t2a_v2",
                "https://api.minimaxi.com/v1/get_voice",
            ),
            (
                "https://api.minimax.io/v1",
                "https://api.minimax.io/v1/get_voice",
            ),
            (
                "https://proxy.example.test/provider/v1/t2a_v2?GroupId=fixture",
                "https://proxy.example.test/provider/v1/get_voice?GroupId=fixture",
            ),
            (
                "https://api.minimax.cn",
                "https://api.minimax.cn/v1/get_voice",
            ),
        ] {
            assert_eq!(voice_endpoint(base).unwrap().as_str(), expected);
        }
        assert!(voice_endpoint("http://remote.example.test/v1").is_err());
        assert!(voice_endpoint("https://user:secret@example.test/v1").is_err());
    }
    #[test]
    fn system_voices_preserve_exact_ids_and_ignore_other_categories() {
        let data = json!({"base_resp":{"status_code":0},"system_voice":[{"voice_id":"Chinese (Mandarin)_Gentleman","voice_name":"测试音色","description":["清晰","自然"]}],"voice_cloning":[{"voice_id":"clone-fixture","description":[]}],"voice_generation":[{"voice_id":"generated-fixture","voice_name":"生成测试"},{"voice_id":"clone-fixture"}]});
        let voices = parse_voices(&data).unwrap();
        assert_eq!(voices.len(), 1);
        assert_eq!(voices[0].id, "Chinese (Mandarin)_Gentleman");
        assert_eq!(voices[0].name, "测试音色");
        assert_eq!(voices[0].description, vec!["清晰", "自然"]);
        assert_eq!(voices[0].kind, "system");
    }
    #[test]
    fn language_and_description_filters_keep_chinese_dialects_and_every_english_accent() {
        let ids = [
            ("Chinese (Mandarin)_Gentleman", "标准普通话", true),
            (
                "Chinese (Mandarin)_HK_Flight_Attendant",
                "港式普通话口音",
                true,
            ),
            ("Chinese (Mandarin)_Humorous_Elder", "北方口音的中文", true),
            ("Chinese (Mandarin)_Soft_Girl", "南方口音的中文", true),
            ("Cantonese_GentleLady", "粤语声音", true),
            ("English_Diligent_Man", "印度口音", true),
            ("English_Aussie_Bloke", "澳大利亚口音", true),
            ("English_Graceful_Lady", "英式口音", true),
            ("English_Trustworthy_Man", "美式口音", true),
            ("Hindi_Trustworthy_Man", "印地语", false),
            ("Indonesian_ReservedYoungMan", "印尼语", false),
            ("French_Fixture", "法国人物，用英语介绍的法语音色", false),
            ("Chinese (Sichuan)_NewVoice", "四川话声音", true),
            ("English_NewVoice", "新口音", true),
        ];
        let rows=ids.iter().map(|(id,description,_)|json!({"voice_id":id,"voice_name":"测试音色","description":[description]})).collect::<Vec<_>>();
        let result =
            parse_voices(&json!({"base_resp":{"status_code":0},"system_voice":rows})).unwrap();
        for (id, _, allowed) in ids {
            assert_eq!(result.iter().any(|v| v.id == id), allowed, "{id}");
        }
        for id in [
            "male-qn-qingse",
            "Chinese (Mandarin)_Gentleman",
            "English_NewVoice",
        ] {
            for description in [json!([]), json!(["", "  ", "\n"]), Value::Null] {
                assert!(parse_voices(&json!({"base_resp":{"status_code":0},"system_voice":[{"voice_id":id,"description":description}]})).unwrap().is_empty());
            }
        }
        let described=parse_voices(&json!({"base_resp":{"status_code":0},"system_voice":[{"voice_id":"male-qn-qingse","description":[" ","明确中文音色"]}]})).unwrap();
        assert_eq!(described[0].language, "zh");
        assert_eq!(described[0].description, vec!["明确中文音色"]);
        assert!(
            supported_language("arbitrary-old-number-123", &["一位中国人物的声音".into()])
                .is_none()
        );
        assert!(supported_language(
            "Unknown_English_Teacher",
            &["以英语教师为角色的法语音色".into()]
        )
        .is_none());
        assert_eq!(
            supported_language("Robot_Armor", &["标准普通话".into()]),
            Some("zh")
        );
        assert!(supported_language("ChineseFoodSpeaker", &["声音介绍".into()]).is_none());
        assert_eq!(
            supported_language(
                "New_Unlabelled_ID",
                &["A natural English voice with an Indian accent.".into()]
            ),
            Some("en")
        );
        assert_eq!(
            supported_language("New_Dialect_ID", &["一位自然的四川话声音".into()]),
            Some("zh")
        );
        assert!(supported_language("New_Unknown_ID", &["A non-English voice".into()]).is_none());
        let duplicate=parse_voices(&json!({"base_resp":{"status_code":0},"system_voice":[{"voice_id":"English_NewVoice","description":[]},{"voice_id":"English_NewVoice","description":["English voice"]}]})).unwrap();
        assert_eq!(duplicate.len(), 1);
    }
    #[test]
    fn empty_lists_differ_from_failed_or_malformed_responses() {
        assert!(parse_voices(
            &json!({"base_resp":{"status_code":0},"system_voice":[],"voice_cloning":null})
        )
        .unwrap()
        .is_empty());
        for data in [
            json!({}),
            json!({"base_resp":{"status_code":0}}),
            json!({"base_resp":{"status_code":0},"system_voice":{}}),
            json!({"base_resp":{"status_code":0},"system_voice":[{}]}),
        ] {
            assert!(parse_voices(&data).is_err());
        }
        let err = parse_voices(
            &json!({"base_resp":{"status_code":1004,"status_msg":"sensitive-provider-body"}}),
        )
        .unwrap_err();
        assert!(!err.contains("sensitive-provider-body"));
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;
    #[tokio::test]
    async fn successful_lists_are_reused_and_refresh_credentials_and_failures_invalidate() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        let calls = Arc::new(AtomicUsize::new(0));
        let query = |_: Url, _: String| {
            calls.fetch_add(1, Ordering::SeqCst);
            std::future::ready(Ok(Vec::new()))
        };
        let url = Url::parse("https://cache-fixture.invalid/get_voice").unwrap();
        cached_voices(url.clone(), "first", false, query)
            .await
            .unwrap();
        cached_voices(url.clone(), "first", false, query)
            .await
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        cached_voices(url.clone(), "first", true, query)
            .await
            .unwrap();
        cached_voices(url.clone(), "second", false, query)
            .await
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        let failed = cached_voices(url.clone(), "second", true, |_, _| {
            std::future::ready(Err("Fixture failure".into()))
        })
        .await;
        assert!(failed.is_err());
        cached_voices(url.clone(), "second", false, query)
            .await
            .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        cached_voices(
            Url::parse("https://other-fixture.invalid/get_voice").unwrap(),
            "second",
            false,
            query,
        )
        .await
        .unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 5);
    }
}
