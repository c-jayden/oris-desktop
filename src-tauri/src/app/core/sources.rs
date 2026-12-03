//! Source configuration, credential state and connection checks.
use super::*;

impl Core {
    pub(super) async fn bootstrap_sources(&self) -> Result<(), String> {
        if self.db.source("local-ui").await.is_err() {
            self.db
                .save_source(
                    &Source {
                        revision: 0,
                        id: "local-ui".into(),
                        name: "手动播报".into(),
                        kind: "local".into(),
                        enabled: true,
                        sensitivity: "normal".into(),
                        summary_enabled: false,
                        token_hint: None,
                        config: json!({}),
                        created_at: now_ms(),
                    },
                    None,
                )
                .await?;
        }
        if let Some(token) = config::environment_value("ORIS_LOCAL_API_TOKEN") {
            if !token.is_empty() {
                if token.len() < 32 {
                    return Err("ORIS_LOCAL_API_TOKEN 至少需要 32 个字符".into());
                }
                let mut s = self.db.source("env-client").await.unwrap_or(Source {
                    revision: 0,
                    id: "env-client".into(),
                    name: "外部应用（.env）".into(),
                    kind: "webhook".into(),
                    enabled: true,
                    sensitivity: "normal".into(),
                    summary_enabled: false,
                    token_hint: None,
                    config: json!({}),
                    created_at: now_ms(),
                });
                s.token_hint = Some(
                    token
                        .chars()
                        .rev()
                        .take(4)
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect(),
                );
                #[cfg(all(
                    any(target_os = "macos", target_os = "windows"),
                    feature = "isolated-release"
                ))]
                {
                    s.config["token_env"] = json!("ORIS_LOCAL_API_TOKEN");
                    s.config["token_mode"] = json!("reference");
                }
                self.db.save_source(&s, Some(&token)).await?;
            }
        }
        if let Some(host) = config::environment_value("ORIS_IMAP_HOST") {
            if !host.is_empty() {
                let username = config::environment_value("ORIS_IMAP_USERNAME").unwrap_or_default();
                let conf = MailConfig {
                    id: "mail-env".into(),
                    host,
                    port: config::environment_value("ORIS_IMAP_PORT")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(993),
                    username,
                    mailbox: config::environment_value("ORIS_IMAP_MAILBOX")
                        .unwrap_or("INBOX".into()),
                    secret_env: "ORIS_IMAP_PASSWORD".into(),
                    credential_mode: "reference".into(),
                    credential_id: String::new(),
                    ..Default::default()
                };
                let s = Source {
                    revision: 0,
                    id: "mail-env".into(),
                    name: "邮箱（.env）".into(),
                    kind: "mail".into(),
                    enabled: matches!(
                        config::environment_value("ORIS_IMAP_ENABLED").as_deref(),
                        Some("true") | Some("1")
                    ),
                    sensitivity: "normal".into(),
                    summary_enabled: matches!(
                        config::environment_value("ORIS_IMAP_SUMMARY").as_deref(),
                        Some("true") | Some("1")
                    ),
                    token_hint: None,
                    config: serde_json::to_value(conf).map_err(|e| e.to_string())?,
                    created_at: now_ms(),
                };
                self.db.save_source(&s, None).await?;
            }
        }
        Ok(())
    }
    // Collect the data the UI needs without exposing secret values.
    pub async fn provider_status(&self) -> Result<Value, String> {
        let speech = self.settings.read().await.speech.clone();
        self.provider_status_for(&speech).await
    }
    pub(super) async fn provider_status_for(
        &self,
        _speech: &SpeechSettings,
    ) -> Result<Value, String> {
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        {
            let mut status = self.db.provider_status().await?;
            if status
                .as_object_mut()
                .and_then(|status| status.remove("_mail_changed"))
                == Some(json!(true))
            {
                self.credentials_changed(true);
            }
            for slot in ["minimax", "minimax_cn", "minimax_global", "minimax_custom"] {
                status[slot] = match _speech.minimax_url_for_slot(slot) {
                    Some(url) => self.db.minimax_credential_status(url).await?,
                    None => json!({"configured":false, "origin":"missing", "revision":0}),
                };
            }
            #[cfg(target_os = "macos")]
            for name in ["minimax", "summary"] {
                if status[name]["origin"] == "missing"
                    && crate::storage::legacy_credentials::pending(name)
                {
                    status[name]["origin"] = json!("legacy_pending");
                }
            }
            Ok(status)
        }
        #[cfg(not(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        )))]
        {
            Ok(
                json!({"minimax":{"configured":false,"origin":"unavailable","revision":0},"summary":{"configured":false,"origin":"unavailable","revision":0}}),
            )
        }
    }
    pub async fn create_source(&self, name: String, kind: String) -> Result<Value, String> {
        let _sms_guard = if kind == "sms" {
            Some(self.sms_policy.lock().await)
        } else {
            None
        };
        if !matches!(kind.as_str(), "mail" | "webhook" | "notification" | "sms")
            || name.trim().is_empty()
        {
            return Err("请选择来源类型并填写名称".into());
        }
        if kind == "sms" {
            if !cfg!(target_os = "macos") {
                return Err("短信来源目前仅支持 macOS".into());
            }
            if self.db.sources().await?.iter().any(|s| s.kind == "sms") {
                return Err("短信来源已添加，请编辑现有来源".into());
            }
        }
        let id = if kind == "sms" {
            "local-sms".into()
        } else {
            uuid::Uuid::new_v4().to_string()
        };
        let token = if kind == "webhook" {
            Some(new_token())
        } else {
            None
        };
        let config = if kind == "mail" {
            serde_json::to_value(MailConfig {
                id: id.clone(),
                secret_env: String::new(),
                ..Default::default()
            })
            .map_err(|e| e.to_string())?
        } else if kind == "webhook" {
            json!({"debounce_enabled": false})
        } else {
            json!({})
        };
        let mut source = Source {
            revision: 0,
            id,
            name,
            kind,
            enabled: false,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: token.as_ref().map(|v| v[v.len() - 4..].to_string()),
            config,
            created_at: now_ms(),
        };
        source = self.db.save_source(&source, token.as_deref()).await?;
        self.changed();
        Ok(json!({"source":source,"token":token}))
    }
    // Save source rules and stop old playback if those rules now block it.
    pub async fn save_source(&self, mut s: Source) -> Result<Source, String> {
        let old = self.db.source(&s.id).await?;
        let _sms_guard = if old.kind == "sms" {
            Some(self.sms_policy.lock().await)
        } else {
            None
        };
        let old = self.db.source(&s.id).await?;
        if s.id == "mail-env" && config::environment_value("ORIS_IMAP_HOST").is_some() {
            return Err("此邮箱由环境配置管理，请修改对应 ORIS_IMAP_* 变量后重启".into());
        }
        if s.id == "local-ui" || !s.config.is_object() {
            return Err("此来源不可编辑或配置格式无效".into());
        }
        if s.name.trim().is_empty() {
            return Err("请填写来源名称".into());
        }
        s.config
            .as_object_mut()
            .map(|object| object.remove("last_received_at"));
        s.sensitivity = "normal".into();
        s.kind = old.kind.clone();
        s.created_at = old.created_at;
        s.token_hint = old.token_hint.clone();
        let keyword_config = [
            "include_keywords",
            "exclude_keywords",
            "urgent_keywords",
            "vip_senders",
            "muted_senders",
        ]
        .into_iter()
        .map(|key| {
            let values = s
                .config
                .get(key)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            (
                key,
                Value::Array(
                    values
                        .into_iter()
                        .filter(|v| v.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 200))
                        .take(50)
                        .collect(),
                ),
            )
        })
        .collect::<Vec<_>>();
        let vip_bypass_quiet = s.config.get("vip_bypass_quiet").and_then(Value::as_bool);
        if s.kind == "sms" {
            native::set_sms_codes_allowed(false);
            s.summary_enabled = false;
            s.config = json!({"sms_epoch":if !old.enabled&&s.enabled {uuid::Uuid::new_v4().to_string()}else{old.config["sms_epoch"].as_str().unwrap_or("initial").to_owned()}});
        }
        if matches!(s.kind.as_str(), "webhook" | "notification") {
            let enabled = s
                .config
                .get("debounce_enabled")
                .and_then(Value::as_bool)
                .unwrap_or(s.kind == "notification");
            let seconds = s
                .config
                .get("debounce_seconds")
                .and_then(Value::as_u64)
                .unwrap_or(if s.kind == "notification" { 30 } else { 5 });
            if !(1..=60).contains(&seconds) {
                return Err("合并等待时长须为1至60秒".into());
            }
            s.config["debounce_enabled"] = json!(enabled);
            s.config["debounce_seconds"] = json!(seconds);
        }
        if s.kind == "notification" {
            let bundle = s
                .config
                .get("bundle_id")
                .and_then(Value::as_str)
                .unwrap_or("");
            if bundle.trim().is_empty() {
                return Err("请选择要接收通知的应用".into());
            }
            if self.db.sources().await?.iter().any(|other| {
                other.id != s.id
                    && other.kind == "notification"
                    && other.config.get("bundle_id").and_then(Value::as_str) == Some(bundle)
            }) {
                return Err("这个应用已经添加，请编辑已有的通知来源".into());
            }
        }
        if s.kind == "mail" {
            let mut config: MailConfig =
                serde_json::from_value(s.config.clone()).map_err(|e| e.to_string())?;
            config.id = s.id.clone();
            if s.enabled
                && (config.host.trim().is_empty()
                    || config.username.trim().is_empty()
                    || config.port == 0)
            {
                return Err("请填写 IMAP 服务器、用户名和端口".into());
            }
            s.config = serde_json::to_value(config).map_err(|e| e.to_string())?;
        }
        for (key, value) in keyword_config {
            s.config[key] = value;
        }
        if let Some(bypass) = vip_bypass_quiet {
            s.config["vip_bypass_quiet"] = json!(bypass);
        }
        // Playback commits, grant changes and source policy changes share this
        // lock. A late prepared buffer cannot start between save and revocation.
        let mut rt = self.runtime.lock().await;
        match self.db.save_source(&s, None).await {
            Ok(saved) => s = saved,
            Err(error) => {
                self.player.stop_now();
                return Err(error);
            }
        }
        if (old.enabled && !s.enabled)
            || (old.summary_enabled && !s.summary_enabled)
            || (s.kind == "notification"
                && crate::domain::notification_policy::policy_changed(&old, &s))
        {
            self.revoke_source_locked(&mut rt, &s.id).await?;
        }
        if s.kind == "notification" && crate::domain::notification_policy::policy_changed(&old, &s)
        {
            self.db.consolidate_notifications(Some(&s.id)).await?;
        }
        drop(rt);
        self.changed();
        Ok(s)
    }
    // Topic edits are partial and serialized with collection/source changes.
    pub async fn save_sms_topics(&self, id: &str, topics: Vec<String>) -> Result<Source, String> {
        if topics.len() > 50
            || topics
                .iter()
                .any(|t| t.trim().is_empty() || t.len() > 200 || t.chars().any(char::is_control))
        {
            return Err("最多添加 50 个主题，每项最多 200 字节且不能包含换行".into());
        }
        let mut unique = Vec::new();
        for topic in topics {
            let topic = topic.trim().to_owned();
            if !unique
                .iter()
                .any(|old: &String| old.to_lowercase() == topic.to_lowercase())
            {
                unique.push(topic);
            }
        }
        let _guard = self.sms_policy.lock().await;
        let mut source = self.db.source(id).await?;
        if source.kind != "sms" {
            return Err("此来源不是短信来源".into());
        }
        source.config["exclude_keywords"] = json!(unique);
        native::set_sms_codes_allowed(false);
        source = self.db.save_source(&source, None).await?;
        self.changed();
        Ok(source)
    }
    pub async fn source_token(&self, id: &str) -> Result<Value, String> {
        let source = self.db.source(id).await?;
        if source.kind != "webhook" {
            return Err("此来源不使用访问令牌".into());
        }
        let token = source.config["token_env"]
            .as_str()
            .and_then(secrets::environment_secret)
            .ok_or("旧令牌未保留明文，请从原调用工具取回；现有连接不受影响")?;
        if self
            .db
            .authenticate(&token)
            .await?
            .is_none_or(|saved| saved.id != id)
        {
            return Err("已保存令牌与来源不一致，请检查来源配置".into());
        }
        Ok(json!({"token": token}))
    }
    // Replace a source token. The previous token will no longer work.
    pub async fn rotate_token(&self, id: &str) -> Result<Value, String> {
        let mut s = self.db.source(id).await?;
        if s.kind != "webhook" {
            return Err("只有接口来源使用令牌".into());
        }
        if s.config.get("token_mode").and_then(Value::as_str) == Some("reference") {
            return Err("此来源令牌由环境变量提供，不能在界面静默替换".into());
        }
        let token = new_token();
        s.token_hint = Some(token[token.len() - 4..].into());
        self.db.save_source(&s, Some(&token)).await?;
        self.changed();
        Ok(json!({"token":token}))
    }
    pub async fn revoke_source_output(&self, source_id: &str) -> Result<(), String> {
        let mut rt = self.runtime.lock().await;
        self.revoke_source_locked(&mut rt, source_id).await
    }
    pub(crate) async fn revoke_source_locked(
        &self,
        rt: &mut Runtime,
        source_id: &str,
    ) -> Result<(), String> {
        if let Some(id) = rt.manual_grant.clone() {
            match self.db.job(&id).await {
                Ok(job) => {
                    if job.source_id == source_id
                        || !self.db.notification_playback_allowed(&job).await?
                    {
                        rt.manual_grant = None;
                    }
                }
                // A policy change may have consolidated this waiting row.
                Err(_) => rt.manual_grant = None,
            }
        }
        if let Some(id) = rt.playback.job_id.clone() {
            let active = self.db.job(&id).await?;
            let revoked = !self.db.notification_playback_allowed(&active).await?
                || active.source_id == source_id
                || (active.kind == "briefing" && !self.db.validate_briefing(&id).await?);
            if revoked {
                self.player.stop_now();
                rt.generation = rt.generation.wrapping_add(1);
                rt.playback = Playback::default();
                rt.manual_grant = None;
                rt.user_paused = false;
                self.db
                    .edit_job(&id, |j| {
                        if !j.terminal() && !j.handled {
                            j.status = if j.text.is_empty() {
                                "pending_summary"
                            } else {
                                "queued"
                            }
                            .into();
                            j.wait_reason = Some("来源规则已改变，等待重新核验".into());
                            j.ready_at = now_ms();
                        }
                        Ok(())
                    })
                    .await?;
            }
        }
        Ok(())
    }
    // Accept a message through the shared database path, then notify configured actions.
    pub async fn test_connection(
        &self,
        kind: &str,
        source_id: Option<String>,
    ) -> Result<String, String> {
        if let Some(site) = kind.strip_prefix("voice_preview_") {
            let id = source_id
                .as_deref()
                .and_then(|s| uuid::Uuid::parse_str(s).ok())
                .ok_or("Invalid preview ID")?;
            return self.voice_preview(id, site).await;
        }
        match kind {
            "minimax_cn" | "minimax_global" | "minimax_original" => {
                let site = kind.trim_start_matches("minimax_").to_owned();
                let auth = self
                    .snapshot_speech_auth_with_transform(|s| {
                        s.speech = s.speech.for_site(&site)?;
                        s.speech.provider = "minimax".into();
                        Ok(())
                    })
                    .await
                    .map_err(|error| error.message)?;
                let signature = voice_test_signature_with_secret(&auth.settings, &auth.secret);
                let result =
                    services::test_minimax_with_auth(&auth, &auth.settings.output_language).await?;
                clear_tested_speech_block(
                    &mut self.runtime.lock().await.tts_billing_blocked,
                    &auth.account_fingerprint,
                );
                self.db
                    .set_meta(&voice_proof_key(&auth.settings)?, &signature)
                    .await?;
                Ok(result)
            }
            "minimax" => {
                let auth = self
                    .snapshot_speech_auth_with_transform(|s| {
                        s.speech.provider = "minimax".into();
                        Ok(())
                    })
                    .await
                    .map_err(|error| error.message)?;
                let signature = voice_test_signature_with_secret(&auth.settings, &auth.secret);
                let result =
                    services::test_minimax_with_auth(&auth, &auth.settings.output_language).await;
                if result.is_ok() {
                    clear_tested_speech_block(
                        &mut self.runtime.lock().await.tts_billing_blocked,
                        &auth.account_fingerprint,
                    );
                }
                self.db
                    .set_meta(
                        &voice_proof_key(&auth.settings)?,
                        if result.is_ok() { &signature } else { "" },
                    )
                    .await?;
                self.changed();
                result
            }
            "tts_openai" => {
                let auth = self
                    .snapshot_speech_auth_with_transform(|s| {
                        s.speech.provider = "openai".into();
                        Ok(())
                    })
                    .await
                    .map_err(|error| error.message)?;
                let result =
                    services::test_openai_tts_with_auth(&auth, &auth.settings.output_language)
                        .await;
                if result.is_ok() {
                    clear_tested_speech_block(
                        &mut self.runtime.lock().await.tts_billing_blocked,
                        &auth.account_fingerprint,
                    );
                }
                self.changed();
                result
            }
            "summary" => {
                let auth = self
                    .snapshot_summary_auth(None)
                    .await
                    .map_err(|error| error.message)?;
                services::test_summary_with_auth(&auth, &auth.output_language).await
            }
            "summary_fallback" => {
                let (temp, secret, lang) = self.snapshot_summary_fallback_test_auth().await?;
                services::test_summary_fallback_with_auth(&temp, &secret, &lang).await
            }
            "mail" => {
                let s = self.db.source(&source_id.ok_or("缺少邮箱来源")?).await?;
                let signature = mail_test_signature(&s);
                let c: MailConfig = serde_json::from_value(s.config).map_err(|e| e.to_string())?;
                let result = mail::test(&c).await;
                self.db
                    .set_meta(
                        &format!("mail_test:{}", s.id),
                        if result.is_ok() { &signature } else { "" },
                    )
                    .await?;
                self.changed();
                result
            }
            _ => Err("未知连接类型".into()),
        }
    }
}
fn clear_tested_speech_block(blocked: &mut Option<(String, String)>, tested_account: &str) {
    blocked.take_if(|(account, _)| account == tested_account);
}

