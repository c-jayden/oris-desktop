// Build paged message lists and fetch large detail bodies only when requested.
use super::*;
use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageQuery {
    pub source_id: Option<String>,
    pub status: Option<String>,
    pub search: Option<String>,
    pub handled: Option<bool>,
    pub archived: Option<bool>,
    pub before: Option<(i64, String)>,
    pub limit: Option<usize>,
    pub view: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct MessageSummary {
    pub id: String,
    pub source_id: String,
    pub title: String,
    pub status: String,
    pub created_at: i64,
    pub handled: bool,
    pub archived: bool,
    pub preview: String,
    pub detail_loaded: bool,
    pub member_count: usize,
    pub search_excerpt: Option<String>,
    #[serde(flatten)]
    pub metadata: serde_json::Map<String, serde_json::Value>,
}
impl MessageSummary {
    fn from_job(mut job: Job, excerpt: Option<String>) -> Result<Self, String> {
        let member_count = job.event_ids.len();
        job.event_ids.clear();
        job.summary_event_ids.clear();
        let preview: String = if job.text.is_empty() {
            job.original_text.chars().take(240).collect()
        } else {
            job.text.chars().take(240).collect()
        };
        job.text = preview.clone();
        job.original_text.clear();
        job.title = job.title.chars().take(300).collect();
        if job.mail_presentations.len() != 1 {
            job.mail_presentations.clear();
        } else {
            job.mail_presentations[0].body.clear();
        }
        let stage = job.content.stage.clone();
        let steps = job.content.completed_steps;
        let started = job.content.stage_started_at;
        job.content = Default::default();
        job.content.stage = stage;
        job.content.completed_steps = steps;
        job.content.stage_started_at = started;
        job.speech = Default::default();
        job.playback_history = Default::default();
        let mut metadata = serde_json::to_value(&job)
            .map_err(error)?
            .as_object()
            .cloned()
            .ok_or("Invalid message row")?;
        for key in [
            "id",
            "source_id",
            "title",
            "status",
            "created_at",
            "handled",
            "archived",
            "original_text",
            "event_ids",
            "summary_event_ids",
            "speech",
            "playback_history",
        ] {
            metadata.remove(key);
        }
        Ok(Self {
            id: job.id,
            source_id: job.source_id,
            title: job.title,
            status: job.status,
            created_at: job.created_at,
            handled: job.handled,
            archived: job.archived,
            preview,
            detail_loaded: false,
            member_count,
            search_excerpt: excerpt,
            metadata,
        })
    }
}
fn excerpt(text: &str, search: &str) -> String {
    let position = text.to_lowercase().find(search).unwrap_or(0);
    let index = text
        .char_indices()
        .take_while(|(offset, _)| *offset < position)
        .count();
    text.chars()
        .skip(index.saturating_sub(30))
        .take(180)
        .collect()
}
#[derive(Debug, Clone, Default, Serialize)]
pub struct MessageCounts {
    pub unspoken: u64,
    pub queued: u64,
    pub total: u64,
    #[serde(skip)]
    pub tray_unspoken: u64,
    #[serde(skip)]
    valid_until: Option<i64>,
}
#[derive(Debug, Serialize)]
pub struct MessagePage {
    pub items: Vec<MessageSummary>,
    pub next: Option<(i64, String)>,
}

fn detail_job(conn: &Connection, id: &str) -> Result<(Job, usize, usize), String> {
    let (raw,length,presentations):(String,usize,usize)=conn.query_row("SELECT json_set(data,'$.original_text',substr(json_extract(data,'$.original_text'),1,32000),'$.mail_presentations',json('[]')),length(json_extract(data,'$.original_text')),COALESCE(json_array_length(data,'$.mail_presentations'),0) FROM jobs WHERE id=?1 AND COALESCE(json_extract(data,'$.deleted'),0)=0",[id],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).map_err(error)?;
    let mut job =
        mail_visibility::project(conn, decode(raw)?)?.ok_or("Message hidden by current policy")?;
    if job.replay_of.is_none() {
        job.playback_history = playback::history(conn, &job.id)?;
    }
    Ok((job, length, presentations))
}
fn event_page(conn: &Connection, job: &Job, offset: usize) -> Result<serde_json::Value, String> {
    let mut events = Vec::new();
    let mut presentations = Vec::new();
    let mut next = None;
    let mut page_size = 1;
    let mut bytes = 0;
    for (index, id) in job.event_ids.iter().enumerate().skip(offset) {
        let raw: Option<String> = conn
            .query_row("SELECT data FROM events WHERE id=?1", [id], |row| {
                row.get(0)
            })
            .optional()
            .map_err(error)?;
        if let Some(raw) = raw {
            let mut event: EventRecord = decode(raw)?;
            if event.source_kind.is_empty() {
                event.source_kind = conn
                    .query_row(
                        "SELECT json_extract(data,'$.kind') FROM sources WHERE id=?1",
                        [&event.source_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(error)?
                    .unwrap_or_default();
            }
            if !mail_visibility::keep_event(conn, &event)? {
                continue;
            }
            if mail_visibility::mixed_unknown(conn, &event)? {
                event.title = "需要核对的历史邮件".into();
                event.body = "部分原始成员已按邮件类型隐藏，请查看原文核对其余事项。".into();
            }
            if events.is_empty() {
                page_size = if event.source_kind == "notification" {
                    10
                } else {
                    1
                };
            }
            let size = event.body.len() + event.title.len();
            if !events.is_empty() && bytes + size > 256_000 {
                next = Some(index);
                break;
            }
            bytes += size;
            let raw:Option<String>=conn.query_row("SELECT p.value FROM jobs j,json_each(j.data,'$.mail_presentations') p WHERE j.id=?1 AND (json_extract(p.value,'$.event_id')=?2 OR ((json_extract(p.value,'$.event_id') IS NULL OR json_extract(p.value,'$.event_id')='') AND ?3=1)) LIMIT 1",params![job.id,event.id,job.event_ids.len()],|row|row.get(0)).optional().map_err(error)?;
            if let Some(raw) = raw {
                presentations.push(decode::<MailPresentation>(raw)?);
            }
            events.push(event);
            if events.len() >= page_size {
                next = (index + 1 < job.event_ids.len()).then_some(index + 1);
                break;
            }
        }
    }
    Ok(serde_json::json!({"events":events,"presentations":presentations,"next":next}))
}

impl Database {
    pub async fn message_detail(&self, id: &str) -> Result<serde_json::Value, String> {
        let id = id.to_owned();
        self.call(move|conn|{
            let (mut job,length,count)=detail_job(conn,&id)?;let page=event_page(conn,&job,0)?;
            let has_events=page["events"].as_array().is_some_and(|events|!events.is_empty());
            job.mail_presentations=serde_json::from_value(page["presentations"].clone()).map_err(error)?;
            if count==1&&job.mail_presentations.is_empty(){if let Some(raw)=conn.query_row("SELECT json_set(p.value,'$.body','') FROM jobs j,json_each(j.data,'$.mail_presentations') p WHERE j.id=?1 LIMIT 1",[&job.id],|row|row.get::<_,String>(0)).optional().map_err(error)?{job.mail_presentations.push(decode(raw)?);}}
            if has_events{job.original_text.clear();}
            let mut value=serde_json::to_value(&job).map_err(error)?;value["original_available"]=serde_json::json!(length>0);value["presentation_count"]=serde_json::json!(count);value["detail_loaded"]=serde_json::json!(true);
            Ok(serde_json::json!({"job":value,"events":page["events"],"events_next":page["next"],"original_next":if !has_events&&length>32000{Some(32000)}else{None},"revision":job.updated_at}))
        }).await
    }
    pub async fn message_event_page(
        &self,
        id: &str,
        offset: usize,
        revision: i64,
    ) -> Result<serde_json::Value, String> {
        let id = id.to_owned();
        self.call(move |conn| {
            let (job, _, _) = detail_job(conn, &id)?;
            if job.updated_at != revision {
                return Err("CONTENT_CHANGED".into());
            }
            if offset > job.event_ids.len() {
                return Err("Invalid source cursor".into());
            }
            event_page(conn, &job, offset)
        })
        .await
    }
    pub async fn message_text(
        &self,
        id: &str,
        offset: usize,
        revision: i64,
    ) -> Result<serde_json::Value, String> {
        let id = id.to_owned();
        self.call(move|conn|{let (job,_,_)=detail_job(conn,&id)?;if job.updated_at!=revision{return Err("CONTENT_CHANGED".into());}
            let text:String=conn.query_row("SELECT substr(json_extract(data,'$.original_text'),?2,32001) FROM jobs WHERE id=?1",params![id,offset.saturating_add(1)],|row|row.get(0)).map_err(error)?;
            let more=text.chars().count()>32000;Ok(serde_json::json!({"text":text.chars().take(32000).collect::<String>(),"next":if more{Some(offset+32000)}else{None},"revision":revision}))
        }).await
    }
    pub async fn messages(&self, query: MessageQuery) -> Result<MessagePage, String> {
        let limit = query.limit.unwrap_or(50);
        if !(1..=100).contains(&limit)
            || query
                .search
                .as_ref()
                .is_some_and(|value| value.chars().count() > 256)
            || query.view.as_ref().is_some_and(|view| {
                !matches!(view.as_str(), "pending" | "unhandled" | "history" | "all")
            })
        {
            return Err("Invalid message query bounds".into());
        }
        self.call(move|conn| {
            let search_raw = query.search.as_deref().unwrap_or("").trim().to_string();
            let search = search_raw.to_lowercase();
            let fts_expr = search::fts_trigram_query(&search_raw);
            let like_expr = (!search.is_empty() && fts_expr.is_none())
                .then(|| search::like_substring_pattern(&search_raw));
            let mut statement = if fts_expr.is_some() {
                conn.prepare("SELECT data FROM jobs WHERE COALESCE(json_extract(data,'$.deleted'),0)=0
                AND json_extract(data,'$.replay_of') IS NULL
                AND NOT EXISTS(SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id)
                AND jobs.id IN (SELECT job_id FROM jobs_fts WHERE jobs_fts MATCH ?8)
                AND (?1 IS NULL OR source_id=?1 OR EXISTS(SELECT 1 FROM events e, json_each(jobs.data,'$.event_ids') ids WHERE ids.value=e.id AND e.source_id=?1)) AND (?2 IS NULL OR status=?2)
                AND (?3 IS NULL OR COALESCE(json_extract(data,'$.handled'),0)=?3)
                AND (?4 IS NULL OR COALESCE(json_extract(data,'$.archived'),0)=?4)
                AND (?5 IS NULL OR created_at<?5 OR (created_at=?5 AND id<?6))
                AND (?7 IS NULL OR ?7='all' OR (?7='unhandled' AND COALESCE(json_extract(data,'$.handled'),0)=0)
                    OR (?7='history' AND status IN ('completed','failed','interrupted','skipped','expired','cancelled'))
                    OR (?7='pending' AND COALESCE(json_extract(data,'$.handled'),0)=0 AND status IN ('pending_summary','queued','synthesizing','playing','paused','failed','interrupted')))
                ORDER BY created_at DESC,id DESC LIMIT 128").map_err(error)?
            } else if like_expr.is_some() {
                conn.prepare("SELECT data FROM jobs WHERE COALESCE(json_extract(data,'$.deleted'),0)=0
                AND json_extract(data,'$.replay_of') IS NULL
                AND NOT EXISTS(SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id)
                AND jobs.id IN (SELECT job_id FROM jobs_fts WHERE lower(content) LIKE ?8 ESCAPE '\\')
                AND (?1 IS NULL OR source_id=?1 OR EXISTS(SELECT 1 FROM events e, json_each(jobs.data,'$.event_ids') ids WHERE ids.value=e.id AND e.source_id=?1)) AND (?2 IS NULL OR status=?2)
                AND (?3 IS NULL OR COALESCE(json_extract(data,'$.handled'),0)=?3)
                AND (?4 IS NULL OR COALESCE(json_extract(data,'$.archived'),0)=?4)
                AND (?5 IS NULL OR created_at<?5 OR (created_at=?5 AND id<?6))
                AND (?7 IS NULL OR ?7='all' OR (?7='unhandled' AND COALESCE(json_extract(data,'$.handled'),0)=0)
                    OR (?7='history' AND status IN ('completed','failed','interrupted','skipped','expired','cancelled'))
                    OR (?7='pending' AND COALESCE(json_extract(data,'$.handled'),0)=0 AND status IN ('pending_summary','queued','synthesizing','playing','paused','failed','interrupted')))
                ORDER BY created_at DESC,id DESC LIMIT 128").map_err(error)?
            } else {
                conn.prepare("SELECT data FROM jobs WHERE COALESCE(json_extract(data,'$.deleted'),0)=0
                AND json_extract(data,'$.replay_of') IS NULL
                AND NOT EXISTS(SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id)
                AND (?8 IS NULL OR 1=1)
                AND (?1 IS NULL OR source_id=?1 OR EXISTS(SELECT 1 FROM events e, json_each(jobs.data,'$.event_ids') ids WHERE ids.value=e.id AND e.source_id=?1)) AND (?2 IS NULL OR status=?2)
                AND (?3 IS NULL OR COALESCE(json_extract(data,'$.handled'),0)=?3)
                AND (?4 IS NULL OR COALESCE(json_extract(data,'$.archived'),0)=?4)
                AND (?5 IS NULL OR created_at<?5 OR (created_at=?5 AND id<?6))
                AND (?7 IS NULL OR ?7='all' OR (?7='unhandled' AND COALESCE(json_extract(data,'$.handled'),0)=0)
                    OR (?7='history' AND status IN ('completed','failed','interrupted','skipped','expired','cancelled'))
                    OR (?7='pending' AND COALESCE(json_extract(data,'$.handled'),0)=0 AND status IN ('pending_summary','queued','synthesizing','playing','paused','failed','interrupted')))
                ORDER BY created_at DESC,id DESC LIMIT 128").map_err(error)?
            };
            let search_param = fts_expr.or(like_expr);
            let mut cursor=query.before.clone();let mut jobs=Vec::new();let mut scanned=0;let mut exhausted=false;
            let max_scan = if search.is_empty() { 1024 } else { 4096 };
            while jobs.len()<=limit && scanned<max_scan {
                let rows=statement.query_map(params![query.source_id,query.status,query.handled,query.archived,cursor.as_ref().map(|c|c.0),cursor.as_ref().map(|c|c.1.as_str()),query.view,search_param.as_deref()],|row|row.get::<_,String>(0)).map_err(error)?;
                let mut count=0;
                for raw in rows {
                    let job:Job=decode(raw.map_err(error)?)?;count+=1;
                    scanned+=1;cursor=Some((job.created_at,job.id.clone()));
                    if let Some(job)=mail_visibility::project(conn,job)? {
                        let text=format!("{} {} {}",job.title,job.text,job.source_name);
                        let mut matched=search.is_empty() || text.to_lowercase().contains(&search);
                        let mut matched_excerpt=if matched&&!search.is_empty(){Some(excerpt(&text,&search))}else{None};
                        if !matched {
                            for event_id in mail_visibility::visible_event_ids(conn,&job)? {
                                let raw:Option<String>=conn.query_row("SELECT data FROM events WHERE id=?1",[event_id],|row|row.get(0)).optional().map_err(error)?;
                                if let Some(raw)=raw {let event:EventRecord=decode(raw)?;let text=format!("{} {} {}",event.title,event.body,event.source);if !mail_visibility::mixed_unknown(conn,&event)? && text.to_lowercase().contains(&search){matched=true;matched_excerpt=Some(excerpt(&text,&search));break;}}
                            }
                        }
                        if matched{jobs.push(MessageSummary::from_job(job,matched_excerpt)?);if jobs.len()>limit{break;}}
                    }
                }
                if count<128{exhausted=true;break;}
            }
            let more=jobs.len()>limit;jobs.truncate(limit);
            let next=if more{jobs.last().map(|job|(job.created_at,job.id.clone()))}else if !exhausted{cursor}else{None};
            Ok(MessagePage{items:jobs,next})
        }).await
    }
    pub async fn message_rows(&self, ids: Vec<String>) -> Result<Vec<MessageSummary>, String> {
        self.call(move |conn| {
            let mut items = Vec::new();
            for id in ids {
                if let Ok(job) = job_from(conn, &id) {
                    if !job.deleted {
                        if let Some(job) = mail_visibility::project(conn, job)? {
                            items.push(MessageSummary::from_job(job, None)?);
                        }
                    }
                }
            }
            Ok(items)
        })
        .await
    }
    pub async fn message_counts(&self) -> Result<MessageCounts, String> {
        let cache = self.message_counts_cache.clone();
        self.call(move|conn|{
            let version=(conn.total_changes(),conn.query_row("PRAGMA data_version",[],|row|row.get::<_,i64>(0)).map_err(error)?);
            if let Some((saved,counts))=cache.lock().unwrap_or_else(|error|error.into_inner()).as_ref(){if *saved==version&&counts.valid_until.is_none_or(|expiry|expiry>now_ms()){return Ok(counts.clone());}}
            let mut statement=conn.prepare("SELECT data FROM jobs WHERE COALESCE(json_extract(data,'$.deleted'),0)=0 AND json_extract(data,'$.replay_of') IS NULL AND NOT EXISTS(SELECT 1 FROM briefing_members bm WHERE bm.original_job_id=jobs.id)").map_err(error)?;
            let rows=statement.query_map([],|row|row.get::<_,String>(0)).map_err(error)?;let mut counts=MessageCounts::default();
            for row in rows{let job:Job=decode(row.map_err(error)?)?;if let Some(job)=mail_visibility::project(conn,job)?{counts.total+=1;if !job.handled&&!matches!(job.status.as_str(),"completed"|"cancelled"|"skipped"|"expired")&&job.expires_at.is_none_or(|expiry|expiry>now_ms()){counts.tray_unspoken+=1;if let Some(expiry)=job.expires_at{counts.valid_until=Some(counts.valid_until.map_or(expiry,|previous|previous.min(expiry)));}}
            if matches!(job.status.as_str(),"pending_summary"|"queued"|"synthesizing"){counts.queued+=1;}
            if !job.handled&&matches!(job.status.as_str(),"pending_summary"|"queued"|"synthesizing"|"playing"|"paused"|"failed"|"interrupted"){counts.unspoken+=1;}}}
            *cache.lock().unwrap_or_else(|error|error.into_inner())=Some((version,counts.clone()));Ok(counts)
        }).await
    }
    pub async fn last_completed_spoken_job(&self) -> Result<Option<String>, String> {
        self.call(|conn| {
            conn.query_row(
                "SELECT id FROM jobs WHERE status='completed' AND COALESCE(json_extract(data,'$.deleted'),0)=0 AND json_extract(data,'$.replay_of') IS NULL AND length(trim(COALESCE(json_extract(data,'$.text'),'')))>0 ORDER BY COALESCE(json_extract(data,'$.updated_at'),created_at) DESC, id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(error)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn stable_pages_do_not_duplicate_equal_timestamps_or_return_originals() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("fixture.sqlite")).unwrap();
        let source = Source {
            revision: 0,
            id: "fixture".into(),
            name: "Fixture".into(),
            kind: "webhook".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 1,
        };
        db.save_source(&source, None).await.unwrap();
        for index in 0..7 {
            let (job, _) = db
                .ingest(
                    source.clone(),
                    Incoming {
                        text: format!("private-original-{index}"),
                        ..Default::default()
                    },
                    "speak".into(),
                    Some(format!("key-{index}")),
                    0,
                )
                .await
                .unwrap();
            db.call(move|conn| {conn.execute("UPDATE jobs SET created_at=10,data=json_set(data,'$.created_at',10) WHERE id=?1",[job.id]).map_err(error)?;Ok(())}).await.unwrap();
        }
        let mut cursor = None;
        let mut ids = std::collections::HashSet::new();
        loop {
            let page = db
                .messages(MessageQuery {
                    limit: Some(2),
                    before: cursor,
                    ..Default::default()
                })
                .await
                .unwrap();
            for item in &page.items {
                assert!(ids.insert(item.id.clone()));
            }
            let value = serde_json::to_value(&page).unwrap();
            assert!(value["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row.get("original_text").is_none()));
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(ids.len(), 7);
        assert!(db
            .messages(MessageQuery {
                limit: Some(101),
                ..Default::default()
            })
            .await
            .is_err());
    }
    #[tokio::test]
    async fn list_matches_the_existing_parent_projection_after_briefing_grouping() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("fixture.sqlite")).unwrap();
        let source = Source {
            revision: 0,
            id: "grouped".into(),
            name: "Fixture".into(),
            kind: "webhook".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: true,
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 1,
        };
        db.save_source(&source, None).await.unwrap();
        for index in 0..2 {
            db.ingest(
                source.clone(),
                Incoming {
                    body: format!("Group fixture {index}"),
                    ..Default::default()
                },
                "event".into(),
                Some(format!("fixture-{index}")),
                0,
            )
            .await
            .unwrap();
        }
        db.begin_backlog().await.unwrap();
        db.prepare_briefings().await.unwrap();
        let existing: std::collections::HashSet<_> = db
            .jobs()
            .await
            .unwrap()
            .into_iter()
            .map(|job| job.id)
            .collect();
        let listed: std::collections::HashSet<_> = db
            .messages(MessageQuery::default())
            .await
            .unwrap()
            .items
            .into_iter()
            .map(|job| job.id)
            .collect();
        assert_eq!(listed, existing);
    }

    #[tokio::test]
    async fn counts_invalidate_and_large_originals_are_only_returned_on_demand() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("fixture.sqlite")).unwrap();
        let source = Source {
            revision: 0,
            id: "fixture".into(),
            name: "Fixture".into(),
            kind: "webhook".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 1,
        };
        db.save_source(&source, None).await.unwrap();
        assert_eq!(db.message_counts().await.unwrap().total, 0);
        let (job, _) = db
            .ingest(
                source,
                Incoming {
                    text: "Fixture".into(),
                    ..Default::default()
                },
                "speak".into(),
                None,
                0,
            )
            .await
            .unwrap();
        assert_eq!(db.message_counts().await.unwrap().unspoken, 1);
        let large = "原文🙂".repeat(150000);
        let id = job.id.clone();
        let event = job.event_ids[0].clone();
        let body = large.clone();
        db.call(move|conn|{conn.execute("UPDATE jobs SET data=json_set(data,'$.kind','event','$.original_text',?2) WHERE id=?1",params![id,body]).map_err(error)?;conn.execute("UPDATE events SET data=json_set(data,'$.body',?2) WHERE id=?1",params![event,body]).map_err(error)?;Ok(())}).await.unwrap();
        let rows = db.messages(MessageQuery::default()).await.unwrap();
        let encoded = serde_json::to_string(&rows).unwrap();
        assert!(encoded.len() < 12000);
        assert!(!encoded.contains("original_text"));
        assert!(!rows.items[0].detail_loaded);
        let detail = db.message_detail(&job.id).await.unwrap();
        assert_eq!(detail["job"]["original_text"], "");
        assert_eq!(detail["events"][0]["body"], large);
        let mut frames = crate::control::protocol::ResponseFrames::new(
            &serde_json::json!({"jsonrpc":"2.0","id":1,"result":detail}),
        )
        .unwrap();
        assert!(frames.chunked());
        let mut decoder = crate::control::protocol::ResponseDecoder::default();
        let mut decoded = None;
        while let Some(frame) = frames.next() {
            if let Some(value) = decoder.accept(frame).unwrap() {
                decoded = Some(value);
            }
        }
        assert_eq!(decoded.unwrap()["result"]["events"][0]["body"], large);
        db.mark_handled(&job.id, true).await.unwrap();
        assert_eq!(db.message_counts().await.unwrap().unspoken, 0);
        db.edit_job(&job.id, |job| {
            job.event_ids.clear();
            Ok(())
        })
        .await
        .unwrap();
        let detail = db.message_detail(&job.id).await.unwrap();
        let revision = detail["revision"].as_i64().unwrap();
        let mut original = detail["job"]["original_text"].as_str().unwrap().to_owned();
        let mut next = detail["original_next"].as_u64();
        while let Some(offset) = next {
            let page = db
                .message_text(&job.id, offset as usize, revision)
                .await
                .unwrap();
            original.push_str(page["text"].as_str().unwrap());
            next = page["next"].as_u64();
        }
        assert_eq!(original, large);
        let id = job.id.clone();
        db.call(move |conn| {
            conn.execute(
                "UPDATE jobs SET data=json_set(data,'$.updated_at',?2) WHERE id=?1",
                params![id, revision + 100],
            )
            .map_err(error)?;
            Ok(())
        })
        .await
        .unwrap();
        assert!(db
            .message_text(&job.id, 32000, revision)
            .await
            .unwrap_err()
            .starts_with("CONTENT_CHANGED"));
    }
}
