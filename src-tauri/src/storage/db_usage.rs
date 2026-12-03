//! Local 7-day AI summary, TTS and subtitle usage diagnostics (counts only, zero message content).
use super::*;
use serde::Serialize;

#[derive(Debug, Clone, Default, Serialize)]
pub struct UsageDayBucket {
    pub day: String,
    pub summary_requests: u64,
    pub summary_tokens_in: u64,
    pub summary_tokens_out: u64,
    pub tts_requests: u64,
    pub tts_chars: u64,
    pub subtitle_only_deliveries: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct UsageProviderBreakdown {
    pub provider: String,
    pub kind: String,
    pub requests: u64,
    pub input_chars: u64,
    pub tokens_in: u64,
    pub tokens_out: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct UsageSummary7d {
    pub summary_requests: u64,
    pub summary_fallback_requests: u64,
    pub summary_tokens_in: u64,
    pub summary_tokens_out: u64,
    pub tts_requests: u64,
    pub tts_chars: u64,
    pub subtitle_only_deliveries: u64,
    pub days: Vec<UsageDayBucket>,
    pub providers: Vec<UsageProviderBreakdown>,
}

pub(super) fn initialize(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS usage_metrics(
            day TEXT NOT NULL,
            provider TEXT NOT NULL,
            kind TEXT NOT NULL,
            requests INTEGER NOT NULL DEFAULT 0,
            input_chars INTEGER NOT NULL DEFAULT 0,
            output_chars INTEGER NOT NULL DEFAULT 0,
            tokens_in INTEGER NOT NULL DEFAULT 0,
            tokens_out INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY(day, provider, kind)
        );",
    )
    .map_err(error)
}

pub(super) fn prune_old(conn: &Connection, retain_days: i64) -> Result<(), String> {
    let cutoff = (chrono::Local::now().date_naive() - chrono::Duration::days(retain_days.max(7)))
        .format("%Y-%m-%d")
        .to_string();
    conn.execute("DELETE FROM usage_metrics WHERE day < ?1", [cutoff])
        .map_err(error)?;
    Ok(())
}

impl Database {
    pub async fn record_usage(
        &self,
        provider: String,
        kind: String,
        input_chars: u64,
        output_chars: u64,
        tokens_in: u64,
        tokens_out: u64,
    ) -> Result<(), String> {
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let provider = if provider.trim().is_empty() {
            "unknown".to_string()
        } else {
            provider.chars().take(80).collect()
        };
        self.call(move |conn| {
            conn.execute(
                "INSERT INTO usage_metrics(day, provider, kind, requests, input_chars, output_chars, tokens_in, tokens_out)
                 VALUES(?1, ?2, ?3, 1, ?4, ?5, ?6, ?7)
                 ON CONFLICT(day, provider, kind) DO UPDATE SET
                   requests = requests + 1,
                   input_chars = input_chars + excluded.input_chars,
                   output_chars = output_chars + excluded.output_chars,
                   tokens_in = tokens_in + excluded.tokens_in,
                   tokens_out = tokens_out + excluded.tokens_out",
                params![
                    day,
                    provider,
                    kind,
                    input_chars as i64,
                    output_chars as i64,
                    tokens_in as i64,
                    tokens_out as i64,
                ],
            )
            .map_err(error)?;
            Ok(())
        })
        .await
    }

