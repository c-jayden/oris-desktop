//! Read-only calendar monitoring, pre-meeting reminders, and daily first-presence morning briefing.
use super::*;
use crate::platform::native::CalendarEvent;
use chrono::{Local, TimeZone};

#[derive(Default)]
struct IcsRetainedState {
    url_hash: String,
    events: Vec<CalendarEvent>,
}

pub(super) async fn calendar_loop(core: Arc<Core>) {
    let mut retained_ics = IcsRetainedState::default();
    loop {
        if core.is_stopping() {
            break;
        }
        if let Err(error) = calendar_tick(&core, &mut retained_ics).await {
            log::warn!(
                "CALENDAR_TICK_FAILED category={}",
                crate::app::diagnostics::category(&error)
            );
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(30)) => {},
            _ = core.refresh_changed.notified() => {},
        }
    }
}

/// Compute active-meeting status and the next upcoming non-all-day meeting.
pub(crate) fn evaluate_calendar_state(
    events: &[CalendarEvent],
    now: i64,
) -> (bool, Option<CalendarEvent>) {
    let busy = events
        .iter()
        .any(|event| !event.all_day && event.start_ms <= now && now < event.end_ms);
    let next = events
        .iter()
        .filter(|event| !event.all_day && event.start_ms > now)
        .min_by_key(|event| event.start_ms)
        .cloned();
    (busy, next)
}

/// Return non-all-day meetings starting within `(0, lead_minutes * 60_000]`.
pub(crate) fn due_pre_meeting_events(
    events: &[CalendarEvent],
    now: i64,
    lead_minutes: u32,
) -> Vec<CalendarEvent> {
    if lead_minutes == 0 {
        return Vec::new();
    }
    let window_ms = (lead_minutes as i64) * 60_000;
    events
        .iter()
        .filter(|event| {
            !event.all_day
                && event.start_ms > now
                && event.start_ms.saturating_sub(now) <= window_ms
        })
        .cloned()
        .collect()
}

fn format_clock(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|dt| dt.format("%H:%M").to_string())
        .unwrap_or_default()
}

/// Build a concise natural morning / first-presence greeting summarizing today's rhythm.
pub(crate) fn build_morning_briefing_text(
    language: &str,
    salutation: &str,
    upcoming_meetings: &[CalendarEvent],
    calendar_available: bool,
    pending_count: u64,
) -> String {
    let meeting_count = upcoming_meetings.len();
    let first = upcoming_meetings.first();
    if language == "en" {
        let mut parts = vec!["Good morning.".to_string()];
        if calendar_available {
            if let Some(first) = first {
                let clock = format_clock(first.start_ms);
                if meeting_count == 1 {
                    parts.push(format!(
                        "You have 1 upcoming meeting today: {} at {}.",
                        first.title, clock
                    ));
                } else {
                    parts.push(format!(
                        "You have {} upcoming meetings today, starting with {} at {}.",
                        meeting_count, first.title, clock
                    ));
                }
            } else {
                parts.push("Your calendar is clear for the rest of today.".into());
            }
        }
        if pending_count > 0 {
            parts.push(format!(
                "There {} {} pending {} waiting for you.",
                if pending_count == 1 { "is" } else { "are" },
                pending_count,
                if pending_count == 1 { "item" } else { "items" }
            ));
        } else if !calendar_available {
            parts.push("You have no unhandled messages right now.".into());
        }
        parts.join(" ")
    } else {
        let greeting = if salutation.trim().is_empty() {
            "早上好。".to_string()
        } else {
            format!("早上好，{}。", salutation.trim())
        };
        let mut parts = vec![greeting];
        if calendar_available {
            if let Some(first) = first {
                let clock = format_clock(first.start_ms);
                if meeting_count == 1 {
                    parts.push(format!(
                        "今天还有 1 场日程，{} 的「{}」。",
                        clock, first.title
                    ));
                } else {
                    parts.push(format!(
                        "今天还有 {} 场日程，下一场是 {} 的「{}」。",
                        meeting_count, clock, first.title
                    ));
                }
            } else {
                parts.push("今天接下来暂无日历日程安排。".into());
            }
        }
        if pending_count > 0 {
            parts.push(format!("当前还有 {} 条未处理消息。", pending_count));
        } else if !calendar_available {
            parts.push("当前没有未处理消息。".into());
        }
        parts.join("")
    }
}

