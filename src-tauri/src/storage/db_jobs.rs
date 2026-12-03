//! Persisted message queries, ingestion and job actions.
use super::*;
impl Database {
    pub async fn reminders(&self) -> Result<Vec<Job>, String> {
        self.call(|c| list_json(c, "SELECT data FROM jobs WHERE json_extract(data,'$.kind')='reminder' AND COALESCE(json_extract(data,'$.deleted'),0)=0 ORDER BY json_extract(data,'$.handled'),json_extract(data,'$.ready_at') DESC LIMIT 500")).await
    }

    // The visible list projects grouped or filtered records; stored originals remain separate.
    pub async fn jobs(&self) -> Result<Vec<Job>, String> {
        self.call(|c| {
            let jobs:Vec<Job>=list_json(c,"SELECT data FROM jobs WHERE COALESCE(json_extract(data,'$.deleted'),0)=0 AND json_extract(data,'$.replay_of') IS NULL AND NOT EXISTS(SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id) ORDER BY created_at DESC")?;
            let mut visible=Vec::new();for mut job in jobs {if let Some(projected)=mail_visibility::project(c,job.clone())?{job=projected;job.playback_history=playback::history(c,&job.id)?;visible.push(job);}}Ok(visible)
        })
        .await
    }
    // Count speech still needing attention, even when the main window is closed.
    pub async fn unspoken_count(&self) -> Result<u64, String> {
        self.message_counts()
            .await
            .map(|counts| counts.tray_unspoken)
    }
    pub async fn job(&self, id: &str) -> Result<Job, String> {
        let id = id.to_string();
        self.call(move |c| {
            let job = job_from(c, &id).or_else(|_| external_batches::receipt(c, &id))?;
            let mut job = mail_visibility::project(c, job)?
                .ok_or("此记录已按邮件类型隐藏，原始邮件仍保留")?;
            if job.replay_of.is_none() {
                job.playback_history = playback::history(c, &job.id)?;
            }
            Ok(job)
        })
        .await
    }
    /// Update `wait_reason` only when it actually changes, avoiding redundant SQLite
    /// commits and FTS5 reindexing while a job sits behind an active delivery gate.
    pub async fn update_wait_reason(
        &self,
        id: &str,
        reason: Option<String>,
    ) -> Result<bool, String> {
        let id = id.to_string();
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            let mut j = job_from(&tx, &id)?;
            if !matches!(j.status.as_str(), "queued" | "paused" | "pending_summary")
                || j.wait_reason == reason
            {
                return Ok(false);
            }
            j.wait_reason = reason;
            j.updated_at = now_ms();
            write_job(&tx, &j)?;
            briefings::after_job_edit(&tx, &j)?;
            tx.commit().map_err(error)?;
            Ok(true)
        })
        .await
    }
    // Read, change, and save one job on the database worker.
    pub async fn edit_job<T, F>(&self, id: &str, f: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce(&mut Job) -> Result<T, String> + Send + 'static,
    {
        let id = id.to_string();
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            let mut j = job_from(&tx, &id)?;
            let result = f(&mut j)?;
            j.updated_at = now_ms();
            write_job(&tx, &j)?;
            briefings::after_job_edit(&tx, &j)?;
            tx.commit().map_err(error)?;
            Ok(result)
        })
        .await
    }
    pub async fn events(&self) -> Result<Vec<EventRecord>, String> {
        self.call(|c| {
            list_json(
                c,
                "SELECT data FROM events WHERE EXISTS(SELECT 1 FROM jobs j, json_each(j.data,'$.event_ids') ids WHERE ids.value=events.id AND COALESCE(json_extract(j.data,'$.deleted'),0)=0) ORDER BY created_at DESC",
            )
        })
        .await
    }
    pub async fn job_events(&self, j: &Job) -> Result<Vec<EventRecord>, String> {
        let ids = j.event_ids.clone();
        self.call(move |c| {
            let mut out = Vec::new();
            for id in ids {
                let raw: Option<String> = c
                    .query_row("SELECT data FROM events WHERE id=?1", [id], |r| r.get(0))
                    .optional()
                    .map_err(error)?;
                if let Some(v) = raw {
                    let mut event: EventRecord = decode(v)?;
                    if event.source_kind.is_empty() {
                        event.source_kind = c
                            .query_row(
                                "SELECT json_extract(data,'$.kind') FROM sources WHERE id=?1",
                                [&event.source_id],
                                |r| r.get(0),
                            )
                            .optional()
                            .map_err(error)?
                            .unwrap_or_default();
                    }
                    if mail_visibility::keep_event(c, &event)? {
                        if mail_visibility::mixed_unknown(c, &event)? {
                            event.title = "需要核对的历史邮件".into();
                            event.body =
                                "部分原始成员已按邮件类型隐藏，请查看原文核对其余事项。".into();
                        }
                        out.push(event);
                    }
                }
            }
            out.sort_by_key(|event| event.created_at);
            Ok(out)
        })
        .await
    }
    // Track user handling separately from whether the audio has finished.
    pub async fn mark_handled(&self, id: &str, handled: bool) -> Result<(), String> {
        let id = id.to_string();
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            let mut j = job_from(&tx, &id)?;
            j.handled = handled;
            j.updated_at = now_ms();
            if handled && !j.terminal() {
                j.status = "interrupted".into();
                j.wait_reason = Some("已处理，停止自动播报；音频未完整播放".into());
            }
            for event_id in &j.event_ids {
                let raw: Option<String> = tx
                    .query_row("SELECT data FROM events WHERE id=?1", [event_id], |r| {
                        r.get(0)
                    })
                    .optional()
                    .map_err(error)?;
                if let Some(raw) = raw {
                    let mut ev: EventRecord = decode(raw)?;
                    ev.handled = handled;
                    tx.execute(
                        "UPDATE events SET data=?1 WHERE id=?2",
                        params![encode(&ev)?, event_id],
                    )
                    .map_err(error)?;
                }
            }
            write_job(&tx, &j)?;
            briefings::after_job_edit(&tx, &j)?;
            tx.commit().map_err(error)
        })
        .await
    }
    // Visibility changes never erase the idempotency ledger or original evidence.
    pub async fn set_history_visibility(&self, id: &str, action: &str) -> Result<(), String> {
        let id = id.to_owned();
        let action = action.to_owned();
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            let mut job = job_from(&tx, &id)?;
            if !job.terminal()
                && !job.handled
                && !matches!(job.status.as_str(), "failed" | "interrupted")
            {
                return Err("请先停止播报，再归档或删除记录".into());
            }
            if job.deleted {
                return Err("记录已删除".into());
            }
            match action.as_str() {
                "archive" => job.archived = true,
                "restore" => job.archived = false,
                "delete" => {
                    job.deleted = true;
                    job.handled = true;
                }
                _ => return Err("未知记录操作".into()),
            }
            job.updated_at = now_ms();
            write_job(&tx, &job)?;
            if job.deleted {
                playback::cancel_for_deleted(&tx, &id)?;
            }
            tx.commit().map_err(error)
        })
        .await
    }
    // Read the work queue separately from the limited history shown in the UI.
    pub async fn pending_jobs(&self) -> Result<Vec<Job>, String> {
        self.call(|c| {
            let jobs: Vec<Job> = list_json(c, "SELECT data FROM jobs WHERE status IN ('pending_summary','queued') AND NOT EXISTS (SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id) ORDER BY created_at")?;
            let mut visible = Vec::new();
            for job in jobs {
                if job.status == "queued" && ai_recovery::unclassified(c, &job)? {
                    continue;
                }
                if let Some(job) = mail_visibility::project(c, job)? {
                    visible.push(job);
                }
            }
            Ok(visible)
        }).await
    }
    /// Earliest timestamp (ms) at which a queued job or recurring reminder plan becomes due.
    pub async fn next_delivery_wake_ms(&self) -> Result<Option<i64>, String> {
        self.call(|c| {
            let job_ready: Option<i64> = c
                .query_row(
                    "SELECT MIN(ready_at) FROM jobs WHERE status='queued' AND COALESCE(json_extract(data,'$.deleted'),0)=0 AND COALESCE(json_extract(data,'$.handled'),0)=0",
                    [],
                    |r| r.get(0),
                )
                .map_err(error)?;
            let plan_ready: Option<i64> = c
                .query_row(
                    "SELECT MIN(CAST(json_extract(data,'$.next_at') AS INTEGER)) FROM reminder_plans WHERE json_extract(data,'$.next_at') IS NOT NULL AND COALESCE(json_extract(data,'$.paused'),0)=0 AND COALESCE(json_extract(data,'$.cancelled'),0)=0",
                    [],
                    |r| r.get(0),
                )
                .optional()
                .map_err(error)?
                .flatten();
            Ok(match (job_ready, plan_ready) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            })
        })
        .await
    }
    // Save the original event and its job together. Repeated requests must not create extra jobs.
    pub async fn ingest(
        &self,
        requested_source: Source,
        input: Incoming,
        kind: String,
        key: Option<String>,
        merge_seconds: u64,
    ) -> Result<(Job, bool), String> {
        let operation = crate::app::context::operation_id();
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            let raw: Option<String> = tx.query_row("SELECT data FROM sources WHERE id=?1", [&requested_source.id], |r| r.get(0)).optional().map_err(error)?;
            let source: Source = decode(raw.ok_or("来源已删除")?)?;
            if !source.enabled { return Err("来源已停用".into()); }
            if source.kind == "mail" {
                let current: MailConfig = serde_json::from_value(source.config.clone()).map_err(error)?;
                let previous: MailConfig = serde_json::from_value(requested_source.config.clone()).map_err(error)?;
                if crate::storage::config::mail_fingerprint(&current) != crate::storage::config::mail_fingerprint(&previous) {
                    return Err("邮箱配置已改变，忽略旧连接结果".into());
                }
            }
            if source.kind=="mail" {
                if let Some(identity)=&input.mail_identity {
                    let previous:Option<(String,String)>=tx.query_row("SELECT notification_job,notification_snapshot FROM mail_ledger WHERE key=?1 AND notification_job IS NOT NULL",[identity],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(error)?;
                    if let Some((id,snapshot))=previous {return Ok((job_from(&tx,&id).or_else(|_|decode(snapshot))?,false));}
                }
            }
            // Compare request content when the same source sends the same request key again.
            let mut fingerprint_input=input.clone();fingerprint_input.mail_identity=None;
            if source.kind=="notification" { fingerprint_input.conversation_id.clear(); fingerprint_input.notification_time=None; }
            let fingerprint = token_hash(&format!("{kind}:{}", encode(&fingerprint_input)?));
            let key = key.or_else(|| input.event_id.clone());
            if let Some(k) = &key {
                let existing: Option<(String,String)> = tx.query_row(
                    "SELECT fingerprint,job_id FROM receipts WHERE source_id=?1 AND key=?2",
                    params![source.id,k], |r| Ok((r.get(0)?,r.get(1)?)),
                ).optional().map_err(error)?;
                if let Some((fp,id)) = existing {
                    if fp != fingerprint { return Err("IDEMPOTENCY_CONFLICT: 相同幂等键对应不同内容".into()); }
                    let previous=job_from(&tx,&id).or_else(|_|external_batches::receipt(&tx,&id)).or_else(|_|receipts::acknowledgement(&tx,&id))?;
                    if source.kind=="mail" {if let Some(identity)=&input.mail_identity {link_mail_receipt(&tx,identity,&previous)?;}}
                    operations::link(&tx,operation.as_deref(),"job",&previous.id,"target")?;
                    tx.commit().map_err(error)?;
                    return Ok((previous,false));
                }
            }
            let now = now_ms();
            let merge_seconds = if source.kind=="notification" {crate::domain::notification_policy::debounce_seconds(&source)} else if source.kind=="webhook" && source.config.get("debounce_enabled").and_then(serde_json::Value::as_bool)==Some(false) {0} else {merge_seconds};
            let body = if kind == "speak" { input.text.clone() }
                else if !input.body.trim().is_empty() { input.body.clone() }
                else if !input.text.trim().is_empty() { input.text.clone() }
                else { input.title.clone() };
            if body.trim().is_empty() || (if source.kind=="mail" {body.len()>2*1024*1024+128*1024}else{body.chars().count()>10000}) { return Err("VALIDATION: 文本须为 1 至 10000 字符".into()); }
            let sensitivity = "normal".to_string();
            let mut priority = if input.priority == "urgent" { "urgent" } else { "normal" }.to_string();
            let title: String = if input.title.trim().is_empty() { body.chars().take(44).collect() } else if source.kind=="mail" {input.title.clone()} else { input.title.chars().take(300).collect() };
            let haystack = format!("{title} {body}").to_lowercase();
            let raw_mail_sender = body
                .strip_prefix("发件人：")
                .map(|rest| rest.split_once('\n').map_or(rest, |(sender, _)| sender))
                .unwrap_or("");
            let sender_haystack = format!("{title} {raw_mail_sender} {}", input.conversation_id).to_lowercase();
            let keywords = |field: &str| -> Vec<String> { source.config.get(field).and_then(serde_json::Value::as_array).map(|values| values.iter().filter_map(serde_json::Value::as_str).map(str::trim).filter(|v| !v.is_empty()).map(str::to_lowercase).collect()).unwrap_or_default() };
            if keywords("urgent_keywords").iter().any(|v| haystack.contains(v))
                || keywords("vip_senders").iter().any(|v| sender_haystack.contains(v))
            {
                priority = "urgent".into();
            }
            let includes = keywords("include_keywords");
            let muted_by_sender = kind == "event"
                && source.kind != "sms"
                && keywords("muted_senders")
                    .iter()
                    .any(|v| sender_haystack.contains(v));
            let filtered = kind == "event"
                && source.kind != "sms"
                && (muted_by_sender
                    || keywords("exclude_keywords").iter().any(|v| haystack.contains(v))
                    || (!includes.is_empty() && !includes.iter().any(|v| haystack.contains(v))));
            // Create the original record before selecting a playback job or an external batch.
            let ev = EventRecord { mail_date:input.mail_date.clone(), mail_identity:input.mail_identity.clone(), source_kind:source.kind.clone(), id:uuid::Uuid::new_v4().to_string(), source_id:source.id.clone(), source:source.name.clone(), title:title.clone(), body:body.clone(), conversation_id:input.conversation_id.clone(), priority:priority.clone(), sensitivity:sensitivity.clone(), created_at:if source.kind=="notification" {input.notification_time.unwrap_or(now).min(now)} else {now}, handled:false };
            if kind=="event" && source.kind=="webhook" && source.config.get("debounce_enabled").and_then(serde_json::Value::as_bool)==Some(true){
                let expires=input.ttl_seconds.map(|s|now+(s.min(604800)*1000) as i64);
                let job=external_batches::stage(&tx,&source,ev,key,fingerprint,expires,filtered,now)?;
                operations::link(&tx,operation.as_deref(),"job",&job.id,"created")?;
                tx.commit().map_err(error)?;return Ok((job,true));
            }
            // Only ordinary events from the same source and conversation may share a short batch.
            let mut merged = None;
            if input.mail_notice.is_none() && !filtered && kind == "event" && priority == "normal" && !input.conversation_id.is_empty() && merge_seconds > 0 {
                let mut st = tx.prepare("SELECT data FROM jobs WHERE source_id=?1 AND status IN ('pending_summary','queued') AND ready_at>?2 AND NOT EXISTS (SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id) ORDER BY created_at DESC LIMIT 20").map_err(error)?;
                let rows = st.query_map(params![source.id,now],|r| r.get::<_,String>(0)).map_err(error)?;
                for row in rows {
                    let j: Job = decode(row.map_err(error)?)?;
                    if j.summary_retry.attempts > 0 || j.summary_retry.mail_reload_id.is_some() || tx.query_row("SELECT EXISTS(SELECT 1 FROM mail_summary_inputs WHERE job_id=?1)",[&j.id],|r|r.get::<_,bool>(0)).map_err(error)? || j.kind != "event" || j.priority != "normal" || j.merge_until <= now || j.handled || j.event_ids.len() >= 20 || j.original_text.chars().count() + body.chars().count() + 2 > 10000 { continue; }
                    if let Some(first) = j.event_ids.first() {
                        let raw: Option<String> = tx.query_row("SELECT data FROM events WHERE id=?1",[first],|r| r.get(0)).optional().map_err(error)?;
                        if let Some(raw) = raw { let other: EventRecord = decode(raw)?; if other.conversation_id == input.conversation_id { merged = Some(j); break; } }
                    }
                }
            }
            // A new batch gets a fixed deadline. New messages must not keep delaying it forever.
            let ready = input.reminder_at.unwrap_or(now + if !filtered && kind == "event" && priority == "normal" { (merge_seconds*1000) as i64 } else { 0 });
            let creates_job=merged.is_none();
            let job_title = if source.kind=="notification" {crate::domain::notification_policy::event_sender(&source,&ev).unwrap_or_else(||title.clone())} else {title.clone()};
            let mut j = merged.unwrap_or_else(|| Job { replay_of:None,playback_run_id:String::new(),playback_history:Default::default(), content:Default::default(), speech:Default::default(), summary_retry: Default::default(), mail_presentations: Vec::new(), output_language: input.notice_language.clone(),
                summary_event_ids: Vec::new(), summary_mode: None, delivery_mode: None, archived: false, deleted: false,
                id:uuid::Uuid::new_v4().to_string(), source_id:source.id.clone(), source_name:source.name.clone(), kind:if input.mail_notice.is_some(){"mail_notice".into()}else{kind.clone()}, title:job_title, text:String::new(), original_text:String::new(), event_ids:vec![], status:"queued".into(), wait_reason:None, error:None, priority:priority.clone(), sensitivity:sensitivity.clone(), created_at:now, updated_at:now, ready_at:ready, merge_until:ready, expires_at:input.ttl_seconds.map(|s| now+(s.min(604800)*1000) as i64), handled:false,
            });
            if !creates_job && source.kind=="webhook" {
                let incoming_expiry=input.ttl_seconds.map(|s|now+(s.min(604800)*1000) as i64);
                j.expires_at=match (j.expires_at,incoming_expiry) { (Some(a),Some(b))=>Some(a.min(b)),(a,b)=>a.or(b) };
            }
            if source.kind=="notification" && !creates_job { j.ready_at=ready; j.merge_until=ready; }
            if !j.original_text.is_empty() { j.original_text.push_str("\n\n"); }
            j.original_text.push_str(&body);
            if filtered { j.status="skipped".into(); j.text=j.original_text.clone(); j.wait_reason=Some(if muted_by_sender {"已按来源静音发送方规则过滤，原文保留"} else {"已按来源关键词规则过滤，原文保留"}.into()); }
            else if let Some(notice)=&input.mail_notice {j.output_language=input.notice_language.clone();j.status="queued".into();j.text=notice.clone();j.summary_mode=Some("notice".into());}
            else if kind == "event" { j.summary_mode=None; j.status="pending_summary".into(); j.text.clear(); if !source.summary_enabled && !crate::domain::notification_policy::sender_only(&source) { j.wait_reason=Some("未启用 AI 整理；消息已保留，不自动播报原文".into()); } }
            else { j.status="queued".into(); j.text=j.original_text.clone(); j.summary_mode=None; }
            j.event_ids.push(ev.id.clone()); j.updated_at=now;
            tx.execute("INSERT INTO events(id,source_id,created_at,data) VALUES(?1,?2,?3,?4)",params![ev.id,source.id,ev.created_at,encode(&ev)?]).map_err(error)?;
            if source.kind=="notification" && !creates_job { notification_policy::order_originals(&tx,&mut j)?; }
            write_job(&tx,&j)?;
            operations::link(&tx,operation.as_deref(),"job",&j.id,if creates_job{"created"}else{"target"})?;
            operations::link(&tx,operation.as_deref(),"event",&ev.id,"created")?;
            if let Some(k)=key { tx.execute("INSERT INTO receipts(source_id,key,fingerprint,job_id,created_at) VALUES(?1,?2,?3,?4,?5)",params![source.id,k,fingerprint,j.id,now]).map_err(error)?; }
            if source.kind=="mail" {if let Some(identity)=&input.mail_identity {
                link_mail_receipt(&tx,identity,&j)?;
            }}
            if !matches!(j.status.as_str(),"skipped"|"buffered") {
                let payload = if crate::domain::notification_policy::sender_only(&source) {
                    serde_json::json!({
                        "job_id": j.id,
                        "title": crate::domain::notification_policy::event_sender(&source, &ev).unwrap_or_else(|| source.name.clone()),
                        "text": crate::domain::notification_policy::announcement(&source, std::slice::from_ref(&ev), "zh")
                    })
                } else {
                    serde_json::json!({"job_id": j.id, "title": j.title, "text": j.original_text})
                };
                automation::publish(&tx, &format!("message.received:{}", ev.id), "message.received", Some(&j.source_id), payload)?;
            }
            // Publish the event, job, receipt and execution intents together.
            tx.commit().map_err(error)?;
            Ok((j,true))
        }).await
    }
    // After a restart, mark unfinished audio as interrupted instead of replaying it.
    pub async fn recover(&self) -> Result<(), String> {
        self.call(|c| {
            Self::recover_summary_jobs(c)?;
            let reading:Vec<Job>=list_json(c,"SELECT data FROM jobs WHERE json_extract(data,'$.content.reading.state')='pending'")?;
            for mut job in reading{job.content.reading.state="failed".into();job.content.reading.token=None;job.content.reading.error=Some("上次要点整理已中断，成功步骤已保留，可重试要点".into());write_job(c,&job)?;}

            let jobs: Vec<Job> = list_json(
                c,
                "SELECT data FROM jobs WHERE status IN ('playing','paused','synthesizing')",
            )?;
            for mut j in jobs {
                j.status = "interrupted".into();
                j.error = Some(if j.speech.parts.is_empty(){"应用上次退出时任务尚未完成，请手动重播"}else{"上次语音片段已中断，已完成片段保留；请继续未完成片段"}.into());
                j.wait_reason = None;
                j.updated_at = now_ms();
                write_job(c, &j)?;
            }
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod filter_tests {
    use super::*;

    #[tokio::test]
    async fn vip_and_muted_sender_rules_route_before_ai_summary() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("filters.sqlite")).unwrap();
        let source = Source {
            revision: 0,
            id: "mail-filter".into(),
            name: "Work Mail".into(),
            kind: "mail".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: true,
            token_hint: None,
            config: serde_json::json!({
                "vip_senders": ["boss@corp.com"],
                "muted_senders": ["noreply@promo.com"],
                "vip_bypass_quiet": true
            }),
            created_at: 1,
        };
        db.save_source(&source, None).await.unwrap();

        let (muted_job, _) = db
            .ingest(
                source.clone(),
                Incoming {
                    title: "Weekend Deals".into(),
                    body: "发件人：Promo <noreply@promo.com>\n50% off everything".into(),
                    ..Default::default()
                },
                "event".into(),
                Some("k-muted".into()),
                15,
            )
            .await
            .unwrap();
        assert_eq!(muted_job.status, "skipped");
        assert!(muted_job
            .wait_reason
            .as_deref()
            .unwrap_or("")
            .contains("静音发送方"));

        let (vip_job, _) = db
            .ingest(
                source.clone(),
                Incoming {
                    title: "Production Incident".into(),
                    body: "发件人：Alice <boss@corp.com>\nPlease check cluster A".into(),
                    ..Default::default()
                },
                "event".into(),
                Some("k-vip".into()),
                15,
            )
            .await
            .unwrap();
        assert_eq!(vip_job.priority, "urgent");
        assert_eq!(vip_job.status, "pending_summary");
        assert_eq!(vip_job.ready_at, vip_job.created_at);
    }
}
