//! Cross-platform read-only RFC 5545 ICS calendar subscription parser and HTTPS fetcher.
//! Supports macOS and Windows equally (Google Calendar, Outlook/M365, Feishu, DingTalk, iCloud).
//! Never writes to calendars, never follows redirects, never sends Referer, streams with a hard
//! 4 MiB memory bound, and never logs the subscription URL.
use crate::platform::native::CalendarEvent;
use chrono::{
    DateTime, Datelike, Duration as ChronoDuration, FixedOffset, Local, NaiveDate, NaiveDateTime,
    TimeZone, Utc, Weekday,
};
use chrono_tz::Tz;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const MAX_ICS_BYTES: usize = 4 * 1024 * 1024;
const MAX_DURATION_SECS: i64 = 366 * 86_400;
const ICS_CACHE_TTL: Duration = Duration::from_secs(300);

#[derive(Clone)]
struct CachedIcs {
    key: String,
    fetched_at: Instant,
    body: String,
}

fn cache() -> &'static Mutex<Option<CachedIcs>> {
    static CACHE: OnceLock<Mutex<Option<CachedIcs>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

pub fn clear_cache() {
    if let Ok(mut guard) = cache().lock() {
        *guard = None;
    }
}

/// Extract only the non-sensitive host name (e.g. `calendar.google.com`) for UI display.
pub fn ics_host_label(raw: &str) -> Option<String> {
    let normalized = normalize_ics_url(raw).ok()?;
    if normalized.is_empty() {
        return None;
    }
    let parsed = reqwest::Url::parse(&normalized).ok()?;
    parsed.host_str().map(str::to_owned)
}

/// Normalize and validate a read-only ICS subscription URL.
/// Empty string disables ICS subscription. `webcal://` is normalized to `https://`.
pub fn normalize_ics_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 2048 || trimmed.chars().any(char::is_control) {
        return Err("日历订阅链接无效或过长".into());
    }
    let normalized = if let Some(rest) = trimmed
        .strip_prefix("webcal://")
        .or_else(|| trimmed.strip_prefix("WEBCAL://"))
    {
        format!("https://{rest}")
    } else if let Some(rest) = trimmed
        .strip_prefix("webcals://")
        .or_else(|| trimmed.strip_prefix("WEBCALS://"))
    {
        format!("https://{rest}")
    } else {
        trimmed.to_owned()
    };
    let parsed = reqwest::Url::parse(&normalized).map_err(|_| "日历订阅链接格式无效")?;
    let host = parsed.host_str().unwrap_or("");
    let local_http = parsed.scheme() == "http" && matches!(host, "localhost" | "127.0.0.1" | "::1");
    if parsed.scheme() != "https" && !local_http {
        return Err("日历订阅链接仅支持 https:// 或 webcal://".into());
    }
    if host.is_empty() {
        return Err("日历订阅链接缺少主机地址".into());
    }
    Ok(normalized)
}

pub async fn fetch_today_events(raw_url: &str) -> Result<Vec<CalendarEvent>, String> {
    let url = normalize_ics_url(raw_url)?;
    if url.is_empty() {
        return Ok(Vec::new());
    }
    let key = crate::storage::db::token_hash(&url);
    let cached_body = cache().lock().ok().and_then(|guard| {
        guard
            .as_ref()
            .filter(|entry| entry.key == key && entry.fetched_at.elapsed() < ICS_CACHE_TTL)
            .map(|entry| entry.body.clone())
    });

    let body = match cached_body {
        Some(body) => body,
        None => {
            // Never follow redirects or send Referer so private ICS path/query tokens
            // can never leak to third-party hosts or internal endpoints.
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .redirect(reqwest::redirect::Policy::none())
                .referer(false)
                .user_agent("ORIS-Desktop/1.0")
                .build()
                .map_err(|_| "无法初始化日历订阅客户端")?;
            let mut response = client
                .get(&url)
                .send()
                .await
                .map_err(|_| "无法连接日历订阅服务，请检查网络或链接")?;
            if response.status().is_redirection() {
                return Err("日历订阅链接发生重定向，请填写最终的直连 https:// ICS 地址".into());
            }
            if !response.status().is_success() {
                return Err(format!("日历订阅返回状态码 {}", response.status().as_u16()));
            }
            if response
                .content_length()
                .is_some_and(|len| len > MAX_ICS_BYTES as u64)
            {
                return Err("日历订阅文件超过 4MB 上限".into());
            }
            // Stream chunk-by-chunk so a missing Content-Length can never allocate unbounded memory.
            let mut buf = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|_| "读取日历订阅内容失败")?
            {
                if buf.len().saturating_add(chunk.len()) > MAX_ICS_BYTES {
                    return Err("日历订阅文件超过 4MB 上限".into());
                }
                buf.extend_from_slice(&chunk);
            }
            let text = String::from_utf8_lossy(&buf).into_owned();
            if let Ok(mut guard) = cache().lock() {
                *guard = Some(CachedIcs {
                    key,
                    fetched_at: Instant::now(),
                    body: text.clone(),
                });
            }
            text
        }
    };

    let now_local = Local::now();
    Ok(parse_ics_today(
        &body,
        now_local.date_naive(),
        *now_local.offset(),
        now_local.timestamp_millis(),
    ))
}

