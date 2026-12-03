// Standalone releases use the explicit dataset store; legacy platform stores are migration-only.
#[cfg(all(target_os = "macos", not(feature = "isolated-release")))]
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};
#[cfg(any(target_os = "macos", target_os = "windows"))]
type SecretResult = Result<Option<String>, String>;
#[cfg(all(target_os = "macos", not(feature = "isolated-release")))]
static CACHE: OnceLock<Mutex<HashMap<String, SecretResult>>> = OnceLock::new();

pub(crate) fn is_minimax_alias(name: &str) -> bool {
    matches!(
        name,
        "minimax" | "minimax_cn" | "minimax_global" | "minimax_custom"
    )
}

pub(crate) fn minimax_origin(url: &str) -> Result<String, String> {
    crate::domain::model::OpenAiSpeechSettings::origin_of_url(url)
        .ok_or_else(|| "无效的 MiniMax 服务地址".into())
}

pub(crate) fn minimax_origin_slot(url: &str) -> Result<String, String> {
    Ok(format!(
        "minimax_origin_{}",
        super::db::token_hash(&minimax_origin(url)?)
    ))
}

pub(crate) fn requested_minimax_origin(
    alias: &str,
    expected_origin: Option<&str>,
) -> Result<String, String> {
    let fixed = match alias {
        "minimax_cn" => Some("https://api.minimaxi.com"),
        "minimax_global" => Some("https://api.minimax.io"),
        _ => None,
    };
    let origin = minimax_origin(
        expected_origin
            .or(fixed)
            .ok_or("保存或删除 MiniMax 密钥需要指定服务地址来源")?,
    )?;
    if fixed.is_some_and(|host| host != origin) {
        return Err("CONFIGURATION_CONFLICT: MiniMax 站点与服务地址来源不符".into());
    }
    Ok(origin)
}

pub(crate) fn is_minimax_origin_slot(name: &str) -> bool {
    name.strip_prefix("minimax_origin_").is_some_and(|hash| {
        hash.len() == 64
            && hash
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

pub(crate) fn voice_test_signature_with_secret(
    speech: &crate::domain::model::SpeechSettings,
    key: &str,
) -> String {
    let mut normalized = speech.clone();
    normalized.original_endpoint = None;
    super::db::token_hash(&format!(
        "{}:{key}",
        serde_json::to_string(&normalized).unwrap_or_default()
    ))
}

pub(crate) fn legacy_minimax_voice_test_signature(
    speech: &crate::domain::model::SpeechSettings,
    key: &str,
    include_original_endpoint: bool,
) -> String {
    // Pre-profile proofs hashed these exact JSON field names, declaration order and f32 values.
    #[derive(serde::Serialize)]
    struct Dictionary<'a> {
        tone: &'a [String],
    }
    #[derive(serde::Serialize)]
    struct LegacySpeech<'a> {
        #[serde(skip_serializing_if = "Option::is_none")]
        original_endpoint: Option<&'a str>,
        base_url: &'a str,
        model: &'a str,
        voice_id: &'a str,
        speed: f32,
        pitch: i32,
        volume: f32,
        pronunciation_dict: Dictionary<'a>,
    }
    let legacy = LegacySpeech {
        original_endpoint: if include_original_endpoint {
            speech.original_endpoint.as_deref()
        } else {
            None
        },
        base_url: &speech.base_url,
        model: &speech.model,
        voice_id: &speech.voice_id,
        speed: speech.speed,
        pitch: speech.pitch,
        volume: speech.volume,
        pronunciation_dict: Dictionary {
            tone: &speech.pronunciation_dict.tone,
        },
    };
    let json = serde_json::to_string(&legacy).expect("legacy speech settings serialize");
    super::db::token_hash(&format!("{json}:{key}"))
}

#[test]
fn legacy_minimax_proofs_match_the_pre_profile_json_bytes() {
    use crate::domain::model::SpeechSettings;

    let with_original = r#"{"original_endpoint":"https://original.example/v1","base_url":"https://voices.example/v1","model":"speech-2.8-hd","voice_id":"测试音色","speed":1.2,"pitch":-1,"volume":0.7,"pronunciation_dict":{"tone":["ORIS/Oris"]}}"#;
    let without_original = r#"{"base_url":"https://voices.example/v1","model":"speech-2.8-hd","voice_id":"测试音色","speed":1.2,"pitch":-1,"volume":0.7,"pronunciation_dict":{"tone":["ORIS/Oris"]}}"#;
    let speech: SpeechSettings = serde_json::from_str(with_original).unwrap();
    for (include_original, expected) in [(false, without_original), (true, with_original)] {
        assert_eq!(
            legacy_minimax_voice_test_signature(&speech, "fixture-key", include_original),
            super::db::token_hash(&format!("{expected}:fixture-key"))
        );
    }
}

pub(crate) fn environment_name(name: &str) -> Option<String> {
    match name {
        "minimax" => Some("ORIS_MINIMAX_API_KEY".into()),
        "minimax_cn" | "minimax_global" | "minimax_custom" => {
            Some(format!("ORIS_{}_API_KEY", name.to_ascii_uppercase()))
        }
        name if is_minimax_origin_slot(name) => {
            Some(format!("ORIS_{}_API_KEY", name.to_ascii_uppercase()))
        }
        "tts_openai" => Some("ORIS_OPENAI_TTS_API_KEY".into()),
        "summary" => Some("ORIS_SUMMARY_API_KEY".into()),
        "summary_fallback" => Some("ORIS_SUMMARY_FALLBACK_API_KEY".into()),
        "calendar_ics" => Some("ORIS_CALENDAR_ICS_URL".into()),
        name if name.starts_with("mail:") => {
            let id: String = name[5..]
                .chars()
                .map(|character| {
                    if character.is_ascii_alphanumeric() {
                        character.to_ascii_uppercase()
                    } else {
                        '_'
                    }
                })
                .collect();
            Some(format!("ORIS_MAIL_{id}_PASSWORD"))
        }
        _ => None,
    }
}

pub(crate) fn origin_environment_name(name: &str) -> Option<&'static str> {
    match name {
        "tts_openai" => Some("ORIS_OPENAI_TTS_API_KEY_ORIGIN"),
        "summary" => Some("ORIS_SUMMARY_API_KEY_ORIGIN"),
        "summary_fallback" => Some("ORIS_SUMMARY_FALLBACK_API_KEY_ORIGIN"),
        _ => None,
    }
}

