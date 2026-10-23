//! Camera verification and native interaction observations.
use super::*;

impl Core {
    pub fn request_interaction_verification(self: &Arc<Self>) {
        self.presence_changed.notify_waiters();
    }
    // A fresh camera observation supplements idle input; it is not a speech grant.
    pub async fn verify(self: &Arc<Self>, action: &str) -> Result<Value, String> {
        self.verify_inner(action, false).await
    }
    pub async fn verify_automatic(self: &Arc<Self>) -> Result<Value, String> {
        self.verify_inner("verify", true).await
    }
    pub async fn set_window_focused(self: &Arc<Self>, focused: bool) {
        let mut rt = self.runtime.lock().await;
        rt.window_focused = focused;
        let useful = focused || (!rt.muted && !rt.user_paused && rt.camera.has_work);
        if !useful {
            rt.camera.auto_allowed = false;
            if rt.cancel_automatic_camera() {
                let _ = crate::platform::camera::stop_preview(None);
            }
        }
        drop(rt);
        self.presence_changed.notify_waiters();
    }
    async fn verify_inner(
        self: &Arc<Self>,
        action: &str,
        automatic: bool,
    ) -> Result<Value, String> {
        if matches!(action, "enroll" | "enroll_add") {
            self.require_history_unlocked().await?;
        }
        let started = Instant::now();
        let before = native::snapshot();
        if before["locked"].as_bool().unwrap_or(true) {
            return Err("请先解锁电脑".into());
        }
        let initial_idle = before["idle_seconds"].as_f64().unwrap_or(f64::INFINITY);
        let (generation, input_generation, camera_epoch, permit) = {
            let mut rt = self.runtime.lock().await;
            if rt.presence.locked {
                return Err("请先解锁电脑".into());
            }
            let (epoch, permit) = rt.begin_camera(automatic)?;
            (rt.generation, rt.input_generation, epoch, permit)
        };
        self.changed();
        let settings = self.settings.read().await.clone();
        let resources = self.resources.clone();
        let device_id = settings.camera_device_id.clone();
        let action = action.to_string();
        let capture_permit = permit.clone();
        let result = tokio::task::spawn_blocking(move || {
            if !capture_permit.load(Ordering::SeqCst) {
                return Err("自动核验已取消".into());
            }
            native::verify_identity(&action, &resources, &device_id)
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
        // The sampler may not have observed input in the last second yet.
        let after = native::snapshot();
        let input_during_check = input_clock_advanced(
            initial_idle,
            after["idle_seconds"].as_f64(),
            started.elapsed(),
        );
        let mut rt = self.runtime.lock().await;
        let owned = rt.owns_camera(camera_epoch, &permit);
        if owned {
            rt.camera.checking = false;
            rt.camera.automatic = false;
            rt.camera.permit = None;
        }
        let applied = owned
            && (!automatic || rt.camera.auto_allowed)
            && generation == rt.generation
            && input_generation == rt.input_generation
            && !rt.presence.locked
            && !after["locked"].as_bool().unwrap_or(true)
            && !input_during_check;
        let owner = result
            .as_ref()
            .is_ok_and(|face| matches!(face.outcome.as_str(), "owner" | "enrolled" | "updated"));
        if applied {
            if let Ok(face) = &result {
                rt.presence.enrolled = face.enrolled;
                rt.presence.identity_samples = face.profile_count;
                rt.presence.last_verification_ms = Some(face.elapsed_ms);
            }
        }
        let mut returned = false;
        let mut became_away = false;
        let away_since = rt.away_since;
        if applied {
            rt.identity_checked_at = Some(Instant::now());
            rt.camera.observation = Some((Instant::now(), owner));
            rt.presence.identity_valid = owner;
            rt.presence.identity_expires_at = None;
            if owner {
                rt.presence.last_verified_at = Some(now_ms());
            }
            if rt.presence.idle_seconds >= settings.idle_seconds as f64 {
                if owner {
                    returned = rt.presence.state != "present";
                    rt.presence.state = "present".into();
                    rt.presence_basis = "camera".into();
                    rt.presence.reason = "摄像头确认你仍在电脑前".into();
                    if returned {
                        rt.returned(now_ms());
                    }
                } else {
                    became_away = rt.presence.state != "away";
                    let reason = result
                        .as_ref()
                        .map(|f| f.detail.as_str())
                        .unwrap_or("摄像头暂不可用，等待键鼠活动");
                    invalidate(&mut rt, "away", reason);
                    rt.history.lock();
                }
            }
        }
        drop(rt);
        if became_away {
            self.player.stop_now();
            self.requeue_active("等待你回来后继续播报").await?;
            self.db.begin_backlog().await?;
        }
        self.changed();
        if returned {
            self.fire(
                "presence.returned",
                None,
                json!({"at":now_ms(),"away_since":away_since}),
            )
            .await;
        }
        result.map(|face| {
            let mut value = serde_json::to_value(face).unwrap_or(Value::Null);
            value["applied"] = json!(applied);
            value
        })
    }
    // Handle user actions such as play, skip, retry, and mark as handled.
}
// A new input resets the native idle timer. Compare snapshots so a fast camera
// result cannot beat the once-per-second presence sampler.
pub(crate) fn input_clock_advanced(
    initial_idle: f64,
    final_idle: Option<f64>,
    elapsed: Duration,
) -> bool {
    match final_idle {
        Some(idle)
            if initial_idle.is_finite()
                && initial_idle >= 0.0
                && idle.is_finite()
                && idle >= 0.0 =>
        {
            idle + 0.1 < initial_idle + elapsed.as_secs_f64()
        }
        _ => true,
    }
}