fn unfold_lines(ics: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in ics.lines() {
        let line = raw.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(prev) = lines.last_mut() {
                prev.push_str(rest);
                continue;
            }
        }
        lines.push(line.to_owned());
    }
    lines
}

fn unescape_ics_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push(' '),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_owned()
}

fn resolve_tz(tzid: &str) -> Option<Tz> {
    let cleaned = tzid.trim().trim_matches('"');
    if let Ok(tz) = cleaned.parse::<Tz>() {
        return Some(tz);
    }
    // Common Windows TZID names emitted by Outlook / Microsoft 365 ICS feeds.
    let mapped = match cleaned {
        "China Standard Time" | "Taipei Standard Time" | "Singapore Standard Time" => {
            "Asia/Shanghai"
        }
        "Tokyo Standard Time" => "Asia/Tokyo",
        "Korea Standard Time" => "Asia/Seoul",
        "Pacific Standard Time" => "America/Los_Angeles",
        "Mountain Standard Time" => "America/Denver",
        "Central Standard Time" => "America/Chicago",
        "Eastern Standard Time" => "America/New_York",
        "GMT Standard Time" | "Greenwich Standard Time" => "Europe/London",
        "W. Europe Standard Time" | "Central Europe Standard Time" => "Europe/Berlin",
        "UTC" | "Coordinated Universal Time" => "UTC",
        _ => return None,
    };
    mapped.parse::<Tz>().ok()
}

#[derive(Clone, Copy)]
enum TimeOrigin {
    Utc,
    Iana(Tz),
    Floating,
}

#[derive(Clone, Copy)]
enum ParsedTime {
    AllDay(NaiveDate),
    Instant {
        utc: DateTime<Utc>,
        origin: TimeOrigin,
        naive: NaiveDateTime,
    },
}

impl ParsedTime {
    fn origin_date(&self, local_offset: FixedOffset) -> NaiveDate {
        match *self {
            ParsedTime::AllDay(d) => d,
            ParsedTime::Instant { utc, origin, naive } => match origin {
                TimeOrigin::Iana(_) | TimeOrigin::Floating => naive.date(),
                TimeOrigin::Utc => utc.with_timezone(&local_offset).date_naive(),
            },
        }
    }

    fn project_date(&self, date: NaiveDate, local_offset: FixedOffset) -> Option<DateTime<Utc>> {
        match *self {
            ParsedTime::AllDay(_) => None,
            ParsedTime::Instant { origin, naive, .. } => {
                let target_naive = date.and_time(naive.time());
                match origin {
                    TimeOrigin::Iana(tz) => tz
                        .from_local_datetime(&target_naive)
                        .earliest()
                        .map(|dt| dt.with_timezone(&Utc)),
                    TimeOrigin::Utc => Some(Utc.from_utc_datetime(&target_naive)),
                    TimeOrigin::Floating => local_offset
                        .from_local_datetime(&target_naive)
                        .earliest()
                        .map(|dt| dt.with_timezone(&Utc)),
                }
            }
        }
    }
}

