//! Cross-platform read-only RFC 5545 ICS calendar subscription parser and HTTPS fetcher.
//! Supports macOS and Windows equally (Google Calendar, Outlook/M365, Feishu, DingTalk, iCloud).
//! Never writes to calendars, never logs the subscription URL, and only extracts event
//! titles and start/end timestamps for today.
use crate::platform::native::CalendarEvent;
use chrono::{
    DateTime, Datelike, Duration as ChronoDuration, FixedOffset, Local, NaiveDate, NaiveDateTime,
    TimeZone, Utc, Weekday,
};
use chrono_tz::Tz;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const MAX_ICS_BYTES: usize = 4 * 1024 * 1024;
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
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .redirect(reqwest::redirect::Policy::limited(5))
                .user_agent("ORIS-Desktop/1.0")
                .build()
                .map_err(|_| "无法初始化日历订阅客户端")?;
            let response = client
                .get(&url)
                .send()
                .await
                .map_err(|_| "无法连接日历订阅服务，请检查网络或链接")?;
            if !response.status().is_success() {
                return Err(format!("日历订阅返回状态码 {}", response.status().as_u16()));
            }
            if response
                .content_length()
                .is_some_and(|len| len as usize > MAX_ICS_BYTES)
            {
                return Err("日历订阅文件超过 4MB 上限".into());
            }
            let bytes = response.bytes().await.map_err(|_| "读取日历订阅内容失败")?;
            if bytes.len() > MAX_ICS_BYTES {
                return Err("日历订阅文件超过 4MB 上限".into());
            }
            let text = String::from_utf8_lossy(&bytes).into_owned();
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
enum ParsedTime {
    AllDay(NaiveDate),
    Instant(DateTime<Utc>),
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
        return Some(ParsedTime::Instant(Utc.from_utc_datetime(&naive)));
    }

    let naive = NaiveDateTime::parse_from_str(val, "%Y%m%dT%H%M%S").ok()?;
    for part in params.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            if k.eq_ignore_ascii_case("TZID") {
                if let Some(tz) = resolve_tz(v) {
                    if let Some(dt) = tz.from_local_datetime(&naive).earliest() {
                        return Some(ParsedTime::Instant(dt.with_timezone(&Utc)));
                    }
                }
            }
        }
    }
    local_offset
        .from_local_datetime(&naive)
        .earliest()
        .map(|dt| ParsedTime::Instant(dt.with_timezone(&Utc)))
}

fn parse_ics_duration(raw: &str) -> Option<ChronoDuration> {
    let body = raw.trim().trim_start_matches('+');
    let body = body.strip_prefix('P')?;
    let mut days = 0i64;
    let mut hours = 0i64;
    let mut mins = 0i64;
    let mut secs = 0i64;
    let mut in_time = false;
    let mut num = 0i64;
    for ch in body.chars() {
        match ch {
            'T' => in_time = true,
            '0'..='9' => {
                num = num
                    .saturating_mul(10)
                    .saturating_add((ch as u8 - b'0') as i64)
            }
            'W' => {
                days += num * 7;
                num = 0;
            }
            'D' => {
                days += num;
                num = 0;
            }
            'H' if in_time => {
                hours += num;
                num = 0;
            }
            'M' if in_time => {
                mins += num;
                num = 0;
            }
            'S' if in_time => {
                secs += num;
                num = 0;
            }
            _ => return None,
        }
    }
    let total = days * 86400 + hours * 3600 + mins * 60 + secs;
    (total > 0).then(|| ChronoDuration::seconds(total))
}

