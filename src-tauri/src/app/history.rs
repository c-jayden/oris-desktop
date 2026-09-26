// Optional local history protection. It never grants or blocks speech.
use super::core::Core;
use argon2::{password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString}, Argon2};
use serde_json::{json, Value};
use std::{sync::Arc, time::{Duration, Instant}};

#[derive(Default)]
pub struct HistoryLock {
    pub hash: Option<String>,
    pub locked: bool,
    pub version: u64,
    failures: u32,
    retry_after: Option<Instant>,
}
impl HistoryLock {
    pub fn new(hash: Option<String>) -> Self {
        let hash = hash.filter(|v| !v.is_empty());
        Self { locked: hash.is_some(), hash, ..Self::default() }
    }
    pub fn lock(&mut self) {
        self.version = self.version.wrapping_add(1);
        self.locked = self.hash.is_some();
    }
    pub fn status(&self) -> Value {
        json!({"enabled": self.hash.is_some(), "locked": self.locked})
    }
}

impl Core {
    pub async fn require_history_unlocked(&self) -> Result<(), String> {
        if self.runtime.lock().await.history.locked {
            Err("请先解锁历史消息".into())
        } else { Ok(()) }
    }
    pub async fn lock_history(&self) {
        self.runtime.lock().await.history.lock();
        self.changed();
    }
    pub async fn configure_history_password(&self, password: String) -> Result<(), String> {
        let _control = self.history_control.lock().await;
        self.require_history_unlocked().await?;
        if !password.is_empty() && !(8..=256).contains(&password.chars().count()) {
            return Err("密码须为 8–256 个字符，留空可移除密码".into());
        }
        let version = self.runtime.lock().await.history.version;
        let encoded = if password.is_empty() { None } else {
            Some(tokio::task::spawn_blocking(move || {
                let salt = SaltString::generate(&mut OsRng);
                Argon2::default().hash_password(password.as_bytes(), &salt)
                    .map(|hash| hash.to_string()).map_err(|_| "无法保存密码".to_string())
            }).await.map_err(|e| e.to_string())??)
        };
        let mut rt = self.runtime.lock().await;
        if rt.history.locked || rt.history.version != version {
            return Err("客户端已重新锁定，请解锁后再修改密码".into());
        }
        self.db.set_meta("history_password_hash", encoded.as_deref().unwrap_or("")).await?;
        rt.history = HistoryLock::new(encoded);
        rt.history.locked = false;
        rt.history.version = version.wrapping_add(1);
        drop(rt);
        self.changed();
        Ok(())
    }
    pub async fn unlock_history(&self, password: String) -> Result<(), String> {
        let _control = self.history_control.lock().await;
        if password.chars().count() > 256 { return Err("密码长度超过限制".into()); }
        let (hash, version) = {
            let rt = self.runtime.lock().await;
            if rt.history.retry_after.is_some_and(|at| Instant::now() < at) {
                return Err("尝试过于频繁，请稍后重试".into());
            }
            (rt.history.hash.clone(), rt.history.version)
        };
        let Some(hash) = hash else { return Ok(()); };
        let valid = tokio::task::spawn_blocking(move || {
            PasswordHash::new(&hash).ok().is_some_and(|parsed| {
                Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok()
            })
        }).await.map_err(|e| e.to_string())?;
        let mut rt = self.runtime.lock().await;
        if rt.history.version != version || rt.presence.locked
            || crate::platform::native::snapshot()["locked"].as_bool().unwrap_or(true) {
            return Err("系统状态已改变，请重新解锁".into());
        }
        if !valid {
            rt.history.failures += 1;
            if rt.history.failures >= 5 {
                rt.history.retry_after = Some(Instant::now() + Duration::from_secs(30));
                rt.history.failures = 0;
            }
            return Err("密码不正确".into());
        }
        rt.history.locked = false;
        rt.history.failures = 0;
        rt.history.retry_after = None;
        drop(rt);
        self.changed();
        Ok(())
    }
    pub async fn unlock_history_face(self: &Arc<Self>) -> Result<(), String> {
        let _control = self.history_control.lock().await;
        let version = self.runtime.lock().await.history.version;
        let result = self.verify("verify").await?;
        let mut rt = self.runtime.lock().await;
        if result["outcome"] != "owner" || result["applied"] != true
            || rt.presence.locked || rt.history.version != version
            || crate::platform::native::snapshot()["locked"].as_bool().unwrap_or(true) {
            return Err("未完成本人识别，请重试或使用密码".into());
        }
        rt.history.locked = false;
        drop(rt);
        self.changed();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unconfigured_history_never_requires_unlock() {
        let mut state = HistoryLock::new(None);
        state.lock();
        assert!(!state.locked);
        assert_eq!(state.status()["enabled"], false);
    }
    #[test]
    fn configured_history_starts_locked_and_never_serializes_the_hash() {
        let state = HistoryLock::new(Some("encoded-hash".into()));
        assert!(state.locked);
        assert!(!state.status().to_string().contains("encoded-hash"));
    }
}
