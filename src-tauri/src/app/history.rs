// Optional local history protection. It never grants or blocks speech.
use super::core::Core;
use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use serde_json::{json, Value};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct HistoryLock {
    pub hash: Option<String>,
    pub locked: bool,
    pub version: u64,
    failures: u32,
    retry_after: Option<Instant>,
    grants: std::collections::HashMap<uuid::Uuid, (Instant, u64)>,
    local_shortcut_holder: Option<uuid::Uuid>,
}
impl HistoryLock {
    pub fn new(hash: Option<String>) -> Self {
        let hash = hash.filter(|v| !v.is_empty());
        Self {
            locked: hash.is_some(),
            hash,
            ..Self::default()
        }
    }
    pub fn lock(&mut self) {
        self.version = self.version.wrapping_add(1);
        self.locked = self.hash.is_some();
        self.grants.clear();
        self.local_shortcut_holder = None;
    }
    pub fn is_locked(&self) -> bool {
        self.is_locked_for(super::context::active_session_id(), Instant::now())
    }
    /// Used by session-less local desktop shortcuts (which have no active IPC session ID).
    /// Requires the holder session to still hold a valid non-expired grant AND is immediately
    /// revoked whenever ANY client explicitly triggers `lock_history()` or the holder disconnects.
    pub fn is_unlocked_for_local_shortcut(&self) -> bool {
        if self.hash.is_none() {
            return true;
        }
        let Some(holder) = self.local_shortcut_holder else {
            return false;
        };
        let now = Instant::now();
        self.grants
            .get(&holder)
            .is_some_and(|(expiry, version)| *expiry > now && *version == self.version)
    }
    fn is_locked_for(&self, connection: Option<uuid::Uuid>, now: Instant) -> bool {
        if self.hash.is_none() {
            return false;
        }
        match connection {
            None => true,
            Some(id) => !self
                .grants
                .get(&id)
                .is_some_and(|(expiry, version)| *expiry > now && *version == self.version),
        }
    }
    fn grant(&mut self) {
        if let Some(id) = super::context::active_session_id() {
            self.grants
                .retain(|_, (expiry, _)| *expiry > Instant::now());
            self.grants.insert(
                id,
                (Instant::now() + Duration::from_secs(15 * 60), self.version),
            );
            // Only the desktop GUI session owns the local replay shortcut grant; CLI/MCP
            // unlocks remain scoped strictly to their own IPC connection and never hijack
            // or revoke an active GUI shortcut grant when they disconnect.
            if super::context::active_session_is_gui() {
                self.local_shortcut_holder = Some(id);
            }
        }
    }
    pub fn revoke_connection(&mut self, id: uuid::Uuid) {
        self.grants.remove(&id);
        if self.local_shortcut_holder == Some(id) {
            self.local_shortcut_holder = None;
        }
    }
    pub fn revoke_local_shortcut(&mut self) {
        self.local_shortcut_holder = None;
    }
    pub fn status(&self) -> Value {
        json!({"enabled": self.hash.is_some(), "locked": self.is_locked()})
    }
}