#[cfg(test)]
#[test]
fn successful_probe_clears_only_the_tested_accounts_billing_block() {
    let mut blocked = Some(("account-b".to_owned(), "quota".to_owned()));
    clear_tested_speech_block(&mut blocked, "account-a");
    assert!(blocked.is_some());
    clear_tested_speech_block(&mut blocked, "account-b");
    assert!(blocked.is_none());
}

// Store hashes only. A changed credential or connection setting needs a new test.
pub(super) fn voice_test_signature_with_secret(settings: &Settings, secret: &str) -> String {
    secrets::voice_test_signature_with_secret(&settings.speech, secret)
}
pub(super) fn voice_proof_key(settings: &Settings) -> Result<String, String> {
    let slot = if settings.speech.provider == "minimax" {
        secrets::minimax_origin_slot(&settings.speech.base_url)?
    } else {
        settings.speech.active_credential().to_owned()
    };
    Ok(format!("voice_site_test:{slot}"))
}
pub(super) fn mail_test_signature(source: &Source) -> String {
    let config: MailConfig = serde_json::from_value(source.config.clone()).unwrap_or_default();
    let secret = mail::password(&config).unwrap_or_default();
    token_hash(&format!(
        "{}:{}",
        serde_json::to_string(&config).unwrap_or_default(),
        secret
    ))
}