pub fn environment_secret(name: &str) -> Option<String> {
    crate::storage::config::environment_value(name).filter(|value| !value.trim().is_empty())
}

pub fn get_secret_origin(name: &str) -> String {
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    {
        let Some(variable) = environment_name(name) else {
            return "missing".into();
        };
        let Ok(env) = super::env_file::global() else {
            return "unavailable".into();
        };
        if env.origin(&variable) == Some("process_env") {
            return "process_env".into();
        }
        if env.get(&variable).is_some_and(|v| !v.trim().is_empty()) {
            return "env_file".into();
        }
        if env.origin(&variable).is_some() {
            return "missing".into();
        }
        #[cfg(target_os = "macos")]
        if super::legacy_credentials::pending(name) {
            return "legacy_pending".into();
        }
        "missing".into()
    }
    #[cfg(not(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    )))]
    {
        if environment_name(name)
            .and_then(|key| environment_secret(&key))
            .is_some()
        {
            return "env".into();
        }
        match get_secret(name) {
            Ok(Some(_)) => if cfg!(target_os = "windows") {
                "windows_dpapi"
            } else {
                "keychain"
            }
            .into(),
            Ok(None) => "missing".into(),
            Err(_) => "unavailable".into(),
        }
    }
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 200 || name.chars().any(char::is_control) {
        return Err("Invalid secret name".into());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub(crate) fn read_legacy_keychain(name: &str, allow_ui: bool) -> SecretResult {
    use crate::platform::native::ffi;
    let name = std::ffi::CString::new(name).map_err(|_| "凭据名称无效")?;
    let mut pointer = std::ptr::null_mut();
    let mut size = 0;
    let status = unsafe {
        ffi::oris_secret_read(name.as_ptr(), &mut pointer, &mut size, i32::from(allow_ui))
    };
    if status == -25300 {
        return Ok(None);
    }
    if status != 0 {
        return Err(format!("钥匙串暂不可读，请点击恢复访问（状态码 {status}）"));
    }
    if pointer.is_null() {
        return Err("钥匙串返回了空凭据".into());
    }
    let result = if (0..=32768).contains(&size) {
        String::from_utf8(
            unsafe { std::slice::from_raw_parts(pointer.cast::<u8>(), size as usize) }.to_vec(),
        )
        .map(Some)
        .map_err(|_| "凭据不是有效文本".into())
    } else {
        Err("凭据大小异常".into())
    };
    unsafe {
        if (0..=32768).contains(&size) {
            std::ptr::write_bytes(pointer.cast::<u8>(), 0, size as usize);
        }
        ffi::oris_native_free(pointer);
    }
    result
}
#[cfg(all(target_os = "macos", not(feature = "isolated-release")))]
pub fn get_secret(name: &str) -> SecretResult {
    validate_name(name)?;
    if let Some(value) = environment_name(name).and_then(|key| environment_secret(&key)) {
        return Ok(Some(value));
    }
    let mut cache = CACHE
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "凭据缓存暂不可用")?;
    cache
        .entry(name.into())
        .or_insert_with(|| read_legacy_keychain(name, false))
        .clone()
}
#[cfg(all(target_os = "macos", not(feature = "isolated-release")))]
pub fn authorize_secret(name: &str) -> Result<(), String> {
    validate_name(name)?;
    let result = read_legacy_keychain(name, true);
    CACHE
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "凭据缓存暂不可用")?
        .insert(name.into(), result.clone());
    result.map(|_| ())
}
#[cfg(all(target_os = "macos", not(feature = "isolated-release")))]
pub fn set_secret(name: &str, value: &str) -> Result<(), String> {
    validate_name(name)?;
    if value.is_empty() || value.len() > 32768 {
        return Err("请输入不超过 32 KB 的凭据".into());
    }
    let account = std::ffi::CString::new(name).map_err(|_| "凭据名称无效")?;
    let status = unsafe {
        crate::platform::native::ffi::oris_secret_write(
            account.as_ptr(),
            value.as_ptr().cast(),
            value.len() as i32,
        )
    };
    if status != 0 {
        return Err(format!("凭据保存失败（状态码 {status}）"));
    }
    CACHE
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "凭据缓存暂不可用")?
        .insert(name.into(), Ok(Some(value.into())));
    Ok(())
}
#[cfg(all(target_os = "macos", not(feature = "isolated-release")))]
pub fn delete_secret(name: &str) -> Result<(), String> {
    validate_name(name)?;
    let account = std::ffi::CString::new(name).map_err(|_| "凭据名称无效")?;
    let status = unsafe { crate::platform::native::ffi::oris_secret_delete(account.as_ptr()) };
    if status != 0 {
        return Err(format!("凭据删除失败（状态码 {status}）"));
    }
    CACHE
        .get_or_init(Default::default)
        .lock()
        .map_err(|_| "凭据缓存暂不可用")?
        .insert(name.into(), Ok(None));
    Ok(())
}
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn authorize_secret(_name: &str) -> Result<(), String> {
    Err("凭据存储需要 macOS".into())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn get_secret(name: &str) -> Result<Option<String>, String> {
    validate_name(name)?;
    if let Some(value) = environment_name(name).and_then(|key| environment_secret(&key)) {
        return Ok(Some(value));
    }
    Err("ORIS secret storage currently requires macOS Keychain".into())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn set_secret(name: &str, _value: &str) -> Result<(), String> {
    validate_name(name)?;
    Err("ORIS secret storage currently requires macOS Keychain".into())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn delete_secret(name: &str) -> Result<(), String> {
    validate_name(name)?;
    Err("ORIS secret storage currently requires macOS Keychain".into())
}

#[cfg(all(target_os = "windows", not(feature = "isolated-release")))]
pub fn authorize_secret(name: &str) -> Result<(), String> {
    get_secret(name).map(|_| ())
}

#[cfg(all(target_os = "windows", not(feature = "isolated-release")))]
pub fn get_secret(name: &str) -> Result<Option<String>, String> {
    validate_name(name)?;
    if let Some(value) = environment_name(name).and_then(|key| environment_secret(&key)) {
        return Ok(Some(value));
    }
    crate::platform::windows::read_protected(name)?
        .map(|bytes| {
            String::from_utf8(bytes).map_err(|_| "Stored credential is not valid UTF-8".into())
        })
        .transpose()
}

#[cfg(all(target_os = "windows", not(feature = "isolated-release")))]
pub fn set_secret(name: &str, value: &str) -> Result<(), String> {
    validate_name(name)?;
    crate::platform::windows::write_protected(name, value.as_bytes())
}

#[cfg(all(target_os = "windows", not(feature = "isolated-release")))]
pub fn delete_secret(name: &str) -> Result<(), String> {
    validate_name(name)?;
    crate::platform::windows::delete_protected(name)
}

#[cfg(all(test, target_os = "macos", not(feature = "isolated-release")))]
mod tests {
    use super::*;
    #[test]
    fn a_cached_access_error_is_reused_without_another_keychain_read() {
        let name = "test-cached-access-error";
        CACHE
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .insert(name.into(), Err("access denied".into()));
        for _ in 0..3 {
            assert_eq!(get_secret(name), Err("access denied".into()));
        }
        CACHE.get().unwrap().lock().unwrap().remove(name);
    }
}

#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
pub fn get_secret(name: &str) -> SecretResult {
    validate_name(name)?;
    let variable = environment_name(name).ok_or("未知凭据类型")?;
    let env = super::env_file::global()?;
    if env.origin(&variable).is_some() {
        return Ok(env.get(&variable).filter(|v| !v.trim().is_empty()));
    }
    #[cfg(target_os = "macos")]
    if super::legacy_credentials::pending(name) {
        return Err("旧凭据尚未迁移；请显式迁移一次或在界面填写新值".into());
    }
    Ok(None)
}
#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
pub fn set_secret(name: &str, value: &str) -> Result<(), String> {
    validate_name(name)?;
    if value.trim().is_empty() {
        return Ok(());
    }
    let variable = environment_name(name).ok_or("未知凭据类型")?;
    super::env_file::global()?.set(&variable, value)?;
    #[cfg(target_os = "macos")]
    super::legacy_credentials::mark_replaced(name);
    Ok(())
}

#[cfg(all(target_os = "windows", feature = "isolated-release"))]
pub fn authorize_secret(name: &str) -> Result<(), String> {
    validate_name(name)?;
    Err("Windows legacy credential import requires a verified migration adapter".into())
}