pub(crate) fn pre_meeting_ttl_seconds(start_ms: i64, now: i64) -> u64 {
    ((start_ms - now) / 1000).clamp(30, 1800) as u64
}

pub(crate) fn build_pre_meeting_alert_text(language: &str, title: &str, start_ms: i64) -> String {
    let clock = format_clock(start_ms);
    if language == "en" {
        format!("Upcoming meeting: {title} starts at {clock}.")
    } else {
        format!("即将开会：「{title}」将于 {clock} 开始。")
    }
}

fn merge_unique_events(target: &mut Vec<CalendarEvent>, incoming: Vec<CalendarEvent>) {
    for ev in incoming {
        let duplicate = target.iter().any(|existing| {
            existing.title == ev.title
                && existing.start_ms == ev.start_ms
                && existing.end_ms == ev.end_ms
        });
        if !duplicate {
            target.push(ev);
        }
    }
    target.sort_by_key(|e| (e.all_day, e.start_ms));
}

pub(crate) fn active_retained_events(events: &[CalendarEvent], now: i64) -> Vec<CalendarEvent> {
    events.iter().filter(|e| e.end_ms > now).cloned().collect()
}

async fn calendar_tick(
    core: &Arc<Core>,
    retained_ics: &mut IcsRetainedState,
) -> Result<(), String> {
    let settings = core.settings.read().await.clone();
    let mut events = Vec::new();
    let mut calendar_available = false;
    let mut changed = false;

    if settings.calendar_enabled {
        let (native_status, mut fetched) = tokio::task::spawn_blocking(|| {
            let permission = native::calendar_permission();
            let list = if permission == "authorized" {
                native::calendar_today_events()
            } else {
                Vec::new()
            };
            (permission, list)
        })
        .await
        .map_err(|e| e.to_string())?;

        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let (ics_secret, ics_deleted_tombstone) = match core.db.files.as_ref() {
            Some(files) => {
                let env_val = files.env.get("ORIS_CALENDAR_ICS_URL");
                let file_val = files.env.file_value("ORIS_CALENDAR_ICS_URL");
                let deleted = env_val.as_deref().is_none_or(|v| v.trim().is_empty())
                    && file_val.as_deref().is_some_and(|v| v.trim().is_empty());
                (env_val, deleted)
            }
            None => (
                crate::storage::secrets::get_secret("calendar_ics")
                    .ok()
                    .flatten(),
                false,
            ),
        };
        #[cfg(not(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        )))]
        let (ics_secret, ics_deleted_tombstone) = (
            crate::storage::secrets::get_secret("calendar_ics")
                .ok()
                .flatten(),
            false,
        );
        let ics_url = ics_secret
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| {
                if ics_deleted_tombstone {
                    String::new()
                } else {
                    settings.calendar_ics_url.clone()
                }
            });
        let ics_configured = !ics_url.trim().is_empty();
        let ics_hash = if ics_configured {
            crate::storage::db::token_hash(ics_url.trim())
        } else {
            String::new()
        };
        if retained_ics.url_hash != ics_hash {
            retained_ics.url_hash = ics_hash;
            retained_ics.events.clear();
        }
        let now = now_ms();
        let ics_result = if ics_configured {
            Some(crate::integrations::calendar_ics::fetch_today_events(&ics_url).await)
        } else {
            None
        };

        let mut ics_ok = false;
        let mut ics_retained_active = false;
        if let Some(result) = ics_result {
            match result {
                Ok(ics_events) => {
                    ics_ok = true;
                    retained_ics.events = ics_events.clone();
                    merge_unique_events(&mut fetched, ics_events);
                }
                Err(err) => {
                    log::warn!("CALENDAR_ICS_FETCH_FAILED reason={err}");
                    // Retain previously fetched events until their real end_ms expires so a
                    // transient network drop never clears an ongoing meeting guard.
                    let still_valid = active_retained_events(&retained_ics.events, now);
                    retained_ics.events = still_valid.clone();
                    if !still_valid.is_empty() {
                        ics_retained_active = true;
                        merge_unique_events(&mut fetched, still_valid);
                    }
                }
            }
        }

        let status = if native_status == "authorized" || ics_ok {
            "authorized".to_owned()
        } else if ics_configured {
            "error".to_owned()
        } else if native_status == "unsupported" {
            "not_configured".to_owned()
        } else {
            native_status
        };

        let (busy, next) = evaluate_calendar_state(&fetched, now);
        {
            let mut rt = core.runtime.lock().await;
            let next_title = next.as_ref().map(|e| e.title.clone());
            let next_start = next.as_ref().map(|e| e.start_ms);
            if rt.presence.calendar_status != status
                || rt.presence.calendar_busy != busy
                || rt.presence.next_meeting_title != next_title
                || rt.presence.next_meeting_start_ms != next_start
            {
                rt.presence.calendar_status = status.clone();
                rt.presence.calendar_busy = busy;
                rt.presence.next_meeting_title = next_title;
                rt.presence.next_meeting_start_ms = next_start;
                changed = true;
            }
        }
        if status == "authorized" || ics_retained_active {
            calendar_available = true;
            for upcoming in
                due_pre_meeting_events(&fetched, now, settings.calendar_pre_meeting_minutes)
            {
                let key = format!("calendar_pre:{}:{}", upcoming.id, upcoming.start_ms);
                let ttl_seconds = pre_meeting_ttl_seconds(upcoming.start_ms, now);
                let text = build_pre_meeting_alert_text(
                    &settings.output_language,
                    &upcoming.title,
                    upcoming.start_ms,
                );
                if let Ok(source) = core.db.source("local-ui").await {
                    let _ = core
                        .ingest(
                            source,
                            Incoming {
                                title: format!("会前提醒 · {}", upcoming.title),
                                text,
                                priority: "urgent".into(),
                                ttl_seconds: Some(ttl_seconds),
                                ..Default::default()
                            },
                            "speak",
                            Some(key),
                        )
                        .await;
                }
            }
            events = fetched;
        }
    } else {
        let mut rt = core.runtime.lock().await;
        if rt.presence.calendar_status != "disabled"
            || rt.presence.calendar_busy
            || rt.presence.next_meeting_title.is_some()
        {
            rt.presence.calendar_status = "disabled".into();
            rt.presence.calendar_busy = false;
            rt.presence.next_meeting_title = None;
            rt.presence.next_meeting_start_ms = None;
            changed = true;
        }
    }

    // Once-per-day morning / first-presence rhythm briefing.
    if settings.morning_briefing_enabled {
        let today = Local::now().format("%Y-%m-%d").to_string();
        let already_spoken = core
            .db
            .meta("morning_briefing_day")
            .await
            .ok()
            .flatten()
            .as_deref()
            == Some(today.as_str());
        if !already_spoken {
            let eligible = {
                let rt = core.runtime.lock().await;
                crate::app::core::automatic_block_reason(&settings, &rt).is_none()
            };
            if eligible {
                let now = now_ms();
                let upcoming: Vec<CalendarEvent> = events
                    .into_iter()
                    .filter(|event| !event.all_day && event.start_ms > now)
                    .collect();
                let pending = core
                    .db
                    .message_counts()
                    .await
                    .map(|counts| counts.unspoken)
                    .unwrap_or(0);
                // Persist before enqueueing so a restart cannot double-greet on the same day.
                core.db.set_meta("morning_briefing_day", &today).await?;
                let text = build_morning_briefing_text(
                    &settings.output_language,
                    &settings.salutation,
                    &upcoming,
                    calendar_available,
                    pending,
                );
                if let Ok(source) = core.db.source("local-ui").await {
                    let _ = core
                        .ingest(
                            source,
                            Incoming {
                                title: if settings.output_language == "en" {
                                    "Daily Briefing".into()
                                } else {
                                    "今日开场简报".into()
                                },
                                text,
                                ttl_seconds: Some(3600),
                                ..Default::default()
                            },
                            "speak",
                            Some(format!("morning_briefing:{today}")),
                        )
                        .await;
                }
            }
        }
    }

    if changed {
        core.runtime_changed();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: &str, title: &str, start_ms: i64, end_ms: i64, all_day: bool) -> CalendarEvent {
        CalendarEvent {
            id: id.into(),
            title: title.into(),
            start_ms,
            end_ms,
            all_day,
            in_progress: false,
            calendar: "Work".into(),
        }
    }

    #[test]
    fn calendar_state_ignores_all_day_and_finds_active_and_next_meetings() {
        let now = 1_700_000_000_000i64;
        let events = vec![
            event("allday", "Holiday", now - 3_600_000, now + 3_600_000, true),
            event("soon", "Standup", now + 240_000, now + 1_800_000, false),
            event(
                "later",
                "Design Review",
                now + 3_600_000,
                now + 5_400_000,
                false,
            ),
        ];
        let (busy, next) = evaluate_calendar_state(&events, now);
        assert!(!busy);
        assert_eq!(next.unwrap().id, "soon");

        let due = due_pre_meeting_events(&events, now, 5);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].id, "soon");
        assert!(due_pre_meeting_events(&events, now, 0).is_empty());

        let active = vec![event("now", "1:1 Sync", now - 60_000, now + 600_000, false)];
        let (busy, _) = evaluate_calendar_state(&active, now);
        assert!(busy);

        // Offline retention keeps active/future events and drops already-finished ones.
        let mixed = vec![
            event("past", "Ended", now - 1_800_000, now - 60_000, false),
            event("now", "1:1 Sync", now - 60_000, now + 600_000, false),
        ];
        let retained = active_retained_events(&mixed, now);
        assert_eq!(retained.len(), 1);
        assert_eq!(retained[0].id, "now");
        assert!(evaluate_calendar_state(&retained, now).0);
    }

    #[test]
    fn morning_briefing_renders_natural_zh_and_en_summaries() {
        let now = 1_700_000_000_000i64;
        let meetings = vec![
            event("m1", "产品评审", now + 600_000, now + 3_600_000, false),
            event("m2", "架构对齐", now + 7_200_000, now + 10_800_000, false),
        ];
        let zh = build_morning_briefing_text("zh", "先生", &meetings, true, 3);
        assert!(zh.contains("早上好，先生"));
        assert!(zh.contains("2 场日程"));
        assert!(zh.contains("产品评审"));
        assert!(zh.contains("3 条未处理消息"));

        let en = build_morning_briefing_text("en", "Sir", &meetings, true, 1);
        assert!(en.contains("Good morning."));
        assert!(en.contains("2 upcoming meetings"));
        assert!(en.contains("1 pending item"));

        // When calendar is disabled or unauthorized, never claim the calendar is empty.
        let zh_no_cal = build_morning_briefing_text("zh", "先生", &[], false, 2);
        assert!(!zh_no_cal.contains("暂无日历日程"));
        assert!(zh_no_cal.contains("2 条未处理消息"));
        let en_no_cal = build_morning_briefing_text("en", "Sir", &[], false, 0);
        assert!(!en_no_cal.contains("calendar is clear"));
        assert!(en_no_cal.contains("no unhandled messages"));
        // Pre-meeting TTL expires at meeting start rather than 30 minutes later.
        assert_eq!(pre_meeting_ttl_seconds(now + 240_000, now), 240);
        assert_eq!(pre_meeting_ttl_seconds(now + 10_000, now), 30);

        // Pre-meeting alert text speaks absolute start clock time only (no stale relative countdown).
        let zh_pre = build_pre_meeting_alert_text("zh", "产品评审", now + 240_000);
        assert!(zh_pre.contains("产品评审"));
        assert!(!zh_pre.contains("分钟后"));
        let en_pre = build_pre_meeting_alert_text("en", "Standup", now + 240_000);
        assert!(en_pre.contains("Standup"));
        assert!(!en_pre.contains("in about"));
    }
}