fn parse_ics_time(params: &str, value: &str, local_offset: FixedOffset) -> Option<ParsedTime> {
    let val = value.trim();
    let upper_params = params.to_ascii_uppercase();
    if upper_params.contains("VALUE=DATE") && !upper_params.contains("VALUE=DATE-TIME")
        || (val.len() == 8 && val.chars().all(|c| c.is_ascii_digit()))
    {
        let date = NaiveDate::parse_from_str(val.get(..8)?, "%Y%m%d").ok()?;
        return Some(ParsedTime::AllDay(date));
    }

    if let Some(utc_str) = val.strip_suffix('Z') {
        let naive = NaiveDateTime::parse_from_str(utc_str, "%Y%m%dT%H%M%S").ok()?;
        return Some(ParsedTime::Instant {
            utc: Utc.from_utc_datetime(&naive),
            origin: TimeOrigin::Utc,
            naive,
        });
    }

    let naive = NaiveDateTime::parse_from_str(val, "%Y%m%dT%H%M%S").ok()?;
    for part in params.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            if k.eq_ignore_ascii_case("TZID") {
                if let Some(tz) = resolve_tz(v) {
                    if let Some(dt) = tz.from_local_datetime(&naive).earliest() {
                        return Some(ParsedTime::Instant {
                            utc: dt.with_timezone(&Utc),
                            origin: TimeOrigin::Iana(tz),
                            naive,
                        });
                    }
                }
            }
        }
    }
    local_offset
        .from_local_datetime(&naive)
        .earliest()
        .map(|dt| ParsedTime::Instant {
            utc: dt.with_timezone(&Utc),
            origin: TimeOrigin::Floating,
            naive,
        })
}

fn parse_ics_duration(raw: &str) -> Option<ChronoDuration> {
    let trimmed = raw.trim();
    if trimmed.starts_with('-') {
        return None;
    }
    let body = trimmed.trim_start_matches('+').strip_prefix('P')?;
    let mut days = 0i64;
    let mut hours = 0i64;
    let mut mins = 0i64;
    let mut secs = 0i64;
    let mut in_time = false;
    let mut num: Option<i64> = None;
    for ch in body.chars() {
        match ch {
            'T' => {
                if in_time || num.is_some() {
                    return None;
                }
                in_time = true;
            }
            '0'..='9' => {
                let digit = (ch as u8 - b'0') as i64;
                num = Some(num.unwrap_or(0).checked_mul(10)?.checked_add(digit)?);
            }
            'W' if !in_time => {
                let n = num.take()?;
                days = days.checked_add(n.checked_mul(7)?)?;
            }
            'D' if !in_time => {
                let n = num.take()?;
                days = days.checked_add(n)?;
            }
            'H' if in_time => {
                let n = num.take()?;
                hours = hours.checked_add(n)?;
            }
            'M' if in_time => {
                let n = num.take()?;
                mins = mins.checked_add(n)?;
            }
            'S' if in_time => {
                let n = num.take()?;
                secs = secs.checked_add(n)?;
            }
            _ => return None,
        }
    }
    if num.is_some() {
        return None;
    }
    let total = days
        .checked_mul(86_400)?
        .checked_add(hours.checked_mul(3_600)?)?
        .checked_add(mins.checked_mul(60)?)?
        .checked_add(secs)?;
    if total <= 0 || total > MAX_DURATION_SECS {
        return None;
    }
    Some(ChronoDuration::seconds(total))
}

fn parse_weekday(code: &str) -> Option<Weekday> {
    let trimmed = code.trim().to_ascii_uppercase();
    // Strip optional numeric prefix like "1MO" or "-1FR" for basic weekday matching.
    let suffix = trimmed.trim_start_matches(|c: char| c == '+' || c == '-' || c.is_ascii_digit());
    match suffix {
        "MO" => Some(Weekday::Mon),
        "TU" => Some(Weekday::Tue),
        "WE" => Some(Weekday::Wed),
        "TH" => Some(Weekday::Thu),
        "FR" => Some(Weekday::Fri),
        "SA" => Some(Weekday::Sat),
        "SU" => Some(Weekday::Sun),
        _ => None,
    }
}

