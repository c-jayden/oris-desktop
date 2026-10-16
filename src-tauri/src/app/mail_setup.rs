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
    if !provided && config.credential_mode != "reference" {
        if let Some(old) = &existing {
            let old: MailConfig =
                serde_json::from_value(old.config.clone()).map_err(|_| "现有邮箱配置无效")?;
            config.secret_env = old.secret_env;
            config.credential_id = old.credential_id;
            config.credential_mode = old.credential_mode;
        }
    }
    let secret = if provided {
        supplied
    } else if config.credential_mode == "reference" {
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
        persist(&format!("mail:{}", config.credential_id), &secret)?;
    }
    let mut value = serde_json::to_value(&config).map_err(|_| "无法保存草稿")?;
    for key in ["include_keywords", "exclude_keywords", "urgent_keywords"] {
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
    db.set_meta(
        &format!("mail_draft:{}", draft.id),
        &json!({"source":draft,"state":"testing"}).to_string(),
    )
    .await?;
    let verified_config = config.clone();
    let verified_secret = token_hash(&secret);
    if let Err(message) = probe(config, secret).await {
        db.set_meta(
            &format!("mail_draft:{}", draft.id),
            &json!({"source":draft,"state":"failed"}).to_string(),
        )
        .await?;
        return Ok(Outcome {
            saved: true,
            activated: false,
            success: false,
            message: format!("草稿已保存，未生效；原连接保持不变。{message}"),
        });
    }
    if resolve(&verified_config)
        .map(|value| token_hash(&value))
        .ok()
        .as_deref()
        != Some(verified_secret.as_str())
    {
        return Ok(Outcome {
            saved: true,
            activated: false,
            success: false,
            message: "草稿已保存，但凭据在测试期间发生变化；原连接保持不变，请重试。".into(),
        });
    }
    if let Err(message) = db.activate_mail(draft, existing, signature).await {
        return Ok(Outcome {
            saved: true,
            activated: false,
            success: false,
            message: format!("连接验证成功，但草稿未生效：{message}"),
        });
    }
    notify();
    Ok(Outcome {
        saved: true,
        activated: true,
        success: true,
        message: "配置已保存并通过只读验证，新的接收设置已生效。".into(),
    })
}

