// Validate an isolated connection, then atomically activate a tested credential revision.
use crate::{
    domain::model::{MailConfig, Source},
    integrations::mail,
    storage::{
        db::{token_hash, Database},
        secrets,
    },
};
use serde::Serialize;
use serde_json::json;
use std::future::Future;

#[derive(Serialize)]
pub struct Outcome {
    pub saved: bool,
    pub activated: bool,
    pub success: bool,
    pub message: String,
}

#[expect(
    clippy::too_many_arguments,
    reason = "Keep the independently injected credential, probe and notification boundaries explicit."
)]
pub async fn run<F, Fut, R, W, N>(
    db: &Database,
    mut draft: Source,
    supplied: String,
    save: bool,
    resolve: R,
    persist: W,
    probe: F,
    notify: N,
) -> Result<Outcome, String>
where
    R: Fn(&MailConfig) -> Result<String, String>,
    W: Fn(&str, &str) -> Result<(), String>,
    F: FnOnce(MailConfig, String) -> Fut,
    Fut: Future<Output = Result<String, String>>,
    N: FnOnce(),
{
    if save {
        db.check_configuration(
            "source",
            &draft.id,
            crate::app::context::expected_configuration("source", &draft.id),
        )
        .await?;
    }
    let existing = db.sources().await?.into_iter().find(|s| s.id == draft.id);
    if draft.kind != "mail" || existing.as_ref().is_some_and(|s| s.kind != "mail") {
        return Err("此来源不可通过邮箱编辑器修改".into());
    }
    if existing.is_none() && uuid::Uuid::parse_str(&draft.id).is_err() {
        return Err("邮箱草稿标识无效".into());
    }
    let mut config: MailConfig =
        serde_json::from_value(draft.config.clone()).map_err(|_| "邮箱配置无效")?;
    config.id = draft.id.clone();
    mail::validate_config(&config)?;
    draft.name = draft.name.trim().to_owned();
    if draft.name.chars().count() > 80 {
        return Err("邮箱名称最多80个字符".into());
    }
    if draft.name.is_empty() {
        return Err("请填写邮箱名称或账号".into());
    }
    let provided = !supplied.trim().is_empty();
    let saved_credential = !provided
        && save
        && db
            .saved_mail_credential(&draft.id, &config.credential_id, &config.secret_env)
            .await?;
    if !provided && !saved_credential && config.credential_mode != "reference" {
        if let Some(old) = &existing {
            let old: MailConfig =
                serde_json::from_value(old.config.clone()).map_err(|_| "现有邮箱配置无效")?;
            config.secret_env = old.secret_env;
            config.credential_id = old.credential_id;
            config.credential_mode = old.credential_mode;
        }
    }
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    let _credential_lease = db
        .files
        .as_ref()
        .map(|files| files.env.lease(&config.secret_env))
        .transpose()?;
    let secret = if provided {
        supplied
    } else if saved_credential || config.credential_mode == "reference" {
        resolve(&config)?
    } else if let Some(old) = &existing {
        resolve(&serde_json::from_value(old.config.clone()).map_err(|_| "现有邮箱配置无效")?)?
    } else {
        return Err("请填写授权码或引用已配置的环境变量".into());
    };
    if secret.trim().is_empty() {
        return Err("授权码未配置".into());
    }
    if secret.len() > 32768 || secret.contains(['\r', '\n', '\0']) {
        return Err("邮箱授权码长度或格式无效".into());
    }
    if !save {
        let result = probe(config, secret).await;
        return Ok(Outcome {
            saved: false,
            activated: false,
            success: result.is_ok(),
            message: result.unwrap_or_else(|e| e),
        });
    }
    // Immutable revisions leave every active poll/IDLE connection on its old secret.
    if provided {
        config.credential_mode = "managed".into();
        config.credential_id = format!("{}-{}", draft.id, uuid::Uuid::new_v4());
        config.secret_env = secrets::environment_name(&format!("mail:{}", config.credential_id))
            .ok_or("凭据引用无效")?;
    }
    let mut value = serde_json::to_value(&config).map_err(|_| "无法保存草稿")?;
    for key in [
        "include_keywords",
        "exclude_keywords",
        "urgent_keywords",
        "vip_senders",
        "muted_senders",
    ] {
        let words: Vec<_> = draft
            .config
            .get(key)
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .filter(|word| !word.is_empty() && word.len() <= 200)
            .take(50)
            .collect();
        value[key] = json!(words);
    }
    if let Some(bypass) = draft
        .config
        .get("vip_bypass_quiet")
        .and_then(serde_json::Value::as_bool)
    {
        value["vip_bypass_quiet"] = json!(bypass);
    }
    draft.config = value;
    draft.sensitivity = "normal".into();
    if let Some(old) = &existing {
        draft.created_at = old.created_at;
        draft.token_hint = old.token_hint.clone();
    }
    let signature = token_hash(&format!(
        "{}:{}",
        serde_json::to_string(&config).map_err(|_| "无法校验草稿")?,
        secret
    ));
    let owned = provided.then(|| format!("mail:{}", config.credential_id));
    let (attempt, _attempt_guard) = db
        .begin_mail_setup(&draft, owned.as_deref().map(|name| (name, secret.as_str())))
        .await?;
    if let Some(name) = owned.as_deref() {
        persist(name, &secret)?;
    }
    if !db.publish_mail_setup(&attempt, &draft).await? {
        db.finish_mail_setup(&attempt, "interrupted").await?;
        cleanup(db).await;
        return Ok(Outcome {
            saved: false,
            activated: false,
            success: false,
            message: "此草稿已被较新的保存或取消取代；原连接保持不变。".into(),
        });
    }
    let verified_config = config.clone();
    let verified_secret = token_hash(&secret);
    if let Err(message) = probe(config, secret).await {
        let current = db.finish_mail_setup(&attempt, "failed").await?;
        cleanup(db).await;
        return Ok(Outcome {
            saved: true,
            activated: false,
            success: false,
            message: if current {
                format!("草稿已保存，未生效；原连接保持不变。{message}")
            } else {
                "此草稿已被较新的保存取代；原连接保持不变。".into()
            },
        });
    }
    if resolve(&verified_config)
        .map(|value| token_hash(&value))
        .ok()
        .as_deref()
        != Some(verified_secret.as_str())
    {
        db.finish_mail_setup(&attempt, "failed").await?;
        cleanup(db).await;
        return Ok(Outcome {
            saved: true,
            activated: false,
            success: false,
            message: "草稿已保存，但凭据在测试期间发生变化；原连接保持不变，请重试。".into(),
        });
    }
    if let Err(message) = db
        .activate_mail_attempt(draft, existing, signature, Some(attempt.clone()))
        .await
    {
        db.finish_mail_setup(&attempt, "failed").await?;
        cleanup(db).await;
        return Ok(Outcome {
            saved: true,
            activated: false,
            success: false,
            message: format!("连接验证成功，但草稿未生效：{message}"),
        });
    }
    cleanup(db).await;
    notify();
    Ok(Outcome {
        saved: true,
        activated: true,
        success: true,
        message: "配置已保存并通过只读验证，新的接收设置已生效。".into(),
    })
}

async fn cleanup(db: &Database) {
    if db.cleanup_mail_credentials().await.is_err() {
        log::warn!("MAIL_CREDENTIAL_CLEANUP_PENDING; detail=redacted");
    }
}

// Environment-owned sources remain read-only in the GUI, but draft probes are allowed.
pub fn authorize_mode(
    id: &str,
    save: bool,
    environment_host: Option<String>,
) -> Result<(), String> {
    if save && id == "mail-env" && environment_host.is_some() {
        return Err(
            "此邮箱由环境配置管理；可以测试草稿，请通过 ORIS_IMAP_* 配置修改正式连接".into(),
        );
    }
    Ok(())
}

#[cfg(all(
    test,
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
#[path = "mail_setup/tests.rs"]
mod tests;

#[cfg(all(
    test,
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
#[path = "mail_setup/new_source_tests.rs"]
mod new_source_tests;

#[cfg(test)]
#[path = "mail_setup/environment_policy_tests.rs"]
mod environment_policy_tests;