fn week_start_date(date: NaiveDate, wkst: Weekday) -> NaiveDate {
    let offset = (date.weekday().num_days_from_monday() as i64
        - wkst.num_days_from_monday() as i64)
        .rem_euclid(7);
    date - ChronoDuration::days(offset)
}

fn rrule_matches_date(
    rrule: &str,
    origin_date: NaiveDate,
    candidate: NaiveDate,
    local_offset: FixedOffset,
) -> bool {
    if candidate < origin_date {
        return false;
    }
    let mut parts: HashMap<String, String> = HashMap::new();
    for item in rrule.split(';') {
        if let Some((k, v)) = item.split_once('=') {
            parts.insert(k.trim().to_ascii_uppercase(), v.trim().to_owned());
        }
    }
    let Some(freq) = parts.get("FREQ").map(|s| s.to_ascii_uppercase()) else {
        return false;
    };
    let interval = parts
        .get("INTERVAL")
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|v| *v >= 1)
        .unwrap_or(1);

    if let Some(until_raw) = parts.get("UNTIL") {
        if let Some(until) = parse_ics_time("", until_raw, local_offset) {
            let until_date = match until {
                ParsedTime::AllDay(d) => d,
                ParsedTime::Instant { utc, .. } => utc.with_timezone(&local_offset).date_naive(),
            };
            if candidate > until_date {
                return false;
            }
        }
    }

    let days_diff = (candidate - origin_date).num_days();
    let count_limit = parts.get("COUNT").and_then(|s| s.parse::<i64>().ok());
    let bydays: Option<Vec<Weekday>> = parts
        .get("BYDAY")
        .map(|raw| raw.split(',').filter_map(parse_weekday).collect());
    let wkst = parts
        .get("WKST")
        .and_then(|s| parse_weekday(s))
        .unwrap_or(Weekday::Mon);

    match freq.as_str() {
        "DAILY" => {
            if days_diff % interval != 0 {
                return false;
            }
            if let Some(ref allowed) = bydays {
                if !allowed.is_empty() && !allowed.contains(&candidate.weekday()) {
                    return false;
                }
            }
            if let Some(count) = count_limit {
                if let Some(ref allowed) = bydays {
                    if !allowed.is_empty() && days_diff <= 3660 {
                        let mut seen = 0i64;
                        let mut step = 0i64;
                        while step <= days_diff {
                            let d = origin_date + ChronoDuration::days(step);
                            if allowed.contains(&d.weekday()) {
                                seen += 1;
                                if seen > count {
                                    return false;
                                }
                            }
                            step += interval;
                        }
                        return seen <= count;
                    }
                }
                if days_diff / interval >= count {
                    return false;
                }
            }
            true
        }
        "WEEKLY" => {
            let origin_week = week_start_date(origin_date, wkst);
            let candidate_week = week_start_date(candidate, wkst);
            let weeks_diff = (candidate_week - origin_week).num_days() / 7;
            if weeks_diff < 0 || weeks_diff % interval != 0 {
                return false;
            }
            let day_matched = match bydays {
                Some(ref allowed) if !allowed.is_empty() => allowed.contains(&candidate.weekday()),
                _ => candidate.weekday() == origin_date.weekday(),
            };
            if !day_matched {
                return false;
            }
            if let Some(count) = count_limit {
                let per_week = bydays
                    .as_ref()
                    .filter(|v| !v.is_empty())
                    .map(|v| v.len() as i64)
                    .unwrap_or(1);
                let approx_index = (weeks_diff / interval).saturating_mul(per_week);
                if approx_index >= count {
                    return false;
                }
            }
            true
        }
        "MONTHLY" => {
            let months_diff = (candidate.year() - origin_date.year()) as i64 * 12
                + (candidate.month() as i64 - origin_date.month() as i64);
            if months_diff < 0
                || months_diff % interval != 0
                || candidate.day() != origin_date.day()
            {
                return false;
            }
            if let Some(count) = count_limit {
                if months_diff / interval >= count {
                    return false;
                }
            }
            true
        }
        _ => false,
    }
}

struct RawEvent {
    uid: String,
    summary: String,
    status: String,
    transp: String,
    dtstart: Option<ParsedTime>,
    dtend: Option<ParsedTime>,
    duration: Option<ChronoDuration>,
    rrule: Option<String>,
    recurrence_id: Option<ParsedTime>,
    exdates: Vec<NaiveDate>,
}

