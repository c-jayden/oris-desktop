//! Delivery gate pipeline (Chain of Responsibility / Policy Pattern).
//!
//! Gates are strictly partitioned into two tiers:
//! 1. **Hard safety gates** (`hard_safety_block_reason`): lock/sleep, system mute,
//!    zero speech volume, manual mute, temporary mute, and user pause. These are
//!    structurally impossible to bypass via VIP flags or manual grants.
//! 2. **Soft protection & presence gates** (`soft_delivery_block_reason`): manual
//!    mode, scheduled quiet hours (honoring `vip_bypass_quiet`), microphone/camera/
//!    calendar meeting guards, Focus mode, headphones-only guard, and presence.
//!
//! Adding a new protection guard only requires appending one pure rule function.
use super::*;

#[derive(Debug, Clone, Copy, Default)]
pub struct GateOptions {
    pub bypass_quiet: bool,
}

type GateRule = fn(&Settings, &Runtime, GateOptions) -> Option<String>;

const HARD_SAFETY_GATES: &[GateRule] = &[
    |_, rt, _| rt.presence.locked.then(|| "电脑已锁屏或休眠".into()),
    |settings, rt, _| {
        (rt.presence.output_muted || settings.speech.volume <= 0.0)
            .then(|| "系统或播报音量已静音，等待恢复声音".into())
    },
    |settings, rt, _| (rt.muted || settings.muted).then(|| "已静音，消息继续积累".into()),
    |settings, _, _| {
        config::temp_mute_active(settings, now_ms()).then(|| "已临时静音，消息继续积累".into())
    },
    |_, rt, _| rt.user_paused.then(|| "手动暂停".into()),
];

fn headphones_block_reason(settings: &Settings, rt: &Runtime) -> Option<String> {
    if !settings.require_headphones {
        return None;
    }
    if settings.output_device != "default" && !rt.presence.output_device_available {
        return Some("指定音频设备未连接，等待接入耳机后播报".into());
    }
    if rt.presence.output_builtin_speaker {
        return Some("当前为本机外放扬声器，等待接入耳机后播报".into());
    }
    if rt.presence.output_speaker_unknown {
        return Some("无法确认当前音频输出是否为耳机，等待接入耳机后播报".into());
    }
    None
}

const SOFT_DELIVERY_GATES: &[GateRule] = &[
    |settings, _, _| (!settings.presence_enabled).then(|| "自动播报未开启，可手动播放".into()),
    |settings, _, opts| {
        (!opts.bypass_quiet && config::quiet_now(settings)).then(|| "勿扰时段，消息继续积累".into())
    },
    |settings, rt, _| {
        (settings.pause_during_meetings && rt.presence.microphone_busy)
            .then(|| "麦克风正在使用，会议保护中".into())
    },
    |settings, rt, _| {
        (settings.pause_during_camera && rt.presence.camera_busy)
            .then(|| "摄像头正在被其他应用使用，会议保护中".into())
    },
    |settings, rt, _| {
        (settings.calendar_enabled && settings.calendar_meeting_guard && rt.presence.calendar_busy)
            .then(|| "日历日程进行中，会议保护中".into())
    },
    |settings, rt, _| {
        (settings.respect_system_focus && rt.presence.focus_active)
            .then(|| "系统专注模式已开启，消息继续积累".into())
    },
    |settings, rt, _| headphones_block_reason(settings, rt),
    |_, rt, _| (rt.presence.state != "present").then(|| rt.presence.reason.clone()),
];

fn run_chain(
    chain: &[GateRule],
    settings: &Settings,
    rt: &Runtime,
    opts: GateOptions,
) -> Option<String> {
    chain.iter().find_map(|rule| rule(settings, rt, opts))
}

/// Evaluate all automatic delivery gates (hard safety + soft protection).
pub fn automatic_block_reason(settings: &Settings, rt: &Runtime) -> Option<String> {
    automatic_block_reason_with_options(settings, rt, GateOptions::default())
}

pub fn automatic_block_reason_with_options(
    settings: &Settings,
    rt: &Runtime,
    opts: GateOptions,
) -> Option<String> {
    run_chain(HARD_SAFETY_GATES, settings, rt, opts)
        .or_else(|| run_chain(SOFT_DELIVERY_GATES, settings, rt, opts))
}

pub fn audio_muted(settings: &Settings, rt: &Runtime) -> bool {
    rt.muted
        || settings.muted
        || config::temp_mute_active(settings, now_ms())
        || rt.presence.output_muted
        || settings.speech.volume <= 0.0
}