#[cfg(all(test, target_os = "macos", feature = "isolated-release"))]
mod tests {
    use super::*;
    use crate::storage::env_file::EnvStore;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    fn draft(id: &str) -> Source {
        Source {
            id: id.into(),
            name: "Fixture mail".into(),
            kind: "mail".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            created_at: 1,
            config: serde_json::to_value(MailConfig {
                id: id.into(),
                host: "imap.example.com".into(),
                username: "fixture@example.com".into(),
                secret_env: String::new(),
                ..Default::default()
            })
            .unwrap(),
        }
    }
    async fn fixture() -> (tempfile::TempDir, Database, Arc<EnvStore>, Source) {
        let root = tempfile::tempdir().unwrap();
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        let db = Database::open(&root.path().join("db"))
            .unwrap()
            .with_files(root.path(), env.clone())
            .await
            .unwrap();
        let source = draft(&uuid::Uuid::new_v4().to_string());
        db.save_source(&source, None).await.unwrap();
        let source = db.source(&source.id).await.unwrap();
        env.set(source.config["secret_env"].as_str().unwrap(), "old-secret")
            .unwrap();
        db.set_meta("mail_cursor:fixture", "untouched")
            .await
            .unwrap();
        (root, db, env, source)
    }
    fn resolve(env: &EnvStore, c: &MailConfig) -> Result<String, String> {
        env.get(&c.secret_env)
            .filter(|v| !v.is_empty())
            .ok_or("missing fixture secret".into())
    }
    #[tokio::test]
    async fn draft_test_uses_unsaved_fields_and_old_secret_without_any_persistence_or_reconnect() {
        let (root, db, env, old) = fixture().await;
        let before_config = std::fs::read(root.path().join("config.toml")).unwrap();
        let before_env = std::fs::read(root.path().join(".env")).unwrap();
        let mut proposal = old.clone();
        proposal.config["host"] = json!("draft.example.com");
        let check = db.clone();
        let id = old.id.clone();
        let expected = old.config.clone();
        let notify = Arc::new(AtomicUsize::new(0));
        let count = notify.clone();
        let result = run(
            &db,
            proposal,
            String::new(),
            false,
            |c| resolve(&env, c),
            |_, _| panic!("draft must not save credentials"),
            move |c, secret| async move {
                assert_eq!(c.host, "draft.example.com");
                assert_eq!(secret, "old-secret");
                assert_eq!(check.source(&id).await.unwrap().config, expected);
                Ok("fixture read-only success".into())
            },
            move || {
                count.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await
        .unwrap();
        assert!(result.success);
        assert!(!result.saved);
        assert!(!result.activated);
        assert_eq!(notify.load(Ordering::SeqCst), 0);
        assert_eq!(
            std::fs::read(root.path().join("config.toml")).unwrap(),
            before_config
        );
        assert_eq!(std::fs::read(root.path().join(".env")).unwrap(), before_env);
        assert!(db
            .meta(&format!("mail_draft:{}", old.id))
            .await
            .unwrap()
            .is_none());
        assert_eq!(
            db.meta("mail_cursor:fixture").await.unwrap().as_deref(),
            Some("untouched")
        );
    }
    #[tokio::test]
    async fn failed_edit_preserves_active_secret_and_connection_then_success_switches_once() {
        let (_root, db, env, old) = fixture().await;
        let old_key = old.config["secret_env"].as_str().unwrap().to_owned();
        let count = Arc::new(AtomicUsize::new(0));
        let notify = count.clone();
        let result = run(
            &db,
            old.clone(),
            "replacement".into(),
            true,
            |c| resolve(&env, c),
            |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
            |_, _| async { Err("fixture authentication refused".into()) },
            move || {
                notify.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await
        .unwrap();
        assert!(result.saved);
        assert!(!result.activated);
        assert_eq!(db.source(&old.id).await.unwrap().config, old.config);
        assert_eq!(env.get(&old_key).as_deref(), Some("old-secret"));
        assert_eq!(count.load(Ordering::SeqCst), 0);
        let notify = count.clone();
        let check = db.clone();
        let id = old.id.clone();
        let expected = old.config.clone();
        let probe_count = count.clone();
        let result = run(
            &db,
            old.clone(),
            "replacement".into(),
            true,
            |c| resolve(&env, c),
            |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
            move |c, secret| async move {
                assert_eq!(secret, "replacement");
                assert!(!c.credential_id.is_empty());
                assert_eq!(check.source(&id).await.unwrap().config, expected);
                assert_eq!(probe_count.load(Ordering::SeqCst), 0);
                assert!(check
                    .meta(&format!("mail_draft:{id}"))
                    .await
                    .unwrap()
                    .is_some());
                Ok("ok".into())
            },
            move || {
                notify.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await
        .unwrap();
        assert!(result.activated);
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let active = db.source(&old.id).await.unwrap();
        assert!(active.enabled);
        assert_ne!(active.config["secret_env"], old.config["secret_env"]);
        assert_eq!(
            env.get(active.config["secret_env"].as_str().unwrap())
                .as_deref(),
            Some("replacement")
        );
        assert!(db
            .meta(&format!("mail_draft:{}", old.id))
            .await
            .unwrap()
            .is_none());
        assert_eq!(
            db.meta("mail_cursor:fixture").await.unwrap().as_deref(),
            Some("untouched")
        );
    }
    #[tokio::test]
    async fn failed_new_source_never_becomes_active_and_concurrent_deletion_is_not_resurrected() {
        let (_root, db, env, old) = fixture().await;
        let new = draft(&uuid::Uuid::new_v4().to_string());
        let id = new.id.clone();
        let result = run(
            &db,
            new,
            "new-secret".into(),
            true,
            |c| resolve(&env, c),
            |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
            |_, _| async { Err("fixture network failure".into()) },
            || panic!("must not reconnect"),
        )
        .await
        .unwrap();
        assert!(result.saved);
        assert!(!result.activated);
        assert!(db.source(&id).await.is_err());
        let other = db.clone();
        let deleted = old.id.clone();
        let result = run(
            &db,
            old.clone(),
            String::new(),
            true,
            |c| resolve(&env, c),
            |_, _| panic!("blank edit reuses stored credential"),
            move |_, _| async move {
                other.delete_source(&deleted).await.unwrap();
                Ok("ok".into())
            },
            || panic!("conflict must not activate"),
        )
        .await
        .unwrap();
        assert!(!result.activated);
        assert!(db.source(&old.id).await.is_err());
    }
}

#[cfg(all(test, target_os = "macos", feature = "isolated-release"))]
mod new_source_tests {
    use super::*;
    use crate::storage::env_file::EnvStore;
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[tokio::test]
    async fn a_new_source_is_only_visible_after_readonly_success_and_draft_failure_has_no_writes() {
        let root = tempfile::tempdir().unwrap();
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        let db = Database::open(&root.path().join("db"))
            .unwrap()
            .with_files(root.path(), env.clone())
            .await
            .unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let source = Source {
            id: id.clone(),
            name: "Fixture".into(),
            kind: "mail".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            created_at: 1,
            config: serde_json::to_value(MailConfig {
                id: id.clone(),
                host: "imap.example.com".into(),
                username: "fixture@example.com".into(),
                secret_env: String::new(),
                ..Default::default()
            })
            .unwrap(),
        };
        let failed = run(
            &db,
            source.clone(),
            "fixture-key".into(),
            false,
            |_| panic!("provided key"),
            |_, _| panic!("test cannot persist"),
            |_, _| async { Err("fixture failure".into()) },
            || panic!("test cannot activate"),
        )
        .await
        .unwrap();
        assert!(!failed.saved && !failed.activated && !failed.success);
        assert!(!root.path().join(".env").exists());
        assert!(db.sources().await.unwrap().is_empty());
        let count = AtomicUsize::new(0);
        let check = db.clone();
        let test_id = id.clone();
        let success = run(
            &db,
            source,
            "fixture-key".into(),
            true,
            |c| env.get(&c.secret_env).ok_or("missing".into()),
            |name, value| env.set(&secrets::environment_name(name).unwrap(), value),
            move |_, _| async move {
                assert!(check.source(&test_id).await.is_err());
                assert!(check
                    .meta(&format!("mail_draft:{test_id}"))
                    .await
                    .unwrap()
                    .is_some());
                Ok("ok".into())
            },
            || {
                count.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await
        .unwrap();
        assert!(success.activated);
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(db.source(&id).await.unwrap().enabled);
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
#[cfg(test)]
mod environment_policy_tests {
    #[test]
    fn environment_owned_mail_can_be_tested_without_allowing_an_ineffective_gui_save() {
        assert!(super::authorize_mode("mail-env", false, Some("imap.example.com".into())).is_ok());
        assert!(super::authorize_mode("mail-env", true, Some("imap.example.com".into())).is_err());
        assert!(super::authorize_mode("mail-env", true, None).is_ok());
    }
}