/// Parse RFC 5545 ICS content and return today's non-cancelled events sorted by start time.
/// Properly handles RECURRENCE-ID overrides, DAILY/WEEKLY BYDAY, DST-aware TZID projection,
/// and cross-midnight recurring events.
pub fn parse_ics_today(
    ics: &str,
    today: NaiveDate,
    local_offset: FixedOffset,
    now_ms: i64,
) -> Vec<CalendarEvent> {
    let day_start = local_offset
        .from_local_datetime(&today.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0);
    let day_end = local_offset
        .from_local_datetime(&today.and_hms_opt(23, 59, 59).unwrap())
        .earliest()
        .map(|dt| dt.timestamp_millis() + 999)
        .unwrap_or(i64::MAX);

    let mut calendar_name = "ICS".to_owned();
    let mut raw_events: Vec<RawEvent> = Vec::new();
    let mut current: Option<RawEvent> = None;

    for line in unfold_lines(ics) {
        if line.eq_ignore_ascii_case("BEGIN:VEVENT") {
            current = Some(RawEvent {
                uid: String::new(),
                summary: String::new(),
                status: String::new(),
                transp: String::new(),
                dtstart: None,
                dtend: None,
                duration: None,
                rrule: None,
                recurrence_id: None,
                exdates: Vec::new(),
            });
            continue;
        }
        if line.eq_ignore_ascii_case("END:VEVENT") {
            if let Some(ev) = current.take() {
                raw_events.push(ev);
            }
            continue;
        }
        let Some((lhs, val)) = line.split_once(':') else {
            continue;
        };
        let (prop, params) = lhs.split_once(';').unwrap_or((lhs, ""));
        let Some(ev) = current.as_mut() else {
            if prop.eq_ignore_ascii_case("X-WR-CALNAME") && !val.trim().is_empty() {
                calendar_name = unescape_ics_text(val);
            }
            continue;
        };
        match prop.to_ascii_uppercase().as_str() {
            "UID" => ev.uid = val.trim().to_owned(),
            "SUMMARY" => ev.summary = unescape_ics_text(val),
            "STATUS" => ev.status = val.trim().to_owned(),
            "TRANSP" => ev.transp = val.trim().to_owned(),
            "DTSTART" => ev.dtstart = parse_ics_time(params, val, local_offset),
            "DTEND" => ev.dtend = parse_ics_time(params, val, local_offset),
            "DURATION" => ev.duration = parse_ics_duration(val),
            "RRULE" => ev.rrule = Some(val.trim().to_owned()),
            "RECURRENCE-ID" => ev.recurrence_id = parse_ics_time(params, val, local_offset),
            "EXDATE" => {
                for item in val.split(',') {
                    if let Some(parsed) = parse_ics_time(params, item, local_offset) {
                        ev.exdates.push(parsed.origin_date(local_offset));
                    }
                }
            }
            _ => {}
        }
    }

    // Pass 1: record all RECURRENCE-ID overrides (including CANCELLED overrides) per UID
    // so the master RRULE skips any rescheduled or individually cancelled instance.
    let mut overrides_by_uid: HashMap<String, HashSet<NaiveDate>> = HashMap::new();
    for ev in &raw_events {
        if !ev.uid.is_empty() {
            if let Some(rec) = ev.recurrence_id {
                let entry = overrides_by_uid.entry(ev.uid.clone()).or_default();
                entry.insert(rec.origin_date(local_offset));
                if let ParsedTime::Instant { utc, .. } = rec {
                    entry.insert(utc.with_timezone(&local_offset).date_naive());
                }
            }
        }
    }

    // Candidate dates in the event's own calendar: yesterday, today, tomorrow cover both
    // cross-midnight events and cross-timezone offset shifts cleanly.
    let candidate_dates: Vec<NaiveDate> = [today.pred_opt(), Some(today), today.succ_opt()]
        .into_iter()
        .flatten()
        .collect();

    let mut events = Vec::new();
    let mut seen_keys: HashSet<(String, i64, i64)> = HashSet::new();

    for ev in raw_events {
        if ev.status.eq_ignore_ascii_case("CANCELLED")
            || ev.transp.eq_ignore_ascii_case("TRANSPARENT")
        {
            continue;
        }
        let Some(start) = ev.dtstart else { continue };
        let title = if ev.summary.is_empty() {
            "日程".to_owned()
        } else {
            ev.summary.clone()
        };
        let is_master = ev.recurrence_id.is_none();
        let uid_overrides = if is_master && !ev.uid.is_empty() {
            overrides_by_uid.get(&ev.uid)
        } else {
            None
        };

        match start {
            ParsedTime::AllDay(start_date) => {
                let end_date = match ev.dtend {
                    Some(ParsedTime::AllDay(d)) if d > start_date => d,
                    _ => start_date.succ_opt().unwrap_or(start_date),
                };
                let suppressed = ev.exdates.contains(&today)
                    || uid_overrides.is_some_and(|set| set.contains(&today));
                let spans_today = today >= start_date && today < end_date;
                let recurs_today = !spans_today
                    && ev.rrule.as_deref().is_some_and(|rule| {
                        rrule_matches_date(rule, start_date, today, local_offset)
                    });
                if !suppressed && (spans_today || recurs_today) {
                    let id = if ev.uid.is_empty() {
                        format!("ics:{day_start}:{title}")
                    } else {
                        ev.uid.clone()
                    };
                    if seen_keys.insert((id.clone(), day_start, day_end)) {
                        events.push(CalendarEvent {
                            id,
                            title,
                            start_ms: day_start,
                            end_ms: day_end,
                            all_day: true,
                            in_progress: false,
                            calendar: calendar_name.clone(),
                        });
                    }
                }
            }
            ParsedTime::Instant { utc: start_utc, .. } => {
                let event_dur = match ev.dtend {
                    Some(ParsedTime::Instant { utc: end_utc, .. }) if end_utc > start_utc => {
                        let d = end_utc - start_utc;
                        if d.num_seconds() <= MAX_DURATION_SECS {
                            d
                        } else {
                            ChronoDuration::minutes(30)
                        }
                    }
                    _ => ev.duration.unwrap_or_else(|| ChronoDuration::minutes(30)),
                };
                let origin_date = start.origin_date(local_offset);
                let mut instances: Vec<(DateTime<Utc>, DateTime<Utc>)> = Vec::new();

                if let Some(rule) = ev.rrule.as_deref() {
                    for cand in &candidate_dates {
                        if !rrule_matches_date(rule, origin_date, *cand, local_offset) {
                            continue;
                        }
                        if ev.exdates.contains(cand)
                            || uid_overrides.is_some_and(|set| set.contains(cand))
                        {
                            continue;
                        }
                        let Some(projected_start) = start.project_date(*cand, local_offset) else {
                            continue;
                        };
                        let projected_local_date =
                            projected_start.with_timezone(&local_offset).date_naive();
                        if uid_overrides.is_some_and(|set| set.contains(&projected_local_date)) {
                            continue;
                        }
                        instances.push((projected_start, projected_start + event_dur));
                    }
                } else {
                    let suppressed = ev.exdates.contains(&origin_date)
                        || uid_overrides.is_some_and(|set| set.contains(&origin_date));
                    if !suppressed {
                        instances.push((start_utc, start_utc + event_dur));
                    }
                }

                for (eff_start, eff_end) in instances {
                    let s_ms = eff_start.timestamp_millis();
                    let e_ms = eff_end.timestamp_millis();
                    if e_ms > day_start && s_ms <= day_end {
                        let id = if ev.uid.is_empty() {
                            format!("ics:{s_ms}:{title}")
                        } else {
                            ev.uid.clone()
                        };
                        if seen_keys.insert((id.clone(), s_ms, e_ms)) {
                            events.push(CalendarEvent {
                                id,
                                title: title.clone(),
                                start_ms: s_ms,
                                end_ms: e_ms,
                                all_day: false,
                                in_progress: s_ms <= now_ms && now_ms < e_ms,
                                calendar: calendar_name.clone(),
                            });
                        }
                    }
                }
            }
        }
    }

    events.sort_by_key(|e| (e.all_day, e.start_ms));
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_ics_url_accepts_https_webcal_and_rejects_unsafe_schemes() {
        assert_eq!(normalize_ics_url("").unwrap(), "");
        assert_eq!(
            normalize_ics_url("webcal://calendar.example.com/private/basic.ics").unwrap(),
            "https://calendar.example.com/private/basic.ics"
        );
        assert_eq!(
            ics_host_label("webcal://calendar.example.com/private/secret-token/basic.ics")
                .as_deref(),
            Some("calendar.example.com")
        );
        assert!(normalize_ics_url("http://127.0.0.1:8080/test.ics").is_ok());
        assert!(normalize_ics_url("file:///etc/passwd").is_err());
        assert!(normalize_ics_url("http://insecure.example.com/cal.ics").is_err());
    }

    #[test]
    fn parse_ics_duration_handles_malformed_and_overflowing_inputs_without_panic() {
        assert_eq!(
            parse_ics_duration("PT45M"),
            Some(ChronoDuration::minutes(45))
        );
        assert_eq!(
            parse_ics_duration("+P1DT2H"),
            Some(ChronoDuration::hours(26))
        );
        assert_eq!(parse_ics_duration("-PT30M"), None);
        assert_eq!(parse_ics_duration("P999999999999999999999999D"), None);
        assert_eq!(parse_ics_duration("P400D"), None);
        assert_eq!(parse_ics_duration("PT"), None);
    }

    #[test]
    fn parse_ics_today_handles_tzid_utc_unfolding_all_day_cancelled_and_weekly_rrule() {
        let ics = concat!(
            "BEGIN:VCALENDAR\r\n",
            "X-WR-CALNAME:Work Calendar\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:evt-1\r\n",
            "SUMMARY:Architecture\\, Review\r\n",
            "  & Planning\r\n",
            "DTSTART;TZID=Asia/Shanghai:20261203T100000\r\n",
            "DTEND;TZID=Asia/Shanghai:20261203T110000\r\n",
            "END:VEVENT\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:evt-2\r\n",
            "SUMMARY:Cancelled Sync\r\n",
            "STATUS:CANCELLED\r\n",
            "DTSTART:20261203T060000Z\r\n",
            "DTEND:20261203T070000Z\r\n",
            "END:VEVENT\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:evt-3\r\n",
            "SUMMARY:Weekly Standup\r\n",
            "DTSTART;TZID=China Standard Time:20261119T143000\r\n",
            "DTEND;TZID=China Standard Time:20261119T150000\r\n",
            "RRULE:FREQ=WEEKLY;BYDAY=TH\r\n",
            "END:VEVENT\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:evt-4\r\n",
            "SUMMARY:Company Holiday\r\n",
            "DTSTART;VALUE=DATE:20261203\r\n",
            "DTEND;VALUE=DATE:20261204\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n",
        );

        let offset = FixedOffset::east_opt(8 * 3600).unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        let now = offset
            .from_local_datetime(&today.and_hms_opt(10, 15, 0).unwrap())
            .unwrap()
            .timestamp_millis();

        let parsed = parse_ics_today(ics, today, offset, now);
        assert_eq!(parsed.len(), 3, "parsed={parsed:?}");
        assert_eq!(parsed[0].title, "Architecture, Review & Planning");
        assert!(parsed[0].in_progress);
        assert!(!parsed[0].all_day);
        assert_eq!(parsed[0].calendar, "Work Calendar");

        assert_eq!(parsed[1].title, "Weekly Standup");
        assert!(!parsed[1].in_progress);
        assert!(!parsed[1].all_day);

        assert_eq!(parsed[2].title, "Company Holiday");
        assert!(parsed[2].all_day);
    }

    #[test]
    fn recurrence_id_overrides_weekday_daily_dst_and_cross_midnight_work_accurately() {
        let ics = concat!(
            "BEGIN:VCALENDAR\r\n",
            // 1. Master weekly 09:00 moved to 11:00 on 2026-12-03 via RECURRENCE-ID
            "BEGIN:VEVENT\r\n",
            "UID:resched-1\r\n",
            "SUMMARY:Daily Ops\r\n",
            "DTSTART;TZID=Asia/Shanghai:20261126T090000\r\n",
            "DTEND;TZID=Asia/Shanghai:20261126T093000\r\n",
            "RRULE:FREQ=WEEKLY;BYDAY=TH\r\n",
            "END:VEVENT\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:resched-1\r\n",
            "RECURRENCE-ID;TZID=Asia/Shanghai:20261203T090000\r\n",
            "SUMMARY:Daily Ops (Moved)\r\n",
            "DTSTART;TZID=Asia/Shanghai:20261203T110000\r\n",
            "DTEND;TZID=Asia/Shanghai:20261203T113000\r\n",
            "END:VEVENT\r\n",
            // 2. Weekday-only DAILY rule must NOT fire on Saturday
            "BEGIN:VEVENT\r\n",
            "UID:weekdays-1\r\n",
            "SUMMARY:Weekday Standup\r\n",
            "DTSTART;TZID=Asia/Shanghai:20261130T093000\r\n",
            "DTEND;TZID=Asia/Shanghai:20261130T100000\r\n",
            "RRULE:FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR\r\n",
            "END:VEVENT\r\n",
            // 3. New York 09:00 started in summer (EDT = UTC-4 -> 21:00 Shanghai),
            //    must project to 22:00 Shanghai in December (EST = UTC-5)!
            "BEGIN:VEVENT\r\n",
            "UID:ny-dst-1\r\n",
            "SUMMARY:NY Sync\r\n",
            "DTSTART;TZID=America/New_York:20260702T090000\r\n",
            "DTEND;TZID=America/New_York:20260702T093000\r\n",
            "RRULE:FREQ=WEEKLY;BYDAY=TH\r\n",
            "END:VEVENT\r\n",
            // 4. Recurring cross-midnight shift (23:30 - 01:00 next day)
            "BEGIN:VEVENT\r\n",
            "UID:night-shift-1\r\n",
            "SUMMARY:Night Release Window\r\n",
            "DTSTART;TZID=Asia/Shanghai:20261201T233000\r\n",
            "DURATION:PT1H30M\r\n",
            "RRULE:FREQ=DAILY\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n",
        );

        let shanghai = FixedOffset::east_opt(8 * 3600).unwrap();
        let thu = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        let now_thu = shanghai
            .from_local_datetime(&thu.and_hms_opt(0, 30, 0).unwrap())
            .unwrap()
            .timestamp_millis();
        let thu_events = parse_ics_today(ics, thu, shanghai, now_thu);

        // Rescheduled meeting appears ONCE at 11:00 (not twice at 09:00 + 11:00)
        let ops: Vec<_> = thu_events.iter().filter(|e| e.id == "resched-1").collect();
        assert_eq!(ops.len(), 1, "ops={ops:?}");
        assert_eq!(ops[0].title, "Daily Ops (Moved)");
        let ops_hour = shanghai
            .timestamp_millis_opt(ops[0].start_ms)
            .single()
            .unwrap()
            .format("%H:%M")
            .to_string();
        assert_eq!(ops_hour, "11:00");

        // NY 09:00 EST == 22:00 Shanghai (NOT 21:00!)
        let ny = thu_events.iter().find(|e| e.id == "ny-dst-1").unwrap();
        let ny_hour = shanghai
            .timestamp_millis_opt(ny.start_ms)
            .single()
            .unwrap()
            .format("%H:%M")
            .to_string();
        assert_eq!(ny_hour, "22:00");

        // Cross-midnight shift from Dec 2 23:30..Dec 3 01:00 is in_progress at Dec 3 00:30!
        let night_active = thu_events
            .iter()
            .any(|e| e.id == "night-shift-1" && e.in_progress);
        assert!(night_active, "expected cross-midnight event in_progress");

        // Saturday Dec 5: weekday-only DAILY;BYDAY=MO..FR must NOT appear!
        let sat = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        let now_sat = shanghai
            .from_local_datetime(&sat.and_hms_opt(9, 45, 0).unwrap())
            .unwrap()
            .timestamp_millis();
        let sat_events = parse_ics_today(ics, sat, shanghai, now_sat);
        assert!(
            !sat_events.iter().any(|e| e.id == "weekdays-1"),
            "weekday event appeared on Saturday: {sat_events:?}"
        );
    }
}