fn parse_weekday(code: &str) -> Option<Weekday> {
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

fn rrule_matches_today(
    rrule: &str,
    origin_date: NaiveDate,
    today: NaiveDate,
    local_offset: FixedOffset,
) -> bool {
    if today < origin_date {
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
                ParsedTime::Instant(dt) => dt.with_timezone(&local_offset).date_naive(),
            };
            if today > until_date {
                return false;
            }
        }
    }

    let days_diff = (today - origin_date).num_days();
    let count_limit = parts.get("COUNT").and_then(|s| s.parse::<i64>().ok());

    match freq.as_str() {
        "DAILY" => {
            if days_diff % interval != 0 {
                return false;
            }
            if let Some(count) = count_limit {
                if days_diff / interval >= count {
                    return false;
                }
            }
            true
        }
        "WEEKLY" => {
            let weeks_diff = days_diff / 7;
            if weeks_diff % interval != 0 {
                return false;
            }
            if let Some(count) = count_limit {
                if weeks_diff / interval >= count {
                    return false;
                }
            }
            if let Some(byday) = parts.get("BYDAY") {
                byday
                    .split(',')
                    .filter_map(parse_weekday)
                    .any(|wd| wd == today.weekday())
            } else {
                today.weekday() == origin_date.weekday()
            }
        }
        "MONTHLY" => {
            let months_diff = (today.year() - origin_date.year()) as i64 * 12
                + (today.month() as i64 - origin_date.month() as i64);
            if months_diff < 0 || months_diff % interval != 0 || today.day() != origin_date.day() {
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

/// Parse RFC 5545 ICS content and return today's non-cancelled events sorted by start time.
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
    let mut events = Vec::new();
    let mut in_event = false;
    let mut uid = String::new();
    let mut summary = String::new();
    let mut status = String::new();
    let mut transp = String::new();
    let mut dtstart: Option<ParsedTime> = None;
    let mut dtend: Option<ParsedTime> = None;
    let mut duration: Option<ChronoDuration> = None;
    let mut rrule: Option<String> = None;
    let mut exdates: Vec<NaiveDate> = Vec::new();

    for line in unfold_lines(ics) {
        if line.eq_ignore_ascii_case("BEGIN:VEVENT") {
            in_event = true;
            uid.clear();
            summary.clear();
            status.clear();
            transp.clear();
            dtstart = None;
            dtend = None;
            duration = None;
            rrule = None;
            exdates.clear();
            continue;
        }
        if line.eq_ignore_ascii_case("END:VEVENT") {
            if in_event {
                in_event = false;
                if status.eq_ignore_ascii_case("CANCELLED")
                    || transp.eq_ignore_ascii_case("TRANSPARENT")
                {
                    continue;
                }
                let Some(start) = dtstart else { continue };
                let title = if summary.is_empty() {
                    "日程".to_owned()
                } else {
                    summary.clone()
                };
                match start {
                    ParsedTime::AllDay(start_date) => {
                        let end_date = match dtend {
                            Some(ParsedTime::AllDay(d)) if d > start_date => d,
                            _ => start_date.succ_opt().unwrap_or(start_date),
                        };
                        let spans_today = today >= start_date && today < end_date;
                        let recurs_today = !spans_today
                            && rrule.as_deref().is_some_and(|rule| {
                                rrule_matches_today(rule, start_date, today, local_offset)
                            })
                            && !exdates.contains(&today);
                        if spans_today || recurs_today {
                            events.push(CalendarEvent {
                                id: if uid.is_empty() {
                                    format!("ics:{day_start}:{title}")
                                } else {
                                    uid.clone()
                                },
                                title,
                                start_ms: day_start,
                                end_ms: day_end,
                                all_day: true,
                                in_progress: false,
                                calendar: calendar_name.clone(),
                            });
                        }
                    }
                    ParsedTime::Instant(start_utc) => {
                        let start_local = start_utc.with_timezone(&local_offset);
                        let event_dur = match dtend {
                            Some(ParsedTime::Instant(end_utc)) if end_utc > start_utc => {
                                end_utc - start_utc
                            }
                            _ => duration.unwrap_or_else(|| ChronoDuration::minutes(30)),
                        };
                        let mut effective_start = start_utc;
                        let mut effective_end = start_utc + event_dur;

                        let overlaps_today = effective_end.timestamp_millis() > day_start
                            && effective_start.timestamp_millis() <= day_end;
                        let mut matched = overlaps_today && !exdates.contains(&today);

                        if !matched {
                            if let Some(rule) = rrule.as_deref() {
                                if rrule_matches_today(
                                    rule,
                                    start_local.date_naive(),
                                    today,
                                    local_offset,
                                ) && !exdates.contains(&today)
                                {
                                    if let Some(projected) = local_offset
                                        .from_local_datetime(&today.and_time(start_local.time()))
                                        .earliest()
                                    {
                                        effective_start = projected.with_timezone(&Utc);
                                        effective_end = effective_start + event_dur;
                                        matched = true;
                                    }
                                }
                            }
                        }

                        if matched {
                            let s_ms = effective_start.timestamp_millis();
                            let e_ms = effective_end.timestamp_millis();
                            events.push(CalendarEvent {
                                id: if uid.is_empty() {
                                    format!("ics:{s_ms}:{title}")
                                } else {
                                    uid.clone()
                                },
                                title,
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
            continue;
        }
        let Some((lhs, val)) = line.split_once(':') else {
            continue;
        };
        let (prop, params) = lhs.split_once(';').unwrap_or((lhs, ""));
        if !in_event {
            if prop.eq_ignore_ascii_case("X-WR-CALNAME") && !val.trim().is_empty() {
                calendar_name = unescape_ics_text(val);
            }
            continue;
        }
        match prop.to_ascii_uppercase().as_str() {
            "UID" => uid = val.trim().to_owned(),
            "SUMMARY" => summary = unescape_ics_text(val),
            "STATUS" => status = val.trim().to_owned(),
            "TRANSP" => transp = val.trim().to_owned(),
            "DTSTART" => dtstart = parse_ics_time(params, val, local_offset),
            "DTEND" => dtend = parse_ics_time(params, val, local_offset),
            "DURATION" => duration = parse_ics_duration(val),
            "RRULE" => rrule = Some(val.trim().to_owned()),
            "EXDATE" => {
                for item in val.split(',') {
                    if let Some(parsed) = parse_ics_time(params, item, local_offset) {
                        let d = match parsed {
                            ParsedTime::AllDay(d) => d,
                            ParsedTime::Instant(dt) => dt.with_timezone(&local_offset).date_naive(),
                        };
                        exdates.push(d);
                    }
                }
            }
            _ => {}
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
            normalize_ics_url("https://outlook.office365.com/owa/calendar/abc/calendar.ics")
                .unwrap(),
            "https://outlook.office365.com/owa/calendar/abc/calendar.ics"
        );
        assert!(normalize_ics_url("http://127.0.0.1:8080/test.ics").is_ok());
        assert!(normalize_ics_url("file:///etc/passwd").is_err());
        assert!(normalize_ics_url("http://insecure.example.com/cal.ics").is_err());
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
        let today = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap(); // Thursday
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
}
