//! Cross-platform read-only RFC 5545 ICS calendar subscription parser and HTTPS fetcher.
//! Supports macOS and Windows equally (Google Calendar, Outlook/M365, Feishu, DingTalk, iCloud).
//! Never writes to calendars, never follows redirects, never sends Referer, streams with a hard
//! 4 MiB memory bound, and never logs the subscription URL.
use crate::platform::native::CalendarEvent;
use chrono::{
    DateTime, Datelike, Duration as ChronoDuration, FixedOffset, Local, NaiveDate, NaiveDateTime,
    TimeZone, Timelike, Utc, Weekday,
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
            validate_ics_document(&text)?;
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

/// Validate that the downloaded body is a well-formed RFC 5545 `VCALENDAR` container so
/// HTTP 200 HTML login/error pages can never masquerade as a valid empty calendar and clear
/// retained active meeting protection. Legitimate empty calendars (`BEGIN:VCALENDAR`..`END:VCALENDAR`
/// with zero `VEVENT`s) remain accepted.
pub fn validate_ics_document(ics: &str) -> Result<(), String> {
    let cleaned = ics.strip_prefix('\u{feff}').unwrap_or(ics);
    let mut saw_begin = false;
    let mut saw_end = false;
    for raw in cleaned.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if !saw_begin {
            if line.eq_ignore_ascii_case("BEGIN:VCALENDAR") {
                saw_begin = true;
            } else {
                return Err("日历订阅返回的不是有效的 ICS（VCALENDAR）内容".into());
            }
        } else if line.eq_ignore_ascii_case("END:VCALENDAR") {
            saw_end = true;
            break;
        }
    }
    if saw_begin && saw_end {
        Ok(())
    } else {
        Err("日历订阅返回了不完整的 ICS（VCALENDAR）内容".into())
    }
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
    fn origin_date(&self) -> NaiveDate {
        match *self {
            ParsedTime::AllDay(d) => d,
            // Keep UTC events in their UTC calendar date so `BYDAY` / `COUNT` and `project_date`
            // operate in the exact same time origin before local-day overlap filtering.
            ParsedTime::Instant { naive, .. } => naive.date(),
        }
    }

    fn project_date(&self, date: NaiveDate, local_offset: FixedOffset) -> Option<DateTime<Utc>> {
        match *self {
            ParsedTime::AllDay(_) => None,
            ParsedTime::Instant { naive, .. } => self.project_date_time(
                date,
                naive.hour(),
                naive.minute(),
                naive.second(),
                local_offset,
            ),
        }
    }

    fn project_date_time(
        &self,
        date: NaiveDate,
        hour: u32,
        minute: u32,
        second: u32,
        local_offset: FixedOffset,
    ) -> Option<DateTime<Utc>> {
        match *self {
            ParsedTime::AllDay(_) => None,
            ParsedTime::Instant { origin, .. } => {
                let target_naive = date.and_hms_opt(hour, minute, second)?;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ByDayRule {
    ordinal: Option<i32>,
    weekday: Weekday,
}

fn parse_weekday_only(code: &str) -> Option<Weekday> {
    match code.trim().to_ascii_uppercase().as_str() {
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

fn parse_byday_rule(code: &str) -> Option<ByDayRule> {
    let trimmed = code.trim().to_ascii_uppercase();
    if trimmed.len() < 2 {
        return None;
    }
    let split = trimmed.len() - 2;
    let weekday = parse_weekday_only(&trimmed[split..])?;
    let prefix = &trimmed[..split];
    let ordinal = if prefix.is_empty() {
        None
    } else {
        let ord = prefix.parse::<i32>().ok()?;
        if ord == 0 || !(-53..=53).contains(&ord) {
            return None;
        }
        Some(ord)
    };
    Some(ByDayRule { ordinal, weekday })
}

fn wkst_offset(day: Weekday, wkst: Weekday) -> i64 {
    (day.num_days_from_monday() as i64 - wkst.num_days_from_monday() as i64).rem_euclid(7)
}

fn week_start_date(date: NaiveDate, wkst: Weekday) -> NaiveDate {
    date - ChronoDuration::days(wkst_offset(date.weekday(), wkst))
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let (ny, nm) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    NaiveDate::from_ymd_opt(ny, nm, 1)
        .and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(30)
}

fn matches_monthly_byday(date: NaiveDate, rule: ByDayRule) -> bool {
    if date.weekday() != rule.weekday {
        return false;
    }
    match rule.ordinal {
        None => true,
        Some(ord) if ord > 0 => ((date.day() - 1) / 7) as i32 + 1 == ord,
        Some(ord) => {
            let dim = days_in_month(date.year(), date.month());
            let from_end = ((dim - date.day()) / 7) as i32 + 1;
            -from_end == ord
        }
    }
}

fn matches_monthly_day(
    date: NaiveDate,
    origin_day: u32,
    bydays: Option<&[ByDayRule]>,
    bymonthdays: Option<&[i32]>,
) -> bool {
    let has_bydays = bydays.is_some_and(|v| !v.is_empty());
    let has_bymonthdays = bymonthdays.is_some_and(|v| !v.is_empty());
    if has_bydays {
        let day_ok = bydays
            .unwrap_or_default()
            .iter()
            .any(|rule| matches_monthly_byday(date, *rule));
        if !day_ok {
            return false;
        }
    }
    if has_bymonthdays {
        let dim = days_in_month(date.year(), date.month()) as i32;
        let md_ok = bymonthdays.unwrap_or_default().iter().any(|&md| {
            if md > 0 {
                date.day() as i32 == md
            } else if md < 0 {
                dim + 1 + md == date.day() as i32
            } else {
                false
            }
        });
        if !md_ok {
            return false;
        }
    }
    if !has_bydays && !has_bymonthdays {
        return date.day() == origin_day;
    }
    true
}

fn filter_bysetpos<T: Copy>(items: &[T], bysetpos: Option<&[i32]>) -> Vec<T> {
    let Some(positions) = bysetpos.filter(|p| !p.is_empty()) else {
        return items.to_vec();
    };
    let len = items.len() as i32;
    let mut picked: Vec<usize> = Vec::new();
    for &pos in positions {
        let idx = if pos > 0 { pos - 1 } else { len + pos };
        if idx >= 0 && idx < len {
            let idx = idx as usize;
            if !picked.contains(&idx) {
                picked.push(idx);
            }
        }
    }
    picked.sort_unstable();
    picked.into_iter().map(|i| items[i]).collect()
}

fn monthly_candidate_dates(
    year: i32,
    month: u32,
    origin_day: u32,
    bydays: Option<&[ByDayRule]>,
    bymonthdays: Option<&[i32]>,
) -> Vec<NaiveDate> {
    let dim = days_in_month(year, month);
    let mut matched = Vec::new();
    for day in 1..=dim {
        if let Some(d) = NaiveDate::from_ymd_opt(year, month, day) {
            if matches_monthly_day(d, origin_day, bydays, bymonthdays) {
                matched.push(d);
            }
        }
    }
    matched
}

fn monthly_period_dates(
    year: i32,
    month: u32,
    origin_day: u32,
    bydays: Option<&[ByDayRule]>,
    bymonthdays: Option<&[i32]>,
    bysetpos: Option<&[i32]>,
) -> Vec<NaiveDate> {
    let matched = monthly_candidate_dates(year, month, origin_day, bydays, bymonthdays);
    filter_bysetpos(&matched, bysetpos)
}

fn parse_u32_set(parts: &HashMap<String, String>, key: &str, max: u32) -> Option<Vec<u32>> {
    let raw = parts.get(key)?;
    let mut vals: Vec<u32> = raw
        .split(',')
        .filter_map(|s| s.trim().parse::<u32>().ok())
        .filter(|&v| v <= max)
        .collect();
    if vals.is_empty() {
        return None;
    }
    vals.sort_unstable();
    vals.dedup();
    Some(vals)
}

fn expand_day_times(
    start_time: ParsedTime,
    date: NaiveDate,
    parts: &HashMap<String, String>,
    local_offset: FixedOffset,
) -> Vec<DateTime<Utc>> {
    let ParsedTime::Instant { naive, .. } = start_time else {
        return Vec::new();
    };
    let hours = parse_u32_set(parts, "BYHOUR", 23).unwrap_or_else(|| vec![naive.hour()]);
    let minutes = parse_u32_set(parts, "BYMINUTE", 59).unwrap_or_else(|| vec![naive.minute()]);
    let seconds = parse_u32_set(parts, "BYSECOND", 59).unwrap_or_else(|| vec![naive.second()]);
    let mut out = Vec::new();
    for h in hours {
        for &m in &minutes {
            for &s in &seconds {
                if let Some(dt) = start_time.project_date_time(date, h, m, s, local_offset) {
                    out.push(dt);
                    if out.len() >= 1440 {
                        return out;
                    }
                }
            }
        }
    }
    out
}

/// Expand all RFC 5545 RRULE instances falling on `candidate` (in the event's origin calendar),
/// expanding intra-day `BYHOUR`/`BYMINUTE`/`BYSECOND` BEFORE applying `BYSETPOS` per RFC 5545 §3.3.10.
fn expand_rrule_on_date(
    rrule: &str,
    start_time: ParsedTime,
    candidate: NaiveDate,
    local_offset: FixedOffset,
) -> Vec<DateTime<Utc>> {
    let ParsedTime::Instant { utc: start_utc, .. } = start_time else {
        return Vec::new();
    };
    let origin_date = start_time.origin_date();
    if candidate < origin_date {
        return Vec::new();
    }
    let mut parts: HashMap<String, String> = HashMap::new();
    for item in rrule.split(';') {
        if let Some((k, v)) = item.split_once('=') {
            parts.insert(k.trim().to_ascii_uppercase(), v.trim().to_owned());
        }
    }
    let Some(freq) = parts.get("FREQ").map(|s| s.to_ascii_uppercase()) else {
        return Vec::new();
    };
    let until = parts
        .get("UNTIL")
        .and_then(|raw| parse_ics_time("", raw, local_offset));
    let within_until = |date: NaiveDate, dt: DateTime<Utc>| match until {
        None => true,
        Some(ParsedTime::Instant { utc: until_utc, .. }) => dt <= until_utc,
        Some(ParsedTime::AllDay(until_date)) => date <= until_date,
    };
    let interval = parts
        .get("INTERVAL")
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|v| *v >= 1)
        .unwrap_or(1);
    let count_limit = parts.get("COUNT").and_then(|s| s.parse::<i64>().ok());
    if count_limit.is_some_and(|c| c <= 0) {
        return Vec::new();
    }
    let byday_rules: Option<Vec<ByDayRule>> = parts
        .get("BYDAY")
        .map(|raw| raw.split(',').filter_map(parse_byday_rule).collect());
    let bymonthdays: Option<Vec<i32>> = parts.get("BYMONTHDAY").map(|raw| {
        raw.split(',')
            .filter_map(|s| s.trim().parse::<i32>().ok())
            .filter(|&d| d != 0 && (-31..=31).contains(&d))
            .collect()
    });
    let bysetpos: Option<Vec<i32>> = parts.get("BYSETPOS").map(|raw| {
        raw.split(',')
            .filter_map(|s| s.trim().parse::<i32>().ok())
            .filter(|&p| p != 0 && (-366..=366).contains(&p))
            .collect()
    });
    let wkst = parts
        .get("WKST")
        .and_then(|s| parse_weekday_only(s))
        .unwrap_or(Weekday::Mon);
    let has_time_parts = parts.contains_key("BYHOUR")
        || parts.contains_key("BYMINUTE")
        || parts.contains_key("BYSECOND");
    let has_bysetpos = bysetpos.as_ref().is_some_and(|p| !p.is_empty());

    if freq == "DAILY" {
        let days_diff = (candidate - origin_date).num_days();
        if days_diff % interval != 0 {
            return Vec::new();
        }
        let allowed_days: Vec<Weekday> = byday_rules
            .as_ref()
            .map(|rules| rules.iter().map(|r| r.weekday).collect())
            .unwrap_or_default();
        if !allowed_days.is_empty() && !allowed_days.contains(&candidate.weekday()) {
            return Vec::new();
        }
        let day_times = expand_day_times(start_time, candidate, &parts, local_offset);
        let picked: Vec<DateTime<Utc>> = filter_bysetpos(&day_times, bysetpos.as_deref())
            .into_iter()
            .filter(|&dt| dt >= start_utc && within_until(candidate, dt))
            .collect();
        if picked.is_empty() {
            return Vec::new();
        }
        let Some(count) = count_limit else {
            return picked;
        };
        let per_day = filter_bysetpos(&day_times, bysetpos.as_deref()).len() as i64;
        if per_day <= 0 {
            return Vec::new();
        }
        // Compute exact occurrences strictly before `candidate` (bounded loop for filtered BYDAY).
        let prior_occurrences = if days_diff == 0 {
            0i64
        } else if !allowed_days.is_empty() && days_diff <= 3660 {
            let mut seen = 0i64;
            let mut step = 0i64;
            while step < days_diff {
                let d = origin_date + ChronoDuration::days(step);
                if allowed_days.contains(&d.weekday()) {
                    if step == 0 {
                        let d0 = expand_day_times(start_time, d, &parts, local_offset);
                        seen += filter_bysetpos(&d0, bysetpos.as_deref())
                            .into_iter()
                            .filter(|&dt| dt >= start_utc)
                            .count() as i64;
                    } else {
                        seen += per_day;
                    }
                    if seen >= count {
                        return Vec::new();
                    }
                }
                step += interval;
            }
            seen
        } else {
            let d0 = expand_day_times(start_time, origin_date, &parts, local_offset);
            let day0_count = filter_bysetpos(&d0, bysetpos.as_deref())
                .into_iter()
                .filter(|&dt| dt >= start_utc)
                .count() as i64;
            let full_middle_days = (days_diff / interval).saturating_sub(1);
            day0_count.saturating_add(full_middle_days.saturating_mul(per_day))
        };
        if prior_occurrences >= count {
            return Vec::new();
        }
        let remaining = (count - prior_occurrences) as usize;
        return picked.into_iter().take(remaining).collect();
    }

    if freq == "WEEKLY" {
        let origin_week = week_start_date(origin_date, wkst);
        let candidate_week = week_start_date(candidate, wkst);
        let weeks_diff = (candidate_week - origin_week).num_days() / 7;
        if weeks_diff < 0 || weeks_diff % interval != 0 {
            return Vec::new();
        }
        let mut allowed: Vec<Weekday> = byday_rules
            .as_ref()
            .filter(|v| !v.is_empty())
            .map(|rules| {
                let mut days: Vec<Weekday> = rules.iter().map(|r| r.weekday).collect();
                days.sort_by_key(|&d| wkst_offset(d, wkst));
                days.dedup();
                days
            })
            .unwrap_or_else(|| vec![origin_date.weekday()]);
        if allowed.is_empty() {
            allowed.push(origin_date.weekday());
        }
        let expand_week = |week_start: NaiveDate, is_origin_week: bool| {
            let mut raw: Vec<(NaiveDate, DateTime<Utc>)> = Vec::new();
            for &wd in &allowed {
                let Some(d) =
                    week_start.checked_add_signed(ChronoDuration::days(wkst_offset(wd, wkst)))
                else {
                    continue;
                };
                for dt in expand_day_times(start_time, d, &parts, local_offset) {
                    raw.push((d, dt));
                    if raw.len() >= 4096 {
                        break;
                    }
                }
                if raw.len() >= 4096 {
                    break;
                }
            }
            raw.sort_by_key(|&(d, dt)| (dt, d));
            raw.dedup();
            let mut picked: Vec<(NaiveDate, DateTime<Utc>)> =
                filter_bysetpos(&raw, bysetpos.as_deref())
                    .into_iter()
                    .filter(|&(_, dt)| dt >= start_utc)
                    .collect();
            if is_origin_week
                && !has_time_parts
                && !has_bysetpos
                && !picked.iter().any(|&(_, dt)| dt == start_utc)
            {
                picked.push((origin_date, start_utc));
                picked.sort_by_key(|&(d, dt)| (dt, d));
            }
            picked
        };
        let period_index = weeks_diff / interval;
        let cand_instances = expand_week(candidate_week, period_index == 0);
        if !cand_instances.iter().any(|&(d, _)| d == candidate) {
            return Vec::new();
        }
        let Some(count) = count_limit else {
            return cand_instances
                .into_iter()
                .filter(|&(d, dt)| d == candidate && within_until(d, dt))
                .map(|(_, dt)| dt)
                .collect();
        };
        let prior_before_week = if period_index == 0 {
            0i64
        } else if period_index <= 1040 {
            let mut seen = 0i64;
            for step in 0..period_index {
                let Some(offset_weeks) = step.checked_mul(interval) else {
                    return Vec::new();
                };
                let Some(w_start) =
                    origin_week.checked_add_signed(ChronoDuration::weeks(offset_weeks))
                else {
                    return Vec::new();
                };
                seen = seen.saturating_add(expand_week(w_start, step == 0).len() as i64);
                if seen >= count {
                    return Vec::new();
                }
            }
            seen
        } else {
            let week0_count = expand_week(origin_week, true).len() as i64;
            let per_week = cand_instances.len() as i64;
            week0_count.saturating_add((period_index - 1).saturating_mul(per_week))
        };
        if prior_before_week >= count {
            return Vec::new();
        }
        let mut seen = prior_before_week;
        let mut out = Vec::new();
        for (d, dt) in cand_instances {
            seen += 1;
            if seen > count {
                break;
            }
            if d == candidate && within_until(d, dt) {
                out.push(dt);
            }
        }
        return out;
    }

    if freq == "MONTHLY" {
        let months_diff = (candidate.year() - origin_date.year()) as i64 * 12
            + (candidate.month() as i64 - origin_date.month() as i64);
        if months_diff < 0 || months_diff % interval != 0 {
            return Vec::new();
        }
        let expand_month = |year: i32, month: u32, is_origin_month: bool| {
            let dates = monthly_candidate_dates(
                year,
                month,
                origin_date.day(),
                byday_rules.as_deref(),
                bymonthdays.as_deref(),
            );
            let mut raw: Vec<(NaiveDate, DateTime<Utc>)> = Vec::new();
            for d in dates {
                for dt in expand_day_times(start_time, d, &parts, local_offset) {
                    raw.push((d, dt));
                    if raw.len() >= 4096 {
                        break;
                    }
                }
                if raw.len() >= 4096 {
                    break;
                }
            }
            raw.sort_by_key(|&(d, dt)| (dt, d));
            raw.dedup();
            let mut picked: Vec<(NaiveDate, DateTime<Utc>)> =
                filter_bysetpos(&raw, bysetpos.as_deref())
                    .into_iter()
                    .filter(|&(_, dt)| dt >= start_utc)
                    .collect();
            if is_origin_month
                && !has_time_parts
                && !has_bysetpos
                && !picked.iter().any(|&(_, dt)| dt == start_utc)
            {
                picked.push((origin_date, start_utc));
                picked.sort_by_key(|&(d, dt)| (dt, d));
            }
            picked
        };
        let period_index = months_diff / interval;
        let cand_instances = expand_month(candidate.year(), candidate.month(), period_index == 0);
        if !cand_instances.iter().any(|&(d, _)| d == candidate) {
            return Vec::new();
        }
        let Some(count) = count_limit else {
            return cand_instances
                .into_iter()
                .filter(|&(d, dt)| d == candidate && within_until(d, dt))
                .map(|(_, dt)| dt)
                .collect();
        };
        let prior_before_month = if period_index == 0 {
            0i64
        } else if period_index <= 1200 {
            let origin_total_m = origin_date.year() as i64 * 12 + (origin_date.month() as i64 - 1);
            let mut seen = 0i64;
            for step in 0..period_index {
                let Some(offset_months) = step.checked_mul(interval) else {
                    return Vec::new();
                };
                let Some(total_m) = origin_total_m.checked_add(offset_months) else {
                    return Vec::new();
                };
                let year = total_m.div_euclid(12) as i32;
                let month = (total_m.rem_euclid(12) + 1) as u32;
                seen = seen.saturating_add(expand_month(year, month, step == 0).len() as i64);
                if seen >= count {
                    return Vec::new();
                }
            }
            seen
        } else {
            let month0_count =
                expand_month(origin_date.year(), origin_date.month(), true).len() as i64;
            let per_month = cand_instances.len() as i64;
            month0_count.saturating_add((period_index - 1).saturating_mul(per_month))
        };
        if prior_before_month >= count {
            return Vec::new();
        }
        let mut seen = prior_before_month;
        let mut out = Vec::new();
        for (d, dt) in cand_instances {
            seen += 1;
            if seen > count {
                break;
            }
            if d == candidate && within_until(d, dt) {
                out.push(dt);
            }
        }
        return out;
    }

    Vec::new()
}

fn rrule_matches_date(
    rrule: &str,
    start_time: ParsedTime,
    candidate: NaiveDate,
    local_offset: FixedOffset,
) -> bool {
    let origin_date = start_time.origin_date();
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
            match (start_time, until) {
                (ParsedTime::Instant { .. }, ParsedTime::Instant { utc: until_utc, .. }) => {
                    if let Some(projected) = start_time.project_date(candidate, local_offset) {
                        if projected > until_utc {
                            return false;
                        }
                    } else if candidate > until.origin_date() {
                        return false;
                    }
                }
                _ => {
                    if candidate > until.origin_date() {
                        return false;
                    }
                }
            }
        }
    }

    let days_diff = (candidate - origin_date).num_days();
    let count_limit = parts.get("COUNT").and_then(|s| s.parse::<i64>().ok());
    if count_limit.is_some_and(|c| c <= 0) {
        return false;
    }
    let byday_rules: Option<Vec<ByDayRule>> = parts
        .get("BYDAY")
        .map(|raw| raw.split(',').filter_map(parse_byday_rule).collect());
    let bymonthdays: Option<Vec<i32>> = parts.get("BYMONTHDAY").map(|raw| {
        raw.split(',')
            .filter_map(|s| s.trim().parse::<i32>().ok())
            .filter(|&d| d != 0 && (-31..=31).contains(&d))
            .collect()
    });
    let bysetpos: Option<Vec<i32>> = parts.get("BYSETPOS").map(|raw| {
        raw.split(',')
            .filter_map(|s| s.trim().parse::<i32>().ok())
            .filter(|&p| p != 0 && (-366..=366).contains(&p))
            .collect()
    });
    let wkst = parts
        .get("WKST")
        .and_then(|s| parse_weekday_only(s))
        .unwrap_or(Weekday::Mon);

    match freq.as_str() {
        "DAILY" => {
            if days_diff % interval != 0 {
                return false;
            }
            if let Some(ref pos) = bysetpos {
                if !pos.is_empty() && !pos.contains(&1) && !pos.contains(&-1) {
                    return false;
                }
            }
            let allowed_days: Vec<Weekday> = byday_rules
                .as_ref()
                .map(|rules| rules.iter().map(|r| r.weekday).collect())
                .unwrap_or_default();
            if !allowed_days.is_empty() && !allowed_days.contains(&candidate.weekday()) {
                return false;
            }
            if let Some(count) = count_limit {
                if !allowed_days.is_empty() && days_diff <= 3660 {
                    let mut seen = 0i64;
                    let mut step = 0i64;
                    while step <= days_diff {
                        let d = origin_date + ChronoDuration::days(step);
                        if allowed_days.contains(&d.weekday()) {
                            seen += 1;
                            if seen > count {
                                return false;
                            }
                        }
                        step += interval;
                    }
                    return seen <= count;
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
            let mut allowed: Vec<Weekday> = byday_rules
                .as_ref()
                .filter(|v| !v.is_empty())
                .map(|rules| {
                    let mut days: Vec<Weekday> = rules.iter().map(|r| r.weekday).collect();
                    days.sort_by_key(|&d| wkst_offset(d, wkst));
                    days.dedup();
                    days
                })
                .unwrap_or_else(|| vec![origin_date.weekday()]);
            if allowed.is_empty() {
                allowed.push(origin_date.weekday());
            }
            let allowed = filter_bysetpos(&allowed, bysetpos.as_deref());
            let is_origin = candidate == origin_date;
            if !is_origin && !allowed.contains(&candidate.weekday()) {
                return false;
            }
            if let Some(count) = count_limit {
                let k = weeks_diff / interval;
                let origin_off = wkst_offset(origin_date.weekday(), wkst);
                let cand_off = wkst_offset(candidate.weekday(), wkst);
                let origin_extra = if allowed.contains(&origin_date.weekday()) {
                    0i64
                } else {
                    1i64
                };
                let occurrence_num = if k == 0 {
                    let matched_in_w0 = allowed
                        .iter()
                        .filter(|&&d| {
                            let off = wkst_offset(d, wkst);
                            off >= origin_off && off <= cand_off
                        })
                        .count() as i64;
                    matched_in_w0.saturating_add(origin_extra)
                } else {
                    let week0_total = (allowed
                        .iter()
                        .filter(|&&d| wkst_offset(d, wkst) >= origin_off)
                        .count() as i64)
                        .saturating_add(origin_extra);
                    let middle_weeks = (k - 1).saturating_mul(allowed.len() as i64);
                    let cand_week_pos = allowed
                        .iter()
                        .filter(|&&d| wkst_offset(d, wkst) <= cand_off)
                        .count() as i64;
                    week0_total
                        .saturating_add(middle_weeks)
                        .saturating_add(cand_week_pos)
                };
                if occurrence_num > count {
                    return false;
                }
            }
            true
        }
        "MONTHLY" => {
            let months_diff = (candidate.year() - origin_date.year()) as i64 * 12
                + (candidate.month() as i64 - origin_date.month() as i64);
            if months_diff < 0 || months_diff % interval != 0 {
                return false;
            }
            let is_origin = candidate == origin_date;
            let cand_month_dates = monthly_period_dates(
                candidate.year(),
                candidate.month(),
                origin_date.day(),
                byday_rules.as_deref(),
                bymonthdays.as_deref(),
                bysetpos.as_deref(),
            );
            if !is_origin && !cand_month_dates.contains(&candidate) {
                return false;
            }
            if let Some(count) = count_limit {
                if months_diff <= 12_000 {
                    let mut seen = 0i64;
                    let mut m = 0i64;
                    while m <= months_diff {
                        let total_m =
                            (origin_date.year() as i64 * 12 + (origin_date.month() as i64 - 1)) + m;
                        let year = total_m.div_euclid(12) as i32;
                        let month = (total_m.rem_euclid(12) + 1) as u32;
                        let mut period_dates = monthly_period_dates(
                            year,
                            month,
                            origin_date.day(),
                            byday_rules.as_deref(),
                            bymonthdays.as_deref(),
                            bysetpos.as_deref(),
                        );
                        if m == 0 && !period_dates.contains(&origin_date) {
                            period_dates.push(origin_date);
                            period_dates.sort_unstable();
                        }
                        for d in period_dates {
                            if d < origin_date || d > candidate {
                                continue;
                            }
                            seen += 1;
                            if seen > count {
                                return false;
                            }
                        }
                        m += interval;
                    }
                    return seen <= count;
                }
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
    exdates: Vec<ParsedTime>,
}

fn parsed_time_matches_allday(items: &[ParsedTime], date: NaiveDate) -> bool {
    items.iter().any(|t| t.origin_date() == date)
}

fn parsed_time_matches_instant(
    items: &[ParsedTime],
    cand_date: NaiveDate,
    projected_start: DateTime<Utc>,
) -> bool {
    let target_ms = projected_start.timestamp_millis();
    items.iter().any(|t| match *t {
        ParsedTime::AllDay(d) => d == cand_date,
        ParsedTime::Instant { utc, .. } => utc.timestamp_millis() == target_ms,
    })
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
                        ev.exdates.push(parsed);
                    }
                }
            }
            _ => {}
        }
    }

    // Pass 1: record all RECURRENCE-ID overrides (including CANCELLED overrides) per UID as
    // full `ParsedTime` values so cross-timezone UTC overrides match by exact UTC instant rather
    // than truncating to a date in another timezone.
    let mut overrides_by_uid: HashMap<String, Vec<ParsedTime>> = HashMap::new();
    for ev in &raw_events {
        if !ev.uid.is_empty() {
            if let Some(rec) = ev.recurrence_id {
                overrides_by_uid
                    .entry(ev.uid.clone())
                    .or_default()
                    .push(rec);
            }
        }
    }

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
                let suppressed = parsed_time_matches_allday(&ev.exdates, today)
                    || uid_overrides.is_some_and(|list| parsed_time_matches_allday(list, today));
                let spans_today = today >= start_date && today < end_date;
                let recurs_today = !spans_today
                    && ev
                        .rrule
                        .as_deref()
                        .is_some_and(|rule| rrule_matches_date(rule, start, today, local_offset));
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
            ParsedTime::Instant {
                utc: start_utc,
                origin,
                ..
            } => {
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
                let origin_date = start.origin_date();
                let mut instances: Vec<(DateTime<Utc>, DateTime<Utc>)> = Vec::new();

                if let Some(rule) = ev.rrule.as_deref() {
                    let event_date = |ms| {
                        let dt = DateTime::from_timestamp_millis(ms)?;
                        Some(match origin {
                            TimeOrigin::Utc => dt.date_naive(),
                            TimeOrigin::Iana(tz) => dt.with_timezone(&tz).date_naive(),
                            TimeOrigin::Floating => dt.with_timezone(&local_offset).date_naive(),
                        })
                    };
                    // A start can overlap today until its duration has elapsed, even across time zones.
                    let (Some(first), Some(last)) = (
                        event_date(day_start - event_dur.num_milliseconds() + 1),
                        event_date(day_end),
                    ) else {
                        continue;
                    };
                    let lookback_days = (last - first.max(origin_date)).num_days();
                    for days_back in 0..=lookback_days {
                        let cand = last - ChronoDuration::days(days_back);
                        let mut covers_midnight = false;
                        for projected_start in expand_rrule_on_date(rule, start, cand, local_offset)
                        {
                            if parsed_time_matches_instant(&ev.exdates, cand, projected_start)
                                || uid_overrides.is_some_and(|list| {
                                    parsed_time_matches_instant(list, cand, projected_start)
                                })
                            {
                                continue;
                            }
                            let projected_end = projected_start + event_dur;
                            if projected_end.timestamp_millis() > day_start
                                && projected_start.timestamp_millis() <= day_end
                            {
                                covers_midnight |= projected_start.timestamp_millis() < day_start;
                                instances.push((projected_start, projected_end));
                            }
                        }
                        // Earlier occurrences of this series end sooner and add no busy time today.
                        if covers_midnight {
                            break;
                        }
                    }
                } else {
                    let suppressed =
                        parsed_time_matches_instant(&ev.exdates, origin_date, start_utc)
                            || uid_overrides.is_some_and(|list| {
                                parsed_time_matches_instant(list, origin_date, start_utc)
                            });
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
    fn multiday_weekly_event_guards_its_third_day_and_expires_at_midnight() {
        let ics = concat!(
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:on-call\nSUMMARY:On call\n",
            "DTSTART;TZID=Asia/Shanghai:20260105T090000\nDURATION:PT63H\n",
            "RRULE:FREQ=WEEKLY;BYDAY=MO\nEND:VEVENT\nEND:VCALENDAR",
        );
        let shanghai = FixedOffset::east_opt(8 * 3600).unwrap();
        let now = shanghai.with_ymd_and_hms(2026, 1, 14, 12, 0, 0).unwrap();
        let events = parse_ics_today(ics, now.date_naive(), shanghai, now.timestamp_millis());
        assert_eq!(events.len(), 1);
        assert!(events[0].in_progress);

        let end = shanghai.with_ymd_and_hms(2026, 1, 15, 0, 0, 0).unwrap();
        assert_eq!(events[0].end_ms, end.timestamp_millis());
        assert!(
            parse_ics_today(ics, end.date_naive(), shanghai, end.timestamp_millis()).is_empty()
        );
    }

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

    #[test]
    fn validate_ics_document_rejects_html_login_pages_and_accepts_empty_vcalendar() {
        assert!(
            validate_ics_document("<!DOCTYPE html><html><body>Please sign in</body></html>")
                .is_err()
        );
        assert!(validate_ics_document("{\"error\":\"unauthorized\"}").is_err());
        assert!(validate_ics_document("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n").is_err());
        assert!(validate_ics_document(
            "\u{feff}BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Oris//Empty//EN\r\nEND:VCALENDAR\r\n"
        )
        .is_ok());
    }

    #[test]
    fn rrule_handles_utc_day_shift_monthly_ordinal_byday_and_exact_weekly_count() {
        let ics = concat!(
            "BEGIN:VCALENDAR\r\n",
            "VERSION:2.0\r\n",
            // 1. Weekly Monday 23:30Z -> Tuesday 07:30 Asia/Shanghai (+08:00)
            "BEGIN:VEVENT\r\n",
            "UID:utc-mon-late\r\n",
            "SUMMARY:UTC Monday Late Sync\r\n",
            "DTSTART:20260601T233000Z\r\n",
            "DURATION:PT1H\r\n",
            "RRULE:FREQ=WEEKLY;BYDAY=MO\r\n",
            "END:VEVENT\r\n",
            // 2. First Monday of every month (Jan 5 -> Feb 2 -> Mar 2 -> Apr 6)
            "BEGIN:VEVENT\r\n",
            "UID:first-monday\r\n",
            "SUMMARY:Monthly First Monday\r\n",
            "DTSTART;TZID=Asia/Shanghai:20260105T100000\r\n",
            "DURATION:PT30M\r\n",
            "RRULE:FREQ=MONTHLY;BYDAY=1MO\r\n",
            "END:VEVENT\r\n",
            // 3. Weekly MO,WE with COUNT=3: Jun 1 (Mon #1), Jun 3 (Wed #2), Jun 8 (Mon #3); Jun 10 (Wed) MUST NOT fire
            "BEGIN:VEVENT\r\n",
            "UID:count-three\r\n",
            "SUMMARY:Three Sessions Only\r\n",
            "DTSTART;TZID=Asia/Shanghai:20260601T140000\r\n",
            "DURATION:PT30M\r\n",
            "RRULE:FREQ=WEEKLY;BYDAY=MO,WE;COUNT=3\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n",
        );

        let shanghai = FixedOffset::east_opt(8 * 3600).unwrap();

        // Tuesday 2026-06-09 in Shanghai must include UTC Monday 2026-06-08T23:30Z (07:30..08:30 local)
        let tue = NaiveDate::from_ymd_opt(2026, 6, 9).unwrap();
        let now_tue = shanghai
            .from_local_datetime(&tue.and_hms_opt(7, 45, 0).unwrap())
            .unwrap()
            .timestamp_millis();
        let tue_events = parse_ics_today(ics, tue, shanghai, now_tue);
        let utc_ev = tue_events
            .iter()
            .find(|e| e.id == "utc-mon-late")
            .expect("UTC Monday 23:30Z must appear on Shanghai Tuesday");
        assert!(utc_ev.in_progress);

        // Monthly 1MO: must appear on 2026-02-02 (1st Monday), NOT on 2026-02-05 (fixed day 5)
        let feb2 = NaiveDate::from_ymd_opt(2026, 2, 2).unwrap();
        let feb5 = NaiveDate::from_ymd_opt(2026, 2, 5).unwrap();
        let feb2_events = parse_ics_today(ics, feb2, shanghai, 0);
        let feb5_events = parse_ics_today(ics, feb5, shanghai, 0);
        assert!(feb2_events.iter().any(|e| e.id == "first-monday"));
        assert!(!feb5_events.iter().any(|e| e.id == "first-monday"));

        // WEEKLY BYDAY=MO,WE COUNT=3: Mon Jun 8 (#3) appears, Wed Jun 10 (#4) MUST NOT appear!
        let jun8 = NaiveDate::from_ymd_opt(2026, 6, 8).unwrap();
        let jun10 = NaiveDate::from_ymd_opt(2026, 6, 10).unwrap();
        let jun8_events = parse_ics_today(ics, jun8, shanghai, 0);
        let jun10_events = parse_ics_today(ics, jun10, shanghai, 0);
        assert!(jun8_events.iter().any(|e| e.id == "count-three"));
        assert!(
            !jun10_events.iter().any(|e| e.id == "count-three"),
            "4th occurrence leaked past COUNT=3: {jun10_events:?}"
        );
    }

    #[test]
    fn utc_exdate_cancels_exact_shanghai_instance_and_bysetpos_selects_last_weekday() {
        let ics = concat!(
            "BEGIN:VCALENDAR\r\n",
            "VERSION:2.0\r\n",
            // 1. Daily 07:30 Asia/Shanghai (+08:00), with UTC EXDATE cancelling Jan 6 07:30 (= Jan 5 23:30Z)
            "BEGIN:VEVENT\r\n",
            "UID:shanghai-daily-exdate\r\n",
            "SUMMARY:Morning Standup\r\n",
            "DTSTART;TZID=Asia/Shanghai:20260101T073000\r\n",
            "DURATION:PT30M\r\n",
            "RRULE:FREQ=DAILY\r\n",
            "EXDATE:20260105T233000Z\r\n",
            "END:VEVENT\r\n",
            // 2. Last weekday (business day) of every month via BYSETPOS=-1
            "BEGIN:VEVENT\r\n",
            "UID:last-weekday-monthly\r\n",
            "SUMMARY:Month-End Close\r\n",
            "DTSTART;TZID=Asia/Shanghai:20260130T160000\r\n",
            "DURATION:PT1H\r\n",
            "RRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n",
        );

        let shanghai = FixedOffset::east_opt(8 * 3600).unwrap();

        // Jan 5 07:30 Shanghai (= Jan 4 23:30Z) MUST STILL APPEAR!
        let jan5 = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        let jan5_events = parse_ics_today(ics, jan5, shanghai, 0);
        assert!(
            jan5_events.iter().any(|e| e.id == "shanghai-daily-exdate"),
            "Jan 5 meeting was wrongly cancelled by UTC EXDATE for Jan 6: {jan5_events:?}"
        );

        // Jan 6 07:30 Shanghai (= Jan 5 23:30Z) MUST BE EXCLUDED!
        let jan6 = NaiveDate::from_ymd_opt(2026, 1, 6).unwrap();
        let jan6_events = parse_ics_today(ics, jan6, shanghai, 0);
        assert!(
            !jan6_events.iter().any(|e| e.id == "shanghai-daily-exdate"),
            "Jan 6 meeting survived its UTC EXDATE: {jan6_events:?}"
        );

        // Last weekday of May 2026 (May 31 is Sunday) -> ONLY Fri May 29, NOT Thu May 28!
        let may28 = NaiveDate::from_ymd_opt(2026, 5, 28).unwrap();
        let may29 = NaiveDate::from_ymd_opt(2026, 5, 29).unwrap();
        let may31 = NaiveDate::from_ymd_opt(2026, 5, 31).unwrap();
        assert!(
            !parse_ics_today(ics, may28, shanghai, 0)
                .iter()
                .any(|e| e.id == "last-weekday-monthly"),
            "BYSETPOS=-1 leaked onto Thursday May 28"
        );
        assert!(
            parse_ics_today(ics, may29, shanghai, 0)
                .iter()
                .any(|e| e.id == "last-weekday-monthly"),
            "BYSETPOS=-1 missed Friday May 29 (last weekday of May 2026)"
        );
        assert!(!parse_ics_today(ics, may31, shanghai, 0)
            .iter()
            .any(|e| e.id == "last-weekday-monthly"));
    }

    #[test]
    fn daily_rrule_expands_byhour_before_bysetpos_per_rfc5545() {
        let ics = concat!(
            "BEGIN:VCALENDAR\r\n",
            "VERSION:2.0\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:daily-two-slots-pos2\r\n",
            "SUMMARY:Afternoon Slot Only\r\n",
            "DTSTART;TZID=Asia/Shanghai:20260101T090000\r\n",
            "DURATION:PT30M\r\n",
            "RRULE:FREQ=DAILY;BYHOUR=9,17;BYSETPOS=2\r\n",
            "END:VEVENT\r\n",
            "BEGIN:VEVENT\r\n",
            "UID:daily-two-slots-dt17-pos2\r\n",
            "SUMMARY:Afternoon Slot From 17:00 DTSTART\r\n",
            "DTSTART;TZID=Asia/Shanghai:20260101T170000\r\n",
            "DURATION:PT30M\r\n",
            "RRULE:FREQ=DAILY;BYHOUR=9,17;BYSETPOS=2\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n",
        );

        let shanghai = FixedOffset::east_opt(8 * 3600).unwrap();
        let jan10 = NaiveDate::from_ymd_opt(2026, 1, 10).unwrap();
        let events = parse_ics_today(ics, jan10, shanghai, 0);

        for uid in ["daily-two-slots-pos2", "daily-two-slots-dt17-pos2"] {
            let matching: Vec<_> = events.iter().filter(|e| e.id == uid).collect();
            assert_eq!(matching.len(), 1, "uid={uid} events={matching:?}");
            let hhmm = shanghai
                .timestamp_millis_opt(matching[0].start_ms)
                .single()
                .unwrap()
                .format("%H:%M")
                .to_string();
            assert_eq!(hhmm, "17:00", "uid={uid} picked wrong slot");
        }
    }

    #[test]
    fn weekly_and_monthly_rrule_expand_byhour_before_bysetpos_and_count() {
        let ics = concat!(
            "BEGIN:VCALENDAR\r\n",
            "VERSION:2.0\r\n",
            // 1. Weekly Monday 09:00 and 17:00, BYSETPOS=-1 -> ONLY 17:00 (on week 0 and later weeks)
            "BEGIN:VEVENT\r\n",
            "UID:weekly-multi-hour-pos-last\r\n",
            "SUMMARY:Weekly Late Slot\r\n",
            "DTSTART;TZID=Asia/Shanghai:20260406T090000\r\n",
            "DURATION:PT30M\r\n",
            "RRULE:FREQ=WEEKLY;BYDAY=MO;BYHOUR=9,17;BYSETPOS=-1\r\n",
            "END:VEVENT\r\n",
            // 2. Monthly 1st Monday 09:00 and 17:00, BYSETPOS=-1 -> ONLY 17:00
            "BEGIN:VEVENT\r\n",
            "UID:monthly-1mo-multi-hour-pos-last\r\n",
            "SUMMARY:Monthly First Monday Late Slot\r\n",
            "DTSTART;TZID=Asia/Shanghai:20260105T090000\r\n",
            "DURATION:PT30M\r\n",
            "RRULE:FREQ=MONTHLY;BYDAY=1MO;BYHOUR=9,17;BYSETPOS=-1\r\n",
            "END:VEVENT\r\n",
            // 3. Monthly all weekdays 09:00 and 17:00, BYSETPOS=-1 -> ONLY last weekday 17:00
            "BEGIN:VEVENT\r\n",
            "UID:monthly-weekdays-multi-hour-pos-last\r\n",
            "SUMMARY:Month End Late Slot\r\n",
            "DTSTART;TZID=Asia/Shanghai:20260101T090000\r\n",
            "DURATION:PT30M\r\n",
            "RRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYHOUR=9,17;BYSETPOS=-1\r\n",
            "END:VEVENT\r\n",
            // 4. Weekly MO,WE BYHOUR=9,17 COUNT=3 -> Mon 09:00 (#1), Mon 17:00 (#2), Wed 09:00 (#3) ONLY
            "BEGIN:VEVENT\r\n",
            "UID:weekly-multi-hour-count3\r\n",
            "SUMMARY:Three Multi-Hour Slots\r\n",
            "DTSTART;TZID=Asia/Shanghai:20260601T090000\r\n",
            "DURATION:PT30M\r\n",
            "RRULE:FREQ=WEEKLY;BYDAY=MO,WE;BYHOUR=9,17;COUNT=3\r\n",
            "END:VEVENT\r\n",
            "END:VCALENDAR\r\n",
        );

        let shanghai = FixedOffset::east_opt(8 * 3600).unwrap();
        let hours_for = |date: NaiveDate, uid: &str| -> Vec<String> {
            parse_ics_today(ics, date, shanghai, 0)
                .into_iter()
                .filter(|e| e.id == uid)
                .map(|e| {
                    shanghai
                        .timestamp_millis_opt(e.start_ms)
                        .single()
                        .unwrap()
                        .format("%H:%M")
                        .to_string()
                })
                .collect()
        };

        assert_eq!(
            hours_for(
                NaiveDate::from_ymd_opt(2026, 4, 6).unwrap(),
                "weekly-multi-hour-pos-last"
            ),
            vec!["17:00"]
        );
        assert_eq!(
            hours_for(
                NaiveDate::from_ymd_opt(2026, 4, 13).unwrap(),
                "weekly-multi-hour-pos-last"
            ),
            vec!["17:00"]
        );
        assert_eq!(
            hours_for(
                NaiveDate::from_ymd_opt(2026, 2, 2).unwrap(),
                "monthly-1mo-multi-hour-pos-last"
            ),
            vec!["17:00"]
        );
        assert!(hours_for(
            NaiveDate::from_ymd_opt(2026, 5, 28).unwrap(),
            "monthly-weekdays-multi-hour-pos-last"
        )
        .is_empty());
        assert_eq!(
            hours_for(
                NaiveDate::from_ymd_opt(2026, 5, 29).unwrap(),
                "monthly-weekdays-multi-hour-pos-last"
            ),
            vec!["17:00"]
        );
        assert_eq!(
            hours_for(
                NaiveDate::from_ymd_opt(2026, 6, 1).unwrap(),
                "weekly-multi-hour-count3"
            ),
            vec!["09:00", "17:00"]
        );
        assert_eq!(
            hours_for(
                NaiveDate::from_ymd_opt(2026, 6, 3).unwrap(),
                "weekly-multi-hour-count3"
            ),
            vec!["09:00"]
        );
        assert!(hours_for(
            NaiveDate::from_ymd_opt(2026, 6, 8).unwrap(),
            "weekly-multi-hour-count3"
        )
        .is_empty());
    }
}