impl Core {
    pub(super) async fn site_verified(&self, settings: &Settings) -> Result<bool, String> {
        let Some(secret) = self
            .read_speech_secret(settings, settings.speech.active_credential())
            .ok()
            .flatten()
        else {
            return Ok(false);
        };
        let signature = voice_test_signature_with_secret(settings, &secret);
        if let Some(saved) = self.db.meta(&voice_proof_key(settings)?).await? {
            return Ok(saved == signature);
        }
        let legacy_slot = format!("voice_site_test:{}", settings.speech.credential());
        let old_minimax_proof = |include_original| {
            (settings.speech.provider == "minimax").then(|| {
                secrets::legacy_minimax_voice_test_signature(
                    &settings.speech,
                    &secret,
                    include_original,
                )
            })
        };
        let legacy = old_minimax_proof(false);
        if let Some(saved) = self.db.meta(&legacy_slot).await? {
            if saved == signature || Some(saved.as_str()) == legacy.as_deref() {
                return Ok(true);
            }
        }
        let previous = token_hash(&format!(
            "{}:{}",
            serde_json::to_string(&settings.speech).unwrap_or_default(),
            secret
        ));
        let legacy_with_original = old_minimax_proof(true);
        for key in ["voice_test_signature", "candidate_voice_test"] {
            if self.db.meta(key).await?.is_some_and(|saved| {
                saved == signature
                    || saved == previous
                    || Some(saved.as_str()) == legacy.as_deref()
                    || Some(saved.as_str()) == legacy_with_original.as_deref()
            }) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