    pub async fn usage_7d(&self) -> Result<UsageSummary7d, String> {
        let today = chrono::Local::now().date_naive();
        let start_day = (today - chrono::Duration::days(6))
            .format("%Y-%m-%d")
            .to_string();
        self.call(move |conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT day, provider, kind, requests, input_chars, tokens_in, tokens_out
                     FROM usage_metrics
                     WHERE day >= ?1
                     ORDER BY day ASC, provider ASC, kind ASC",
                )
                .map_err(error)?;
            let rows = stmt
                .query_map([&start_day], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, i64>(3)?.max(0) as u64,
                        row.get::<_, i64>(4)?.max(0) as u64,
                        row.get::<_, i64>(5)?.max(0) as u64,
                        row.get::<_, i64>(6)?.max(0) as u64,
                    ))
                })
                .map_err(error)?;

            let mut summary = UsageSummary7d::default();
            let mut by_day: std::collections::BTreeMap<String, UsageDayBucket> =
                std::collections::BTreeMap::new();
            for offset in (0..7).rev() {
                let day = (today - chrono::Duration::days(offset))
                    .format("%Y-%m-%d")
                    .to_string();
                by_day.insert(
                    day.clone(),
                    UsageDayBucket {
                        day,
                        ..Default::default()
                    },
                );
            }
            let mut by_provider: std::collections::BTreeMap<
                (String, String),
                UsageProviderBreakdown,
            > = std::collections::BTreeMap::new();

            for row in rows {
                let (day, provider, kind, requests, input_chars, tokens_in, tokens_out) =
                    row.map_err(error)?;
                let bucket = by_day.entry(day.clone()).or_insert_with(|| UsageDayBucket {
                    day,
                    ..Default::default()
                });
                match kind.as_str() {
                    "summary" => {
                        summary.summary_requests += requests;
                        summary.summary_tokens_in += tokens_in;
                        summary.summary_tokens_out += tokens_out;
                        bucket.summary_requests += requests;
                        bucket.summary_tokens_in += tokens_in;
                        bucket.summary_tokens_out += tokens_out;
                    }
                    "summary_fallback" => {
                        summary.summary_requests += requests;
                        summary.summary_fallback_requests += requests;
                        summary.summary_tokens_in += tokens_in;
                        summary.summary_tokens_out += tokens_out;
                        bucket.summary_requests += requests;
                        bucket.summary_tokens_in += tokens_in;
                        bucket.summary_tokens_out += tokens_out;
                    }
                    "tts" => {
                        summary.tts_requests += requests;
                        summary.tts_chars += input_chars;
                        bucket.tts_requests += requests;
                        bucket.tts_chars += input_chars;
                    }
                    "subtitle_only" => {
                        summary.subtitle_only_deliveries += requests;
                        bucket.subtitle_only_deliveries += requests;
                    }
                    _ => {}
                }
                let entry = by_provider
                    .entry((provider.clone(), kind.clone()))
                    .or_insert_with(|| UsageProviderBreakdown {
                        provider,
                        kind,
                        ..Default::default()
                    });
                entry.requests += requests;
                entry.input_chars += input_chars;
                entry.tokens_in += tokens_in;
                entry.tokens_out += tokens_out;
            }
            summary.days = by_day.into_values().collect();
            summary.providers = by_provider.into_values().collect();
            Ok(summary)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn usage_metrics_aggregate_within_seven_day_window() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("usage.sqlite")).unwrap();
        db.record_usage("gpt-4o-mini".into(), "summary".into(), 200, 60, 120, 40)
            .await
            .unwrap();
        db.record_usage(
            "qwen-turbo".into(),
            "summary_fallback".into(),
            150,
            50,
            90,
            30,
        )
        .await
        .unwrap();
        db.record_usage("minimax".into(), "tts".into(), 88, 0, 0, 0)
            .await
            .unwrap();
        db.record_usage("caption".into(), "subtitle_only".into(), 42, 0, 0, 0)
            .await
            .unwrap();

        let stats = db.usage_7d().await.unwrap();
        assert_eq!(stats.summary_requests, 2);
        assert_eq!(stats.summary_fallback_requests, 1);
        assert_eq!(stats.summary_tokens_in, 210);
        assert_eq!(stats.summary_tokens_out, 70);
        assert_eq!(stats.tts_requests, 1);
        assert_eq!(stats.tts_chars, 88);
        assert_eq!(stats.subtitle_only_deliveries, 1);
        assert_eq!(stats.days.len(), 7);
        assert_eq!(stats.providers.len(), 4);
    }
}
