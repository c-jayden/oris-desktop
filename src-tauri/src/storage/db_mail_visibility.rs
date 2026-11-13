// Project classified mail into visible jobs without rewriting the stored original evidence.
use super::*;
use crate::{
    domain::{mail_policy, mail_review::Analysis},
    integrations::mail::MailMessage,
};

pub(super) fn initialize(c: &Connection) -> Result<(), String> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS mail_visibility(key TEXT PRIMARY KEY,kind TEXT NOT NULL);",
    )
    .map_err(error)?;
    let mut q=c.prepare("SELECT key,analysis_json,COALESCE(message_json,header_json) FROM mail_ledger WHERE analysis_state='done' AND analysis_json IS NOT NULL").map_err(error)?;
    let rows = q
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })
        .map_err(error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    drop(q);
    for (key, raw, mail) in rows {
        match decode::<Analysis>(raw) {
            Ok(analysis) => {
                let mail = mail.and_then(|raw| decode::<MailMessage>(raw).ok());
                remember(c, &key, &analysis, mail.as_ref())?;
            }
            Err(_) => {
                c.execute("UPDATE mail_ledger SET analysis_state='failed',error='旧分析格式暂不可读，可重试；原始邮件保留' WHERE key=?1",[key]).map_err(error)?;
            }
        }
    }
    Ok(())
}
pub(super) fn remember(
    c: &Connection,
    key: &str,
    analysis: &Analysis,
    mail: Option<&MailMessage>,
) -> Result<(), String> {
    let kind = if mail_policy::is_promotion(analysis, mail) {
        Some("promotion")
    } else if mail_policy::is_verification_mail(analysis, mail) {
        Some("verification")
    } else {
        None
    };
    if let Some(kind) = kind {
        c.execute("INSERT INTO mail_visibility VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET kind=excluded.kind",params![key,kind]).map_err(error)?;
    } else {
        c.execute("DELETE FROM mail_visibility WHERE key=?1", [key])
            .map_err(error)?;
    }
    Ok(())
}
pub(super) fn promotion_key(c: &Connection, key: &str) -> Result<bool, String> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM mail_visibility WHERE key=?1 AND kind='promotion')",
        [key],
        |r| r.get(0),
    )
    .map_err(error)
}
fn retained_kind(c: &Connection, event: &EventRecord) -> Result<Option<String>, String> {
    if let Some(key) = &event.mail_identity {
        return c
            .query_row(
                "SELECT kind FROM mail_visibility WHERE key=?1",
                [key],
                |r| r.get(0),
            )
            .optional()
            .map_err(error);
    }
    let mut q=c.prepare("SELECT v.kind FROM mail_ledger l LEFT JOIN mail_visibility v ON v.key=l.key WHERE l.notification_job IN (SELECT j.id FROM jobs j,json_each(j.data,'$.event_ids') e WHERE e.value=?1)").map_err(error)?;
    let rows = q
        .query_map([&event.id], |r| r.get::<_, Option<String>>(0))
        .map_err(error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    if rows.is_empty() || rows.iter().all(Option::is_none) {
        return Ok(None);
    }
    if rows.iter().all(|v| v.as_deref() == Some("promotion")) {
        return Ok(Some("promotion".into()));
    }
    if rows.iter().all(|v| v.as_deref() == Some("verification")) {
        return Ok(Some("verification".into()));
    }
    Ok(Some("mixed".into()))
}
pub(super) fn mixed_unknown(c: &Connection, event: &EventRecord) -> Result<bool, String> {
    Ok(event_analysis(c, event)?.is_none() && retained_kind(c, event)?.as_deref() == Some("mixed"))
}
pub(super) fn event_analysis(
    c: &Connection,
    event: &EventRecord,
) -> Result<Option<(Analysis, MailMessage)>, String> {
    let kind = if event.source_kind.is_empty() {
        c.query_row(
            "SELECT json_extract(data,'$.kind') FROM sources WHERE id=?1",
            [&event.source_id],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .map_err(error)?
        .unwrap_or_default()
    } else {
        event.source_kind.clone()
    };
    if kind != "mail" {
        return Ok(None);
    }
    let mut query=c.prepare("SELECT l.analysis_json,COALESCE(l.message_json,l.header_json) FROM mail_ledger l WHERE l.analysis_state='done' AND l.analysis_json IS NOT NULL AND ((?1 IS NOT NULL AND l.key=?1) OR (?1 IS NULL AND l.notification_job IN (SELECT j.id FROM jobs j,json_each(j.data,'$.event_ids') e WHERE e.value=?2)))").map_err(error)?;
    let rows = query
        .query_map(params![event.mail_identity, event.id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })
        .map_err(error)?;
    let (sender, body) =
        crate::domain::spoken::email_parts(&event.body).unwrap_or(("", &event.body));
    let fallback = MailMessage {
        uid: 0,
        subject: event.title.clone(),
        from: sender.into(),
        date: String::new(),
        body: body.into(),
    };
    let mut matches = Vec::new();
    for row in rows {
        let (raw, mail) = row.map_err(error)?;
        let Ok(analysis) = decode::<Analysis>(raw) else {
            continue;
        };
        let mail: MailMessage = mail
            .and_then(|raw| decode(raw).ok())
            .unwrap_or_else(|| fallback.clone());
        if event.mail_identity.is_some()
            || (mail.subject == event.title
                && (mail.body == body
                    || (mail.body.is_empty()
                        && crate::domain::spoken::sender_name(&mail.from) == sender)))
        {
            // Use the retained event body for conservative substantive-notice checks.
            matches.push((
                analysis,
                MailMessage {
                    body: body.into(),
                    ..mail
                },
            ));
        }
    }
    if matches.len() == 1 {
        return Ok(matches.pop());
    }
    if !matches.is_empty()
        && matches
            .iter()
            .all(|(a, m)| mail_policy::is_promotion(a, Some(m)))
    {
        return Ok(matches.pop());
    }
    Ok(None)
}
pub(super) fn keep_event(c: &Connection, event: &EventRecord) -> Result<bool, String> {
    if let Some((analysis, mail)) = event_analysis(c, event)? {
        return Ok(!mail_policy::is_promotion(&analysis, Some(&mail))
            && !mail_policy::is_verification_mail(&analysis, Some(&mail)));
    }
    Ok(!matches!(
        retained_kind(c, event)?.as_deref(),
        Some("promotion" | "verification")
    ))
}
pub(super) fn raw_events(c: &Connection, job: &Job) -> Result<Vec<EventRecord>, String> {
    let mut events = Vec::new();
    for id in &job.event_ids {
        if let Some(raw) = c
            .query_row("SELECT data FROM events WHERE id=?1", [id], |r| {
                r.get::<_, String>(0)
            })
            .optional()
            .map_err(error)?
        {
            events.push(decode(raw)?);
        }
    }
    Ok(events)
}
pub(super) fn visible_event_ids(c: &Connection, job: &Job) -> Result<Vec<String>, String> {
    raw_events(c, job)?
        .into_iter()
        .filter_map(|e| match keep_event(c, &e) {
            Ok(true) => Some(Ok(e.id)),
            Ok(false) => None,
            Err(error) => Some(Err(error)),
        })
        .collect()
}
// Projection only: original evidence and old stored text are never rewritten.
pub(super) fn project(c: &Connection, mut job: Job) -> Result<Option<Job>, String> {
    external_batches::apply_expiry(c, &mut job)?;
    if job.kind == "speak" {
        return Ok(Some(job));
    }
    if job.kind == "mail_review" {
        let id:Option<String>=c.query_row("SELECT run_id FROM mail_review_delivery WHERE job_id=?1 UNION ALL SELECT run_id FROM mail_review_delivery_alias WHERE job_id=?1 UNION ALL SELECT run_id FROM mail_review_replays WHERE job_id=?1 LIMIT 1",[&job.id],|r|r.get(0)).optional().map_err(error)?;
        if let Some(id) = id {
            let raw: String = c
                .query_row("SELECT data FROM mail_reviews WHERE id=?1", [&id], |r| {
                    r.get(0)
                })
                .map_err(error)?;
            let Ok(run) = decode::<crate::domain::mail_review::ReviewRun>(raw) else {
                return Ok(Some(job));
            };
            let mut q=c.prepare("SELECT l.uid,COALESCE(l.message_json,l.header_json),l.analysis_json,v.kind FROM mail_review_members m JOIN mail_review_localized l ON l.key=m.key AND l.run_id=m.run_id LEFT JOIN mail_visibility v ON v.key=l.key WHERE m.run_id=?1").map_err(error)?;
            let rows = q
                .query_map([&id], |r| {
                    Ok((
                        r.get::<_, u32>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                    ))
                })
                .map_err(error)?;
            let mut items = Vec::new();
            let mut hidden = false;
            let mut useful = 0;
            for row in rows {
                let (uid, mail, raw, kind) = row.map_err(error)?;
                let mail: Option<MailMessage> = mail.and_then(|raw| decode(raw).ok());
                let analysis: Option<Analysis> = raw.and_then(|raw| decode(raw).ok());
                let suppressed = matches!(kind.as_deref(), Some("promotion" | "verification"))
                    || analysis.as_ref().is_some_and(|a| {
                        mail_policy::is_promotion(a, mail.as_ref())
                            || mail_policy::is_verification_mail(a, mail.as_ref())
                    });
                hidden |= suppressed;
                if !suppressed {
                    useful += 1;
                    if let (Some(mail), Some(analysis)) = (mail, analysis) {
                        items.push((uid, mail, analysis));
                    }
                }
            }
            if hidden {
                if useful == 0 {
                    return Ok(None);
                }
                job.text = if items.is_empty() {
                    if run.output_language == "en" {
                        "Some historical emails were hidden. See the retained records.".into()
                    } else {
                        "部分旧邮件已按类型隐藏，请查看仍保留的邮件记录。".into()
                    }
                } else {
                    review_delivery::summary(&run, &items, run.failed).0
                };
                job.summary_mode = Some("filtered".into());
            }
        }
        return Ok(Some(job));
    }
    let events = raw_events(c, &job)?;
    if events.is_empty() {
        return Ok(Some(job));
    }
    let mut visible = Vec::new();
    let mut unknown_filtered = false;
    for event in &events {
        let analysis = event_analysis(c, event)?;
        if !keep_event(c, event)? {
            continue;
        }
        let mixed = analysis.is_none() && retained_kind(c, event)?.as_deref() == Some("mixed");
        unknown_filtered |= mixed;
        visible.push(event.id.clone());
    }
    if visible.is_empty() {
        return Ok(None);
    }
    if visible.len() != events.len() || unknown_filtered {
        if !matches!(job.kind.as_str(), "briefing" | "mail_review") {
            job.title = "邮件更新 · 已过滤".into();
        }
        let known: std::collections::HashSet<_> = job.summary_event_ids.iter().collect();
        let current: std::collections::HashSet<_> = visible.iter().collect();
        if unknown_filtered || job.summary_mode.as_deref() != Some("ai") || known != current {
            job.text.clear();
            job.output_language.clear();
            job.wait_reason = Some("邮件内容已过滤，等待重新整理；原文已保留".into());
            job.summary_mode = Some("filtered".into());
        }
    }
    Ok(Some(job))
}
