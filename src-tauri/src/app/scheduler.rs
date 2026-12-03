// Start the Service workers; collection, AI preparation and audio delivery run independently.
mod calendar;
mod classification;
mod delivery;
#[path = "scheduler/mail.rs"]
mod mail_worker;
#[path = "scheduler/notifications.rs"]
mod notification_worker;
mod presence;
mod summary;
mod translation;
use delivery::delivery_loop;
#[cfg(test)]
use delivery::speech_with_welcome;
use mail_worker::mail_manager;
use notification_worker::notification_loop;
use presence::presence_loop;
#[cfg(test)]
use presence::{
    camera_context_useful, camera_probe_due, camera_work_eligible, main_window_focused,
};
use summary::summary_loop;
use translation::translation_loop;

// Background loops decide when to collect messages, summarize them, and speak.
use crate::{
    app::core::{gate, invalidate, Core},
    domain::model::*,
    integrations::{mail, services},
    platform::{native, notifications},
};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};

// Start independent workers; they still use the same Core and database.
pub struct Workers {
    handles: Vec<tokio::task::JoinHandle<()>>,
}
impl Workers {
    pub fn push(&mut self, handle: tokio::task::JoinHandle<()>) {
        self.handles.push(handle);
    }
    pub fn abort(&mut self) {
        for handle in self.handles.drain(..) {
            handle.abort();
        }
    }
}
impl Drop for Workers {
    fn drop(&mut self) {
        self.abort();
    }
}
pub fn start(core: Arc<Core>) -> Workers {
    let mut workers = Workers {
        handles: Vec::new(),
    };
    workers.push(core.spawn_background(presence_loop(core.clone())));
    workers.push(core.spawn_background(calendar::calendar_loop(core.clone())));
    workers.push(core.spawn_background(delivery_loop(core.clone())));
    workers.push(core.spawn_background(summary_loop(core.clone())));
    workers.push(core.spawn_background(translation_loop(core.clone())));
    workers.push(core.spawn_background(notification_loop(core.clone())));
    workers.push(core.spawn_background(maintenance_loop(core.clone())));
    workers.push(core.spawn_background(super::live_sms::run(core.clone())));
    workers.push(core.spawn_background(super::automation::run(core.clone())));
    workers.push(core.spawn_background(mail_manager(core.clone())));
    workers
}

async fn update_wait(core: &Core, id: &str, reason: Option<String>) {
    let _ = core
        .db
        .edit_job(id, move |j| {
            if matches!(j.status.as_str(), "queued" | "paused" | "pending_summary") {
                j.wait_reason = reason;
            }
            Ok(())
        })
        .await;
}
async fn fail(core: &Core, id: &str, e: String) {
    let _ = core
        .db
        .edit_job(id, move |j| {
            if !j.terminal() {
                j.status = "failed".into();
                j.error = Some(e);
                j.wait_reason = None;
            }
            Ok(())
        })
        .await;
    core.changed();
}
// Finalize only the exact active attempt. Control cancellation is queued again,
// while a service/device failure remains visible for an explicit retry.
async fn fail_active(core: &Core, id: &str, generation: u64, error: String) -> Result<(), String> {
    let mut rt = core.runtime.lock().await;
    if rt.generation != generation || rt.playback.job_id.as_deref() != Some(id) {
        return Ok(());
    }
    let cancelled = rt.muted
        || rt.presence.locked
        || *core
            .mute_intent
            .lock()
            .unwrap_or_else(|error| error.into_inner())
        || native::snapshot()["locked"].as_bool().unwrap_or(true);
    core.player.stop_now();
    rt.generation = rt.generation.wrapping_add(1);
    rt.playback = Playback::default();
    rt.manual_grant = None;
    core.db
        .edit_job(id, move |job| {
            if !job.terminal() && !job.handled {
                job.status = if cancelled { "queued" } else { "failed" }.into();
                job.error = if cancelled { None } else { Some(error) };
                job.wait_reason = if cancelled {
                    Some("播放已中断，等待恢复".into())
                } else {
                    None
                };
            }
            Ok(())
        })
        .await?;
    drop(rt);
    if cancelled {
        core.db.begin_backlog().await?;
    }
    core.changed();
    Ok(())
}
// Apply configured history retention independently of collection and playback.
async fn maintenance_loop(core: Arc<Core>) {
    loop {
        let days = core.settings.read().await.retention_days;
        let _ = core.db.prune(days).await;
        tokio::time::sleep(Duration::from_secs(3600)).await;
    }
}

async fn checked_content_call(
    core: &Core,
    saved: &Settings,
    tag: Option<String>,
    prompt: String,
    input: Value,
) -> Result<Value, crate::domain::summary_retry::SummaryFailure> {
    if !summary_configuration_matches(core, saved, &tag).await {
        return Err(crate::domain::summary_retry::SummaryFailure::new(
            crate::domain::summary_retry::FailureKind::Configuration,
            "摘要服务或语言已改变，旧步骤已停止",
        ));
    }
    let value = services::content_json(&saved.summary, prompt, input).await?;
    if !summary_configuration_matches(core, saved, &tag).await {
        return Err(crate::domain::summary_retry::SummaryFailure::new(
            crate::domain::summary_retry::FailureKind::Configuration,
            "摘要服务或语言已改变，旧步骤已停止",
        ));
    }
    Ok(value)
}

#[cfg(test)]
#[path = "scheduler/presence_schedule_tests.rs"]
mod presence_schedule_tests;

#[cfg(test)]
#[path = "scheduler/camera_resource_tests.rs"]
mod camera_resource_tests;

#[cfg(test)]
#[path = "scheduler/camera_focus_regressions.rs"]
mod camera_focus_regressions;

async fn summary_configuration_matches(
    core: &Core,
    saved: &Settings,
    tag: &Option<String>,
) -> bool {
    let current = core.settings.read().await;
    let now = crate::storage::secrets::get_secret("summary")
        .ok()
        .flatten()
        .map(|s| crate::storage::db::token_hash(&s));
    current.summary.base_url == saved.summary.base_url
        && current.summary.model == saved.summary.model
        && current.summary.style == saved.summary.style
        && current.summary.context_tokens == saved.summary.context_tokens
        && current.output_language == saved.output_language
        && &now == tag
}