impl Core {
    pub async fn require_history_unlocked(&self) -> Result<(), String> {
        if !super::context::request_active() || self.runtime.lock().await.history.is_locked() {
            Err("请先解锁历史消息".into())
        } else {
            Ok(())
        }
    }
    pub async fn lock_history(&self) {
        let mut rt = self.runtime.lock().await;
        if let Some(id) = super::context::active_session_id() {
            rt.history.revoke_connection(id);
            if super::context::active_session_is_gui() {
                rt.history.revoke_local_shortcut();
            }
        } else {
            rt.history.lock();
        }
        drop(rt);
        self.changed();
    }
    pub async fn configure_history_password(&self, password: String) -> Result<(), String> {
        let _control = self.history_control.lock().await;
        self.require_history_unlocked().await?;
        if !password.is_empty() && !(8..=256).contains(&password.chars().count()) {
            return Err("密码须为 8–256 个字符，留空可移除密码".into());
        }
        let version = self.runtime.lock().await.history.version;
        let encoded = if password.is_empty() {
            None
        } else {
            Some(
                tokio::task::spawn_blocking(move || {
                    let salt = SaltString::generate(&mut OsRng);
                    Argon2::default()
                        .hash_password(password.as_bytes(), &salt)
                        .map(|hash| hash.to_string())
                        .map_err(|_| "无法保存密码".to_string())
                })
                .await
                .map_err(|e| e.to_string())??,
            )
        };
        let mut rt = self.runtime.lock().await;
        if !super::context::request_active()
            || rt.history.is_locked()
            || rt.history.version != version
        {
            return Err("客户端已重新锁定，请解锁后再修改密码".into());
        }
        self.db
            .set_meta("history_password_hash", encoded.as_deref().unwrap_or(""))
            .await?;
        rt.history = HistoryLock::new(encoded);
        rt.history.version = version.wrapping_add(1);
        rt.history.grant();
        drop(rt);
        self.changed();
        Ok(())
    }
    pub async fn unlock_history(&self, password: String) -> Result<(), String> {
        let _control = self.history_control.lock().await;
        if password.chars().count() > 256 {
            return Err("密码长度超过限制".into());
        }
        let (hash, version) = {
            let rt = self.runtime.lock().await;
            if rt.history.retry_after.is_some_and(|at| Instant::now() < at) {
                return Err("尝试过于频繁，请稍后重试".into());
            }
            (rt.history.hash.clone(), rt.history.version)
        };
        let Some(hash) = hash else {
            return Ok(());
        };
        let valid = tokio::task::spawn_blocking(move || {
            PasswordHash::new(&hash).ok().is_some_and(|parsed| {
                Argon2::default()
                    .verify_password(password.as_bytes(), &parsed)
                    .is_ok()
            })
        })
        .await
        .map_err(|e| e.to_string())?;
        let mut rt = self.runtime.lock().await;
        if !super::context::request_active()
            || rt.history.version != version
            || rt.presence.locked
            || crate::platform::native::snapshot()["locked"]
                .as_bool()
                .unwrap_or(true)
        {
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
        rt.history.grant();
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
        if !super::context::request_active()
            || result["outcome"] != "owner"
            || result["applied"] != true
            || rt.presence.locked
            || rt.history.version != version
            || crate::platform::native::snapshot()["locked"]
                .as_bool()
                .unwrap_or(true)
        {
            return Err("未完成本人识别，请重试或使用密码".into());
        }
        rt.history.grant();
        drop(rt);
        self.changed();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn test_call(id: uuid::Uuid) -> super::super::context::Call {
        super::super::context::Call {
            session: super::super::context::Session::new(
                id,
                Arc::new(std::sync::atomic::AtomicBool::new(true)),
            ),
            expected_settings_revision: None,
            operation_id: None,
            expected_configuration: None,
        }
    }
    #[tokio::test]
    async fn grants_are_connection_bound_expire_and_revoke_on_system_change() {
        let first = uuid::Uuid::new_v4();
        let second = uuid::Uuid::new_v4();
        let mut state = HistoryLock::new(Some("fixture-hash".into()));
        super::super::context::CALL
            .scope(test_call(first), async {
                state.grant();
            })
            .await;
        assert!(!state.is_locked_for(Some(first), Instant::now()));
        assert!(state.is_locked_for(Some(second), Instant::now()));
        assert!(state.is_locked_for(None, Instant::now()));
        assert!(state.is_locked_for(Some(first), Instant::now() + Duration::from_secs(901)));
        state.revoke_connection(first);
        assert!(state.is_locked_for(Some(first), Instant::now()));
        super::super::context::CALL
            .scope(test_call(second), async {
                state.grant();
            })
            .await;
        state.lock();
        assert!(state.is_locked_for(Some(second), Instant::now()));
    }
    #[tokio::test]
    async fn disconnect_revokes_inflight_access_and_missing_context_cannot_unlock() {
        let mut state = HistoryLock::new(Some("fixture-hash".into()));
        state.grant();
        assert!(state.grants.is_empty());
        assert!(state.is_locked());
        let call = test_call(uuid::Uuid::new_v4());
        let session = call.session.clone();
        super::super::context::CALL
            .scope(call, async {
                state.grant();
                assert!(!state.is_locked());
                session.close();
                assert!(state.is_locked());
                assert!(!super::super::context::request_active());
                state.grant();
                assert_eq!(state.grants.len(), 1);
            })
            .await;
        assert!(state.is_locked());
    }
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