/// Determine whether a queued job should be delivered as a non-activating pure-subtitle capsule.
/// Hard non-audio gates (lock, away, quiet hours, Focus, manual mode, user pause) are NEVER bypassed.
pub fn subtitle_fallback_notice(
    settings: &Settings,
    rt: &Runtime,
    billing_blocked: bool,
) -> Option<String> {
    if settings.caption_mode == "off"
        || rt.stopping
        || rt.presence.locked
        || rt.user_paused
        || !settings.presence_enabled
        || config::quiet_now(settings)
        || (settings.respect_system_focus && rt.presence.focus_active)
        || rt.presence.state != "present"
    {
        return None;
    }
    if billing_blocked {
        return Some("语音余额或额度不足，已切换为纯字幕显示".into());
    }
    if settings.caption_mode == "always" && audio_muted(settings, rt) {
        return Some("当前静音，已切换为纯字幕显示".into());
    }
    if settings.caption_mode == "when_muted_or_unavailable" {
        let audio_blocked = audio_muted(settings, rt)
            || (settings.pause_during_meetings && rt.presence.microphone_busy)
            || (settings.pause_during_camera && rt.presence.camera_busy)
            || (settings.calendar_enabled
                && settings.calendar_meeting_guard
                && rt.presence.calendar_busy)
            || headphones_block_reason(settings, rt).is_some();
        if audio_blocked {
            return Some("当前静音或处于防打扰保护，已切换为纯字幕显示".into());
        }
    }
    None
}

/// Shared backlog-bypass predicate used during queued job selection so immediate
/// subtitle fallback (when supported) and VIP quiet-hour overrides are never starved
/// behind general backlog accumulation.
pub fn job_bypasses_backlog(
    settings: &Settings,
    rt: &Runtime,
    job: &Job,
    source: &Source,
    captions_supported: bool,
) -> bool {
    if rt.manual_grant.as_deref() == Some(&job.id) {
        return true;
    }
    let billing_blocked = rt.tts_billing_blocked.is_some();
    if captions_supported
        && subtitle_fallback_notice(settings, rt, billing_blocked).is_some()
        && (billing_blocked || gate_for_source(settings, rt, job, source).is_some())
    {
        return true;
    }
    let vip_bypass = job.priority == "urgent"
        && source
            .config
            .get("vip_bypass_quiet")
            .and_then(serde_json::Value::as_bool)
            == Some(true);
    vip_bypass
        && automatic_block_reason(settings, rt).is_some()
        && gate_for_source(settings, rt, job, source).is_none()
}

/// Backlog-bypass predicate for `pending_summary` jobs (which do not have a finalized
/// `output_language` yet) so newly arriving VIP urgent messages and mute-subtitle messages
/// are summarized immediately instead of waiting behind backlog accumulation.
pub fn summary_bypasses_backlog(
    settings: &Settings,
    rt: &Runtime,
    job: &Job,
    source: &Source,
    captions_supported: bool,
) -> bool {
    if rt.manual_grant.as_deref() == Some(&job.id) {
        return true;
    }
    if rt.stopping {
        return false;
    }
    let billing_blocked = rt.tts_billing_blocked.is_some();
    if captions_supported && subtitle_fallback_notice(settings, rt, billing_blocked).is_some() {
        return true;
    }
    let vip_bypass = job.priority == "urgent"
        && source
            .config
            .get("vip_bypass_quiet")
            .and_then(serde_json::Value::as_bool)
            == Some(true);
    if !vip_bypass {
        return false;
    }
    let opts = GateOptions { bypass_quiet: true };
    automatic_block_reason(settings, rt).is_some()
        && automatic_block_reason_with_options(settings, rt, opts).is_none()
}

#[cfg(test)]
pub fn gate(settings: &Settings, rt: &Runtime, job: &Job, legacy_private: bool) -> Option<String> {
    gate_with_options(settings, rt, job, legacy_private, GateOptions::default())
}

pub fn gate_for_source(
    settings: &Settings,
    rt: &Runtime,
    job: &Job,
    source: &Source,
) -> Option<String> {
    let bypass_quiet = job.priority == "urgent"
        && source
            .config
            .get("vip_bypass_quiet")
            .and_then(serde_json::Value::as_bool)
            == Some(true);
    gate_with_options(settings, rt, job, false, GateOptions { bypass_quiet })
}

fn gate_with_options(
    settings: &Settings,
    rt: &Runtime,
    job: &Job,
    _legacy_private: bool,
    opts: GateOptions,
) -> Option<String> {
    if rt.stopping {
        return Some("后台正在停止".into());
    }
    if job.kind == "mail_review"
        && crate::domain::spoken::validate_length(&job.text, &settings.output_language, 3).is_err()
    {
        return Some("旧汇总过长，请重新检查范围并整理".into());
    }
    if job.requires_output_language()
        && (job.output_language != settings.output_language
            || matches!(job.summary_mode.as_deref(), Some("original" | "fallback")))
    {
        return Some("摘要语言或整理状态已改变，等待重新整理".into());
    }
    if let Some(hard) = run_chain(HARD_SAFETY_GATES, settings, rt, opts) {
        return Some(hard);
    }
    if rt.manual_grant.as_deref() == Some(&job.id) {
        return None;
    }
    if job.replay_of.is_some() {
        return Some("重播等待手动继续".into());
    }
    if rt.manual_batch_jobs.contains(&job.id) {
        return None;
    }
    run_chain(SOFT_DELIVERY_GATES, settings, rt, opts)
}
