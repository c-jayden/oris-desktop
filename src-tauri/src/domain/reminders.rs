//! Validated, timezone-aware schedules shared by manual and external AI creation.
use chrono::{DateTime, Duration, NaiveDate, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Schedule {
    Once {
        at: String,
    },
    Daily {
        timezone: String,
        starts_on: String,
        times: Vec<String>,
    },
    Interval {
        start_at: String,
        every_minutes: u32,
    },
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct End {
    pub count: Option<u32>,
    pub until: Option<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanInput {
    pub key: String,
    pub title: String,
    pub text: String,
    pub schedule: Schedule,
    #[serde(default, deserialize_with = "super::content::null_as_default")]
    pub end: End,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub version: u32,
    pub batch_id: String,
    #[serde(default)]
    pub anchors: BTreeMap<String, String>,
    pub plans: Vec<PlanInput>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Plan {
    #[serde(default)]
    pub revision: u64,
    pub id: String,
    pub source_id: String,
    #[serde(flatten)]
    pub input: PlanInput,
    pub emitted: u32,
    pub next_at: Option<i64>,
    pub paused: bool,
    pub cancelled: bool,
    pub created_at: i64,
}
fn stamp(value: &str) -> Result<i64, String> {
    DateTime::parse_from_rfc3339(value)
        .map(|v| v.timestamp_millis())
        .map_err(|_| "时间需要包含日期、时刻和时区，例如 2026-11-14T08:00:00+08:00".into())
}
fn time(value: &str) -> Result<NaiveTime, String> {
    if !(4..=5).contains(&value.len()) || !value.contains(':') {
        return Err("每日时刻请使用 HH:mm 格式".into());
    }
    NaiveTime::parse_from_str(value, "%H:%M").map_err(|_| "每日时刻无效".into())
}
impl End {
    pub fn same_limit(&self, other: &Self) -> Result<bool, String> {
        Ok(self.count == other.count
            && self.until.as_deref().map(stamp).transpose()?
                == other.until.as_deref().map(stamp).transpose()?)
    }
}
impl Schedule {
    pub fn same_timing(&self, other: &Self) -> Result<bool, String> {
        Ok(match (self, other) {
            (Self::Once { at: a }, Self::Once { at: b }) => stamp(a)? == stamp(b)?,
            (
                Self::Interval {
                    start_at: a,
                    every_minutes: x,
                },
                Self::Interval {
                    start_at: b,
                    every_minutes: y,
                },
            ) => x == y && stamp(a)? == stamp(b)?,
            _ => self == other,
        })
    }

    pub fn next(&self, from: i64) -> Result<Option<i64>, String> {
        match self {
            Self::Once { at } => {
                let at = stamp(at)?;
                Ok((at >= from).then_some(at))
            }
            Self::Interval {
                start_at,
                every_minutes,
            } => {
                if !(1..=525600).contains(every_minutes) {
                    return Err("重复间隔应在 1 分钟到 365 天之间".into());
                }
                let start = stamp(start_at)?;
                let step = i64::from(*every_minutes) * 60_000;
                let elapsed = from.saturating_sub(start).max(0);
                Ok(Some(
                    start
                        .checked_add(((elapsed + step - 1) / step) * step)
                        .ok_or("时间超出范围")?,
                ))
            }
            Self::Daily {
                timezone,
                starts_on,
                times,
            } => {
                let zone: Tz = timezone
                    .parse()
                    .map_err(|_| "时区无效，请使用 Asia/Shanghai 等 IANA 时区")?;
                let start =
                    NaiveDate::parse_from_str(starts_on, "%Y-%m-%d").map_err(|_| "开始日期无效")?;
                if times.is_empty() || times.len() > 24 {
                    return Err("每天需要 1 到 24 个提醒时刻".into());
                }
                let mut clocks = times
                    .iter()
                    .map(|v| time(v))
                    .collect::<Result<Vec<_>, _>>()?;
                clocks.sort();
                clocks.dedup();
                let today = DateTime::<Utc>::from_timestamp_millis(from)
                    .ok_or("时间超出范围")?
                    .with_timezone(&zone)
                    .date_naive();
                let first = today.max(start);
                for day in 0..370 {
                    let date = first
                        .checked_add_signed(Duration::days(day))
                        .ok_or("日期超出范围")?;
                    for clock in &clocks {
                        // A nonexistent DST wall time is skipped; an ambiguous time fires once.
                        if let Some(value) =
                            zone.from_local_datetime(&date.and_time(*clock)).earliest()
                        {
                            let at = value.timestamp_millis();
                            if at >= from {
                                return Ok(Some(at));
                            }
                        }
                    }
                }
                Ok(None)
            }
        }
    }
}
impl PlanInput {
    pub fn next(&self, from: i64, emitted: u32) -> Result<Option<i64>, String> {
        if self.end.count.is_some_and(|count| emitted >= count) {
            return Ok(None);
        }
        let next = self.schedule.next(from)?;
        let until = self.end.until.as_deref().map(stamp).transpose()?;
        Ok(next.filter(|at| until.is_none_or(|end| *at <= end)))
    }
}
impl Batch {
    pub fn validate(mut self, now: i64) -> Result<Self, String> {
        if self.version != 1
            || self.batch_id.trim().is_empty()
            || self.batch_id.len() > 120
            || self.plans.is_empty()
            || self.plans.len() > 100
        {
            return Err("请提供 version=1、唯一 batch_id 和 1 到 100 项计划".into());
        }
        let mut keys = HashSet::new();
        for plan in &mut self.plans {
            if plan.key.trim().is_empty() || plan.key.len() > 120 || !keys.insert(plan.key.clone())
            {
                return Err("每项计划需要不同的 key".into());
            }
            plan.title = plan.title.trim().into();
            plan.text = plan.text.trim().into();
            if plan.title.is_empty()
                || plan.title.chars().count() > 100
                || plan.text.is_empty()
                || plan.text.chars().count() > 1000
            {
                return Err("请填写标题和 1 到 1000 字的提醒内容".into());
            }
            if plan
                .end
                .count
                .is_some_and(|count| count == 0 || count > 10000)
            {
                return Err("提醒次数应在 1 到 10000 次之间".into());
            }
            if matches!(plan.schedule, Schedule::Once { .. })
                && plan.end.count.is_some_and(|count| count != 1)
            {
                return Err("单次提醒不能设置多次结束条件".into());
            }
            if let Schedule::Daily { times, .. } = &mut plan.schedule {
                for item in times.iter_mut() {
                    if let Some(anchor) = item.strip_prefix('@') {
                        *item = self.anchors.get(anchor).cloned().ok_or_else(|| {
                            format!("请先指定相对时间 @{anchor}，不会自动猜测时刻")
                        })?;
                    }
                    time(item)?;
                }
                times.sort();
                times.dedup();
            }
            if plan.next(now, 0)?.is_none() {
                return Err(format!(
                    "“{}”没有未来的提醒时间，请检查开始和结束条件",
                    plan.title
                ));
            }
        }
        self.anchors.clear();
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finite_daily_plan_and_interval_keep_their_original_rhythm() {
        let schedule = Schedule::Daily {
            timezone: "Asia/Shanghai".into(),
            starts_on: "2026-11-14".into(),
            times: vec!["08:00".into(), "20:00".into()],
        };
        let mut at = stamp("2026-11-14T00:00:00+08:00").unwrap();
        let plan = PlanInput {
            key: "herbal".into(),
            title: "Fixture".into(),
            text: "Fixture".into(),
            schedule,
            end: End {
                count: Some(7),
                until: None,
            },
        };
        for n in 0..7 {
            let next = plan.next(at, n).unwrap().unwrap();
            assert!(next >= at);
            at = next + 1;
        }
        assert!(plan.next(at, 7).unwrap().is_none());
        let interval = Schedule::Interval {
            start_at: "2026-11-14T08:00:00+08:00".into(),
            every_minutes: 240,
        };
        assert_eq!(
            interval
                .next(stamp("2026-11-15T09:30:00+08:00").unwrap())
                .unwrap(),
            Some(stamp("2026-11-15T12:00:00+08:00").unwrap())
        );
    }
    #[test]
    fn equivalent_offsets_do_not_change_schedule_or_end_semantics() {
        let first = Schedule::Interval {
            start_at: "2030-01-01T00:00:00Z".into(),
            every_minutes: 60,
        };
        let same = Schedule::Interval {
            start_at: "2030-01-01T08:00:00+08:00".into(),
            every_minutes: 60,
        };
        assert!(first.same_timing(&same).unwrap());
        let different = Schedule::Interval {
            start_at: "2030-01-01T08:00:00+08:00".into(),
            every_minutes: 120,
        };
        assert!(!first.same_timing(&different).unwrap());
        assert!(End {
            count: Some(7),
            until: Some("2030-01-02T00:00:00Z".into())
        }
        .same_limit(&End {
            count: Some(7),
            until: Some("2030-01-02T08:00:00+08:00".into())
        })
        .unwrap());
    }
    #[test]
    fn dst_gap_is_skipped_and_ambiguous_time_occurs_once() {
        let gap = Schedule::Daily {
            timezone: "America/New_York".into(),
            starts_on: "2026-03-08".into(),
            times: vec!["02:30".into()],
        };
        assert_eq!(
            gap.next(stamp("2026-03-08T00:00:00-05:00").unwrap())
                .unwrap(),
            Some(stamp("2026-03-09T02:30:00-04:00").unwrap())
        );
    }
    #[test]
    fn null_end_and_single_digit_daily_hour_are_accepted() {
        let plan: PlanInput = serde_json::from_str(
            r#"{"key":"morning","title":"早间提醒","text":"早间提醒","schedule":{"kind":"daily","timezone":"Asia/Shanghai","starts_on":"2026-11-15","times":["9:00"]},"end":null}"#,
        )
        .unwrap();
        assert_eq!(plan.end, End::default());
        assert_eq!(
            plan.next(stamp("2026-11-15T08:00:00+08:00").unwrap(), 0)
                .unwrap(),
            Some(stamp("2026-11-15T09:00:00+08:00").unwrap())
        );
    }
}
