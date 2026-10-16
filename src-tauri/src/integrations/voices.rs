// Read-only voice discovery. Never synthesize audio to activate a voice.
use super::{endpoint, request_json};
use crate::{domain::model::SpeechSettings, storage::secrets::get_secret};
use reqwest::Url;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;

#[derive(Debug, Serialize, PartialEq)]
pub struct Voice {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: String,
}

fn voice_endpoint(base: &str) -> Result<Url, String> {
    // Keep the configured region, proxy prefix and query; replace only the synthesis operation.
    let mut url = endpoint(base, "t2a_v2")?;
    let prefix = url.path().strip_suffix("t2a_v2").ok_or("音色服务地址无效")?;
    let path = format!("{prefix}get_voice");
    url.set_path(&path);
    Ok(url)
}

pub async fn available_voices(config: &SpeechSettings) -> Result<Vec<Voice>, String> {
    let url = voice_endpoint(&config.base_url)?;
    let secret = get_secret("minimax")?.ok_or("请先保存 MiniMax API Key")?;
    query_voices(url, &secret).await
}

async fn query_voices(url: Url, secret: &str) -> Result<Vec<Voice>, String> {
    let response = request_json(url, secret, json!({"voice_type":"all"}), 2 * 1024 * 1024).await?;
    parse_voices(&response)
}

fn parse_voices(response: &Value) -> Result<Vec<Voice>, String> {
    match response.pointer("/base_resp/status_code").and_then(Value::as_i64) {
        Some(0) => {},
        Some(code) => return Err(format!("音色列表查询失败（服务状态 {code}），请检查已保存的密钥和服务地址")),
        None => return Err("音色服务未返回有效状态".into()),
    }
    let mut seen = HashSet::new();
    let mut voices = Vec::new();
    let mut present = false;
    for (field, kind) in [("system_voice", "system"), ("voice_cloning", "cloning"), ("voice_generation", "generation")] {
        let Some(value) = response.get(field) else { continue };
        present = true;
        if value.is_null() { continue; }
        let rows = value.as_array().ok_or("音色列表格式无效")?;
        for row in rows {
            let id = row["voice_id"].as_str().filter(|s| !s.trim().is_empty()).ok_or("音色缺少有效标识")?;
            if !seen.insert(id.to_owned()) { continue; }
            let name = row["voice_name"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or(id);
            let description = match &row["description"] {
                Value::Array(parts) => parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("；"),
                Value::String(text) => text.clone(),
                _ => String::new(),
            };
            voices.push(Voice { id:id.into(), name:name.chars().take(120).collect(), description:description.chars().take(300).collect(), kind:kind.into() });
        }
    }
    if !present { return Err("音色服务未返回列表".into()); }
    Ok(voices)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn discovery_posts_only_the_list_request_with_backend_authorization() {
        use axum::{routing::post, Json, Router, http::HeaderMap};
        let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address=listener.local_addr().unwrap();
        let app=Router::new().route("/v1/get_voice",post(|headers:HeaderMap,Json(body):Json<Value>|async move {
            assert_eq!(headers.get("authorization").unwrap(),"Bearer fixture-not-a-real-key");assert_eq!(body,json!({"voice_type":"all"}));
            Json(json!({"base_resp":{"status_code":0},"system_voice":[]}))
        }));
        let server=tokio::spawn(async move{axum::serve(listener,app).await.unwrap()});
        let result=query_voices(voice_endpoint(&format!("http://{address}/v1/t2a_v2")).unwrap(),"fixture-not-a-real-key").await;
        server.abort();assert!(result.unwrap().is_empty());
    }
    #[test]
    fn discovery_keeps_region_proxy_and_query_without_changing_configuration() {
        for (base, expected) in [
            ("https://api.minimax.cn/v1/t2a_v2", "https://api.minimax.cn/v1/get_voice"),
            ("https://api.minimaxi.com/v1/t2a_v2", "https://api.minimaxi.com/v1/get_voice"),
            ("https://api.minimax.io/v1", "https://api.minimax.io/v1/get_voice"),
            ("https://proxy.example.test/provider/v1/t2a_v2?GroupId=fixture", "https://proxy.example.test/provider/v1/get_voice?GroupId=fixture"),
            ("https://api.minimax.cn", "https://api.minimax.cn/v1/get_voice"),
        ] { assert_eq!(voice_endpoint(base).unwrap().as_str(), expected); }
        assert!(voice_endpoint("http://remote.example.test/v1").is_err());
        assert!(voice_endpoint("https://user:secret@example.test/v1").is_err());
    }
    #[test]
    fn all_account_voice_categories_preserve_exact_ids_and_names() {
        let data=json!({"base_resp":{"status_code":0},"system_voice":[{"voice_id":"Chinese (Mandarin)_Fixture","voice_name":"测试音色","description":["清晰","自然"]}],"voice_cloning":[{"voice_id":"clone-fixture","description":[]}],"voice_generation":[{"voice_id":"generated-fixture","voice_name":"生成测试"},{"voice_id":"clone-fixture"}]});
        let voices=parse_voices(&data).unwrap();assert_eq!(voices.len(),3);
        assert_eq!(voices[0].id,"Chinese (Mandarin)_Fixture");assert_eq!(voices[0].name,"测试音色");assert_eq!(voices[0].description,"清晰；自然");
        assert_eq!(voices[1].kind,"cloning");assert_eq!(voices[1].name,"clone-fixture");assert_eq!(voices[2].kind,"generation");
    }
    #[test]
    fn empty_lists_differ_from_failed_or_malformed_responses() {
        assert!(parse_voices(&json!({"base_resp":{"status_code":0},"system_voice":[],"voice_cloning":null})).unwrap().is_empty());
        for data in [json!({}),json!({"base_resp":{"status_code":0}}),json!({"base_resp":{"status_code":0},"system_voice":{}}),json!({"base_resp":{"status_code":0},"system_voice":[{}]})] {assert!(parse_voices(&data).is_err());}
        let err=parse_voices(&json!({"base_resp":{"status_code":1004,"status_msg":"sensitive-provider-body"}})).unwrap_err();assert!(!err.contains("sensitive-provider-body"));
    }
}
