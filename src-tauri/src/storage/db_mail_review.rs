use super::*;
use crate::{
    domain::mail_review::{identity, Analysis, ReviewItem, ReviewRun},
    integrations::mail::MailMessage,
};

pub(super) fn initialize(conn: &Connection) -> Result<(), String> {
    conn.execute_batch("CREATE TABLE IF NOT EXISTS mail_ledger(key TEXT PRIMARY KEY,account TEXT NOT NULL,mailbox TEXT NOT NULL,uid_validity INTEGER NOT NULL,uid INTEGER NOT NULL,message_json TEXT,analysis_state TEXT NOT NULL DEFAULT 'pending',analysis_json TEXT,error TEXT,summary_owner TEXT,claimed_run TEXT,notification_job TEXT,notification_snapshot TEXT,reminded_at INTEGER,synced_at INTEGER);
    CREATE UNIQUE INDEX IF NOT EXISTS mail_identity ON mail_ledger(account,mailbox,uid_validity,uid);
    CREATE TABLE IF NOT EXISTS mail_reviews(id TEXT PRIMARY KEY,source_id TEXT NOT NULL,created_at INTEGER NOT NULL,data TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS mail_review_members(run_id TEXT NOT NULL,key TEXT NOT NULL,PRIMARY KEY(run_id,key),FOREIGN KEY(run_id) REFERENCES mail_reviews(id) ON DELETE CASCADE);").map_err(error)?;
    conn.execute_batch("CREATE TABLE IF NOT EXISTS mail_review_started(run_id TEXT PRIMARY KEY,started_at INTEGER NOT NULL,FOREIGN KEY(run_id) REFERENCES mail_reviews(id) ON DELETE CASCADE);").map_err(error)?;
    migrate_body_columns(conn)?;
    initialize_language_cache(conn)
}
fn migrate_body_columns(conn: &Connection) -> Result<(), String> {
    let columns = {
        let mut q = conn
            .prepare("PRAGMA table_info(mail_ledger)")
            .map_err(error)?;
        let rows = q.query_map([], |r| r.get::<_, String>(1)).map_err(error)?;
        rows.collect::<Result<std::collections::HashSet<_>, _>>()
            .map_err(error)?
    };
    for (name, definition) in [
        ("header_json", "TEXT"),
        ("body_state", "TEXT NOT NULL DEFAULT 'not_loaded'"),
        ("body_error", "TEXT"),
    ] {
        if !columns.contains(name) {
            conn.execute_batch(&format!(
                "ALTER TABLE mail_ledger ADD COLUMN {name} {definition}"
            ))
            .map_err(error)?;
        }
    }
    conn.execute("UPDATE mail_ledger SET header_json=json_set(message_json,'$.body',''),body_state='loaded' WHERE message_json IS NOT NULL AND header_json IS NULL",[]).map_err(error)?;
    conn.execute("UPDATE mail_ledger SET body_state='expired' WHERE analysis_state='expired' AND message_json IS NULL AND body_state='not_loaded'",[]).map_err(error)?;
    Ok(())
}
fn body_state(message: &MailMessage) -> &'static str {
    if message.body.starts_with("[No readable text body.") {
        "no_text"
    } else if message.body.starts_with("[Text body could not be decoded.") {
        "unreadable"
    } else {
        "loaded"
    }
}
type ItemRow = (
    String,
    u32,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<String>,
    String,
    Option<String>,
);
fn item(row: &rusqlite::Row) -> rusqlite::Result<ItemRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
        row.get(11)?,
    ))
}
fn decoded(row: ItemRow) -> Result<ReviewItem, String> {
    let mut item = ReviewItem {
        key: row.0,
        uid: row.1,
        state: row.2,
        message: row.3.map(decode).transpose()?,
        analysis: row.4.and_then(|raw| decode(raw).ok()),
        error: row.5,
        summary_owner: row.6,
        notification_job: row.7,
        reminded_at: row.8,
        header: row.9.map(decode).transpose()?,
        body_state: row.10,
        body_error: row.11,
    };
    if let Some(analysis) = &mut item.analysis {
        if crate::domain::mail_policy::is_verification_mail(
            analysis,
            item.message.as_ref().or(item.header.as_ref()),
        ) {
            analysis.category = "low".into();
            analysis.summary = if analysis.output_language == "en" {
                "Historical verification code notification; it will not be copied automatically."
            } else {
                "历史验证码通知，不会自动复制。"
            }
            .into();
            analysis.purpose = Some(crate::domain::mail_policy::Purpose {
                kind: "verification_code".into(),
                evidence: analysis.evidence.clone(),
                substantive_notice: false,
            });
        }
    }
    Ok(item)
}
const COLUMNS:&str="l.key,l.uid,l.analysis_state,l.message_json,l.analysis_json,l.error,l.summary_owner,l.notification_job,l.reminded_at,l.header_json,l.body_state,l.body_error";
impl Database {
    #[cfg(test)]
    pub async fn create_review(&self, run: ReviewRun, uids: Vec<u32>) -> Result<(), String> {
        self.call(move|c|{
        let tx=c.transaction().map_err(error)?;
        tx.execute("INSERT INTO mail_reviews(id,source_id,created_at,data) VALUES(?1,?2,?3,?4)",params![run.id,run.source_id,run.created_at,encode(&run)?]).map_err(error)?;
        for uid in uids {let key=identity(&run.account,&run.mailbox,run.uid_validity,uid);tx.execute("INSERT OR IGNORE INTO mail_ledger(key,account,mailbox,uid_validity,uid) VALUES(?1,?2,?3,?4,?5)",params![key,run.account,run.mailbox,run.uid_validity,uid]).map_err(error)?;tx.execute("INSERT OR IGNORE INTO mail_review_members(run_id,key) VALUES(?1,?2)",params![run.id,key]).map_err(error)?;}
        tx.commit().map_err(error)
    }).await
    }
    pub async fn review(&self, id: &str) -> Result<ReviewRun, String> {
        let id = id.to_owned();
        self.call(move |c| {
            let raw: String = c
                .query_row("SELECT data FROM mail_reviews WHERE id=?1", [id], |r| {
                    r.get(0)
                })
                .map_err(error)?;
            decode(raw)
        })
        .await
    }
    #[cfg(test)]
    pub async fn reviews(&self) -> Result<Vec<ReviewRun>, String> {
        self.call(|c| {
            list_json(
                c,
                "SELECT data FROM mail_reviews ORDER BY (json_extract(data,'$.state') IN ('running','queued')) DESC, created_at DESC, id DESC LIMIT 50",
            )
        })
        .await
    }
    pub async fn update_review(&self, mut run: ReviewRun) -> Result<(), String> {
        run.updated_at = now_ms();
        self.call(move |c| {
            let old: String = c
                .query_row(
                    "SELECT data FROM mail_reviews WHERE id=?1",
                    [&run.id],
                    |r| r.get(0),
                )
                .map_err(error)?;
            let current: ReviewRun = decode(old)?;
            if current.attempt != run.attempt {
                return Ok(());
            }
            if current.state == "cancelled" {
                run.state = "cancelled".into();
            }
            c.execute(
                "UPDATE mail_reviews SET data=?2 WHERE id=?1",
                params![run.id, encode(&run)?],
            )
            .map_err(error)?;
            Ok(())
        })
        .await
    }
    pub async fn queue_review(&self, id: &str) -> Result<(), String> {
        let id = id.to_owned();
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            let raw: String = tx
                .query_row("SELECT data FROM mail_reviews WHERE id=?1", [&id], |r| {
                    r.get(0)
                })
                .map_err(error)?;
            let mut run: ReviewRun = decode(raw)?;
            if matches!(run.state.as_str(), "queued" | "running") {
                return Err("这次回顾正在运行".into());
            }
            let (total,usable):(usize,usize)=tx.query_row("SELECT COUNT(*),COALESCE(SUM(l.analysis_state='done' AND l.analysis_json IS NOT NULL),0) FROM mail_review_members m JOIN mail_review_localized l ON l.key=m.key AND l.run_id=m.run_id WHERE m.run_id=?1",[&id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(error)?;
            if total==usable{return Err("没有新增邮件，已复用上次结果".into());}
            tx.execute("INSERT OR IGNORE INTO mail_review_result_pending(run_id) VALUES(?1)",[&id]).map_err(error)?;
            tx.execute("INSERT OR IGNORE INTO mail_review_started(run_id,started_at) VALUES(?1,?2)",params![id,now_ms()]).map_err(error)?;
            run.state = "queued".into();
            run.attempt = uuid::Uuid::new_v4().to_string();
            run.error = None;
            run.updated_at = now_ms();
            tx.execute(
                "UPDATE mail_reviews SET data=?2 WHERE id=?1",
                params![id, encode(&run)?],
            )
            .map_err(error)?;
            tx.commit().map_err(error)
        })
        .await
    }
    pub async fn review_page(
        &self,
        id: &str,
        before: Option<u32>,
        category: Option<String>,
    ) -> Result<Vec<ReviewItem>, String> {
        let id = id.to_owned();
        self.call(move|c|{
            let mut q=c.prepare(&format!("SELECT {COLUMNS} FROM mail_review_members m JOIN mail_review_localized l ON l.key=m.key AND l.run_id=m.run_id WHERE m.run_id=?1 AND (?2 IS NULL OR l.uid<?2) ORDER BY l.uid DESC")).map_err(error)?;
            let rows=q.query_map(params![id,before],item).map_err(error)?;
            let mut visible=Vec::new();
            for row in rows {
                let item=decoded(row.map_err(error)?)?;
                if category.as_ref().is_some_and(|category|item.analysis.as_ref().is_none_or(|a|&a.category!=category)){continue;}
                if !mail_visibility::promotion_key(c,&item.key)? && crate::domain::mail_policy::show_in_main(item.analysis.as_ref(),item.message.as_ref().or(item.header.as_ref())) {visible.push(item);}
                if visible.len()==51 {break;}
            }
            Ok(visible)
        }).await
    }
    pub async fn cache_mail(
        &self,
        account: &str,
        mailbox: &str,
        validity: u32,
        message: MailMessage,
    ) -> Result<String, String> {
        let account = account.to_owned();
        let mailbox = mailbox.to_owned();
        let key = identity(&account, &mailbox, validity, message.uid);
        let result = key.clone();
        self.call(move|c|{let mut header=message.clone();header.body.clear();c.execute("INSERT INTO mail_ledger(key,account,mailbox,uid_validity,uid,message_json,header_json,body_state,synced_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(key) DO UPDATE SET message_json=excluded.message_json,header_json=excluded.header_json,body_state=excluded.body_state,body_error=NULL,synced_at=excluded.synced_at",params![key,account,mailbox,validity,message.uid,encode(&message)?,encode(&header)?,body_state(&message),now_ms()]).map_err(error)?;Ok(())}).await?;
        Ok(result)
    }
    pub async fn claim_mail(&self, key: &str, run_id: &str) -> Result<bool, String> {
        let key = key.to_owned();
        let run = run_id.to_owned();
        self.call(move|c|c.execute("UPDATE mail_ledger SET analysis_state='working',claimed_run=?2,error=NULL WHERE key=?1 AND (message_json IS NOT NULL OR header_json IS NOT NULL) AND analysis_state IN ('pending','failed')",params![key,run]).map(|n|n==1).map_err(error)).await
    }
    pub async fn finish_mail(
        &self,
        key: &str,
        run_id: &str,
        result: Result<Analysis, String>,
    ) -> Result<(), String> {
        let key = key.to_owned();
        let run = run_id.to_owned();
        self.call(move|c|{let tx=c.transaction().map_err(error)?;let analysis=result.as_ref().ok().cloned();let (state,value,failure)=match result {Ok(value)=>("done",Some(encode(&value)?),None),Err(e)=>("failed",None,Some(e))};let updated=tx.execute("UPDATE mail_ledger SET analysis_state=?3,analysis_json=?4,error=?5,summary_owner=CASE WHEN ?3='done' THEN COALESCE(summary_owner,?2) ELSE summary_owner END,claimed_run=NULL WHERE key=?1 AND claimed_run=?2",params![key,run,state,value,failure]).map_err(error)?;if updated>0{if let Some(analysis)=analysis{let raw:Option<String>=tx.query_row("SELECT COALESCE(message_json,header_json) FROM mail_ledger WHERE key=?1",[&key],|r|r.get(0)).map_err(error)?;let mail=raw.map(decode).transpose()?;mail_visibility::remember(&tx,&key,&analysis,mail.as_ref())?;}}tx.commit().map_err(error)}).await
    }
    pub async fn fail_unread_mail(&self, key: &str, message: &str) -> Result<(), String> {
        let key = key.to_owned();
        let message = message.to_owned();
        self.call(move|c|{c.execute("UPDATE mail_ledger SET analysis_state='failed',error=?2 WHERE key=?1 AND analysis_state IN ('pending','failed')",params![key,message]).map_err(error)?;Ok(())}).await
    }
    pub async fn cancel_review(&self, id: &str) -> Result<(), String> {
        let mut run = self.review(id).await?;
        run.state = "cancelled".into();
        self.update_review(run).await
    }
    pub async fn recover_reviews(&self) -> Result<(), String> {
        self.call(|c|{c.execute("UPDATE mail_ledger SET analysis_state='failed',error='上次分析中断，可重试',claimed_run=NULL WHERE analysis_state='working'",[]).map_err(error)?;let runs:Vec<ReviewRun>=list_json(c,"SELECT data FROM mail_reviews")?;for mut run in runs {if matches!(run.state.as_str(),"running"|"queued"){run.state="interrupted".into();run.error=Some("上次回顾中断，点击重试继续；已完成项不会重复分析".into());c.execute("UPDATE mail_reviews SET data=?2 WHERE id=?1",params![run.id,encode(&run)?]).map_err(error)?;}}Ok(())}).await
    }
}

impl Database {
    pub async fn review_queue(&self, id: &str) -> Result<Vec<(String, u32, String, bool)>, String> {
        let id = id.to_owned();
        self.call(move|c|{let mut q=c.prepare("SELECT l.key,l.uid,l.analysis_state,l.message_json IS NOT NULL FROM mail_review_members m JOIN mail_review_localized l ON l.key=m.key AND l.run_id=m.run_id WHERE m.run_id=?1 ORDER BY l.uid").map_err(error)?;let rows=q.query_map([id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(error)?;rows.collect::<Result<_,_>>().map_err(error)}).await
    }
    pub async fn review_item(&self, key: &str) -> Result<ReviewItem, String> {
        let key = key.to_owned();
        self.call(move |c| {
            let raw = c
                .query_row(
                    &format!("SELECT {COLUMNS} FROM mail_ledger l WHERE key=?1"),
                    [key],
                    item,
                )
                .map_err(error)?;
            decoded(raw)
        })
        .await
    }
    pub async fn review_counts(&self, id: &str) -> Result<(usize, usize, usize), String> {
        let id = id.to_owned();
        self.call(move|c|c.query_row("SELECT COUNT(*),COALESCE(SUM(l.analysis_state IN ('done','expired')),0),COALESCE(SUM(l.analysis_state='failed'),0) FROM mail_review_members m JOIN mail_review_localized l ON l.key=m.key AND l.run_id=m.run_id WHERE m.run_id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(error)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(id: &str, account: &str, validity: u32, total: usize) -> ReviewRun {
        ReviewRun {
            output_language: "zh".into(),
            id: id.into(),
            source_id: "mail".into(),
            source_name: "Fixture".into(),
            account_label: "fixture@example.com".into(),
            from: "2026-10-01".into(),
            through: "2026-10-07".into(),
            account: account.into(),
            mailbox: "INBOX".into(),
            uid_validity: validity,
            state: "ready".into(),
            total,
            completed: 0,
            failed: 0,
            error: None,
            created_at: now_ms(),
            updated_at: now_ms(),
            attempt: String::new(),
            model: String::new(),
        }
    }
    fn message(uid: u32) -> MailMessage {
        MailMessage {
            uid,
            subject: "Review request".into(),
            from: "fixture@example.com".into(),
            date: "2026-10-03".into(),
            body: "Please reply by 2026-10-10.".into(),
        }
    }
    fn analysis() -> Analysis {
        Analysis {
            presentation: Some(crate::domain::model::MailPresentation {
                event_id: String::new(),
                title: "Fixture".into(),
                sender: "Fixture sender".into(),
                body: "Fixture body".into(),
            }),
            output_language: "zh".into(),
            purpose: None,
            verification: None,
            basis: "body".into(),
            fallback_reason: None,
            category: "action".into(),
            summary: "请回复".into(),
            reason: "原文请求回复".into(),
            evidence: "Please reply".into(),
            deadline: Some("2026-10-10".into()),
        }
    }
    #[tokio::test]
    async fn overlapping_ranges_share_successes_failures_retry_and_new_replies_are_independent() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("db")).unwrap();
        db.set_meta("mail_cursor:live", "unchanged").await.unwrap();
        db.create_review(run("a", "account", 10, 2), vec![1, 2])
            .await
            .unwrap();
        db.create_review(run("b", "account", 10, 3), vec![1, 2, 3])
            .await
            .unwrap();
        let key = db
            .cache_mail("account", "INBOX", 10, message(1))
            .await
            .unwrap();
        assert!(db.claim_mail(&key, "a").await.unwrap());
        assert!(!db.claim_mail(&key, "b").await.unwrap());
        db.finish_mail(&key, "a", Err("fixture failure".into()))
            .await
            .unwrap();
        assert!(db.claim_mail(&key, "b").await.unwrap());
        db.finish_mail(&key, "b", Ok(analysis())).await.unwrap();
        assert!(!db.claim_mail(&key, "a").await.unwrap());
        let item = db.review_item(&key).await.unwrap();
        assert_eq!(item.summary_owner.as_deref(), Some("b"));
        assert!(item.notification_job.is_none());
        assert!(item.reminded_at.is_none());
        let reply = db
            .cache_mail("account", "INBOX", 10, message(3))
            .await
            .unwrap();
        assert!(db.claim_mail(&reply, "b").await.unwrap());
        assert_ne!(key, reply);
        let reset = db
            .cache_mail("account", "INBOX", 11, message(1))
            .await
            .unwrap();
        assert_ne!(key, reset);
        assert!(db.claim_mail(&reset, "reset").await.unwrap());
        assert_ne!(
            key,
            db.cache_mail("other", "INBOX", 10, message(1))
                .await
                .unwrap()
        );
        assert_ne!(
            key,
            db.cache_mail("account", "Archive", 10, message(1))
                .await
                .unwrap()
        );
        assert_eq!(
            db.meta("mail_cursor:live").await.unwrap().as_deref(),
            Some("unchanged")
        );
        assert!(db.jobs().await.unwrap().is_empty());
    }
    #[tokio::test]
    async fn cleared_history_cannot_be_resurrected_by_late_analysis_and_cancel_attempts_are_stable()
    {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("db")).unwrap();
        db.create_review(run("a", "account", 1, 1), vec![1])
            .await
            .unwrap();
        db.queue_review("a").await.unwrap();
        let stale = db.review("a").await.unwrap();
        db.cancel_review("a").await.unwrap();
        db.update_review(stale.clone()).await.unwrap();
        assert_eq!(db.review("a").await.unwrap().state, "cancelled");
        db.queue_review("a").await.unwrap();
        let fresh = db.review("a").await.unwrap();
        assert_ne!(stale.attempt, fresh.attempt);
        db.update_review(stale).await.unwrap();
        assert_eq!(db.review("a").await.unwrap().attempt, fresh.attempt);
        let key = db
            .cache_mail("account", "INBOX", 1, message(1))
            .await
            .unwrap();
        assert!(db.claim_mail(&key, "a").await.unwrap());
        db.clear_history().await.unwrap();
        db.finish_mail(&key, "a", Ok(analysis())).await.unwrap();
        let item = db.review_item(&key).await.unwrap();
        assert!(item.message.is_none());
        assert!(item.analysis.is_none());
        assert!(db.reviews().await.unwrap().is_empty());
    }
    #[tokio::test]
    async fn realtime_receipt_is_global_to_mail_identity_and_separate_from_history_analysis() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("db")).unwrap();
        let make = |id: &str| Source {
            revision: 0,
            id: id.into(),
            name: id.into(),
            kind: "mail".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            created_at: 1,
            config: serde_json::to_value(MailConfig {
                id: id.into(),
                host: "imap.example.com".into(),
                username: "fixture@example.com".into(),
                ..Default::default()
            })
            .unwrap(),
        };
        let first = make("first");
        let second = make("second");
        db.save_source(&first, None).await.unwrap();
        db.save_source(&second, None).await.unwrap();
        let key = db
            .cache_mail("account", "INBOX", 1, message(1))
            .await
            .unwrap();
        let input = Incoming {
            body: "Fixture body".into(),
            event_id: Some("mail-1".into()),
            mail_identity: Some(key.clone()),
            ..Default::default()
        };
        let (job, created) = db
            .ingest(first, input.clone(), "event".into(), None, 0)
            .await
            .unwrap();
        assert!(created);
        let (same, created) = db
            .ingest(second, input, "event".into(), None, 0)
            .await
            .unwrap();
        assert!(!created);
        assert_eq!(same.id, job.id);
        assert_eq!(db.jobs().await.unwrap().len(), 1);
        assert!(db.claim_mail(&key, "history").await.unwrap());
        db.finish_mail(&key, "history", Ok(analysis()))
            .await
            .unwrap();
        let mut complete = job.clone();
        complete.status = "completed".into();
        db.call(move |conn| write_job(conn, &complete))
            .await
            .unwrap();
        let item = db.review_item(&key).await.unwrap();
        assert_eq!(item.summary_owner.as_deref(), Some("history"));
        assert_eq!(item.notification_job.as_deref(), Some(job.id.as_str()));
        assert!(item.reminded_at.is_some());
        db.clear_history().await.unwrap();
        assert!(db.review_item(&key).await.unwrap().reminded_at.is_none());
    }
}

#[cfg(test)]
mod legacy_receipt_tests {
    use super::*;
    #[tokio::test]
    async fn adding_the_processing_ledger_preserves_old_idempotency_fingerprints() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("db")).unwrap();
        let source = Source {
            revision: 0,
            id: "mail".into(),
            name: "Fixture".into(),
            kind: "mail".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            created_at: 1,
            config: serde_json::to_value(MailConfig {
                id: "mail".into(),
                host: "imap.example.com".into(),
                username: "fixture@example.com".into(),
                ..Default::default()
            })
            .unwrap(),
        };
        db.save_source(&source, None).await.unwrap();
        let input = Incoming {
            body: "original mail body".into(),
            event_id: Some("legacy-key".into()),
            ..Default::default()
        };
        let (old, _) = db
            .ingest(source.clone(), input.clone(), "event".into(), None, 0)
            .await
            .unwrap();
        let key = db
            .cache_mail(
                "account",
                "INBOX",
                1,
                MailMessage {
                    uid: 1,
                    subject: "Fixture".into(),
                    from: "Fixture".into(),
                    date: String::new(),
                    body: "original mail body".into(),
                },
            )
            .await
            .unwrap();
        let mut updated = input;
        updated.mail_identity = Some(key.clone());
        let (retried, created) = db
            .ingest(source, updated, "event".into(), None, 0)
            .await
            .unwrap();
        assert!(!created);
        assert_eq!(retried.id, old.id);
        assert_eq!(
            db.review_item(&key)
                .await
                .unwrap()
                .notification_job
                .as_deref(),
            Some(old.id.as_str())
        );
    }
}

#[cfg(test)]
mod filtered_receipt_tests {
    use super::*;
    #[tokio::test]
    async fn filtered_mail_does_not_claim_a_reminder_and_block_an_allowed_source() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("db")).unwrap();
        let make = |id: &str| Source {
            revision: 0,
            id: id.into(),
            name: id.into(),
            kind: "mail".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            created_at: 1,
            config: serde_json::to_value(MailConfig {
                id: id.into(),
                host: "imap.example.com".into(),
                username: "fixture@example.com".into(),
                ..Default::default()
            })
            .unwrap(),
        };
        let mut filtered = make("filtered");
        filtered.config["exclude_keywords"] = serde_json::json!(["fixture"]);
        let allowed = make("allowed");
        db.save_source(&filtered, None).await.unwrap();
        db.save_source(&allowed, None).await.unwrap();
        let key = db
            .cache_mail(
                "account",
                "INBOX",
                1,
                MailMessage {
                    uid: 1,
                    subject: "Fixture".into(),
                    from: "fixture".into(),
                    date: String::new(),
                    body: "fixture body".into(),
                },
            )
            .await
            .unwrap();
        let input = Incoming {
            body: "fixture body".into(),
            event_id: Some("mail-1".into()),
            mail_identity: Some(key.clone()),
            ..Default::default()
        };
        let (skip, _) = db
            .ingest(filtered, input.clone(), "event".into(), None, 0)
            .await
            .unwrap();
        assert_eq!(skip.status, "skipped");
        assert!(db
            .review_item(&key)
            .await
            .unwrap()
            .notification_job
            .is_none());
        let (job, created) = db
            .ingest(allowed, input, "event".into(), None, 0)
            .await
            .unwrap();
        assert!(created);
        assert_eq!(job.status, "pending_summary");
        assert_eq!(
            db.review_item(&key)
                .await
                .unwrap()
                .notification_job
                .as_deref(),
            Some(job.id.as_str())
        );
    }
}

impl Database {
    pub async fn review_contains(&self, run: &str, key: &str) -> Result<bool, String> {
        let run = run.to_owned();
        let key = key.to_owned();
        self.call(move |c| {
            c.query_row(
                "SELECT EXISTS(SELECT 1 FROM mail_review_members WHERE run_id=?1 AND key=?2)",
                params![run, key],
                |r| r.get(0),
            )
            .map_err(error)
        })
        .await
    }
    pub async fn cache_review_headers(
        &self,
        run: ReviewRun,
        headers: Vec<MailMessage>,
        requested: Vec<u32>,
    ) -> Result<(), String> {
        self.call(move|c|{
        let tx=c.transaction().map_err(error)?;
        for uid in requested {
            let key=identity(&run.account,&run.mailbox,run.uid_validity,uid);
            if let Some(message)=headers.iter().find(|m|m.uid==uid){tx.execute("UPDATE mail_ledger SET header_json=?3,body_state=CASE WHEN body_error LIKE '标题读取失败：%' AND message_json IS NULL THEN 'not_loaded' ELSE body_state END,body_error=CASE WHEN body_error LIKE '标题读取失败：%' THEN NULL ELSE body_error END,synced_at=?4 WHERE key=?1 AND EXISTS(SELECT 1 FROM mail_review_members WHERE run_id=?2 AND key=?1)",params![key,run.id,encode(message)?,now_ms()]).map_err(error)?;}
            else {tx.execute("UPDATE mail_ledger SET body_state='missing',body_error='邮件已从服务器移除' WHERE key=?1 AND message_json IS NULL AND EXISTS(SELECT 1 FROM mail_review_members WHERE run_id=?2 AND key=?1)",params![key,run.id]).map_err(error)?;}
        }
        tx.commit().map_err(error)
    }).await
    }
    pub async fn set_review_body(
        &self,
        run: &str,
        key: &str,
        result: Result<Option<MailMessage>, String>,
    ) -> Result<(), String> {
        let run = run.to_owned();
        let key = key.to_owned();
        self.call(move|c|{
        let tx=c.transaction().map_err(error)?;let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM mail_review_members WHERE run_id=?1 AND key=?2)",params![run,key],|r|r.get(0)).map_err(error)?;if !exists{return Err("回顾记录已清理，停止加载".into());}
        match result {
            Ok(Some(message))=>{let mut header=message.clone();header.body.clear();tx.execute("UPDATE mail_ledger SET message_json=?2,header_json=?3,body_state=?4,body_error=NULL,synced_at=?5 WHERE key=?1",params![key,encode(&message)?,encode(&header)?,body_state(&message),now_ms()]).map_err(error)?;},
            Ok(None)=>{tx.execute("UPDATE mail_ledger SET body_state='missing',body_error='邮件已从服务器移除' WHERE key=?1",[key]).map_err(error)?;},
            Err(failure)=>{tx.execute("UPDATE mail_ledger SET body_state='failed',body_error=?2 WHERE key=?1 AND message_json IS NULL",params![key,failure]).map_err(error)?;}
        }
        tx.commit().map_err(error)
    }).await
    }
}

#[cfg(test)]
mod body_loading_tests {
    use super::*;
    #[tokio::test]
    async fn metadata_and_on_demand_body_are_independent_of_analysis_and_cursor() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let run = ReviewRun {
            output_language: "zh".into(),
            id: "body-run".into(),
            source_id: "mail".into(),
            source_name: "Fixture".into(),
            account_label: "fixture".into(),
            from: "2026-10-01".into(),
            through: "2026-10-15".into(),
            account: "account".into(),
            mailbox: "INBOX".into(),
            uid_validity: 10,
            state: "ready".into(),
            total: 1,
            completed: 0,
            failed: 0,
            error: None,
            created_at: 1,
            updated_at: 1,
            attempt: String::new(),
            model: String::new(),
        };
        db.create_review(run.clone(), vec![82]).await.unwrap();
        db.set_meta("mail_cursor:fixture", "unchanged")
            .await
            .unwrap();
        let mut header = MailMessage {
            uid: 82,
            subject: "真实标题".into(),
            from: "sender@example.test".into(),
            date: "2026-10-15".into(),
            body: String::new(),
        };
        db.cache_review_headers(run.clone(), vec![header.clone()], vec![82])
            .await
            .unwrap();
        let key = identity("account", "INBOX", 10, 82);
        let item = db.review_item(&key).await.unwrap();
        assert_eq!(item.header.unwrap().subject, "真实标题");
        assert!(item.message.is_none());
        assert_eq!(item.body_state, "not_loaded");
        assert_eq!(item.state, "pending");
        db.set_review_body(&run.id, &key, Err("fixture network error".into()))
            .await
            .unwrap();
        assert_eq!(db.review_item(&key).await.unwrap().body_state, "failed");
        header.body = "只读正文".into();
        db.set_review_body(&run.id, &key, Ok(Some(header.clone())))
            .await
            .unwrap();
        let item = db.review_item(&key).await.unwrap();
        assert_eq!(item.message.unwrap().body, "只读正文");
        assert_eq!(item.body_state, "loaded");
        assert_eq!(item.state, "pending");
        assert!(item.analysis.is_none());
        assert_eq!(
            db.meta("mail_cursor:fixture").await.unwrap().as_deref(),
            Some("unchanged")
        );
        assert!(db.jobs().await.unwrap().is_empty());
        db.set_review_body(&run.id, &key, Ok(None)).await.unwrap();
        assert_eq!(db.review_item(&key).await.unwrap().body_state, "missing");
        db.clear_history().await.unwrap();
        assert!(db
            .set_review_body(&run.id, &key, Ok(Some(header)))
            .await
            .is_err());
        assert!(db.review_item(&key).await.unwrap().message.is_none());
    }
}

#[cfg(test)]
mod body_migration_tests {
    use super::*;
    #[test]
    fn upgrades_existing_ledger_without_losing_cached_mail_or_analysis() {
        let conn = Connection::open_in_memory().unwrap();
        initialize(&conn).unwrap();
        conn.execute_batch("DROP VIEW mail_review_localized; DROP TABLE mail_language_cache; ALTER TABLE mail_ledger DROP COLUMN header_json; ALTER TABLE mail_ledger DROP COLUMN body_state; ALTER TABLE mail_ledger DROP COLUMN body_error;").unwrap();
        let message = MailMessage {
            uid: 7,
            subject: "Previous title".into(),
            from: "fixture@example.test".into(),
            date: "fixture".into(),
            body: "Cached original".into(),
        };
        conn.execute("INSERT INTO mail_ledger(key,account,mailbox,uid_validity,uid,message_json,analysis_state) VALUES ('legacy','fixture','INBOX',1,7,?1,'done')",[serde_json::to_string(&message).unwrap()]).unwrap();
        initialize(&conn).unwrap();
        initialize(&conn).unwrap();
        let (header,body,state):(String,String,String)=conn.query_row("SELECT header_json,message_json,analysis_state FROM mail_ledger WHERE key='legacy'",[],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
        assert_eq!(
            serde_json::from_str::<MailMessage>(&header).unwrap().body,
            ""
        );
        assert_eq!(
            serde_json::from_str::<MailMessage>(&body).unwrap().body,
            "Cached original"
        );
        assert_eq!(state, "done");
    }
}

// Speech caches do not alter mail identity, classification, or live notification receipts.
fn initialize_language_cache(c: &Connection) -> Result<(), String> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS mail_language_cache (
      key TEXT NOT NULL REFERENCES mail_ledger(key) ON DELETE CASCADE,
      language TEXT NOT NULL, base_analysis TEXT NOT NULL, base_message TEXT,
      analysis_json TEXT NOT NULL, PRIMARY KEY(key,language));
    DROP VIEW IF EXISTS mail_review_localized;
    CREATE VIEW mail_review_localized AS
      SELECT m.run_id,l.key,l.uid,l.account,l.mailbox,l.uid_validity,
        l.message_json,l.header_json,l.body_state,l.body_error,l.summary_owner,l.claimed_run,
        l.notification_job,l.reminded_at,l.error,
        CASE WHEN l.analysis_state='done' AND c.analysis_json IS NULL
          AND (COALESCE(json_extract(l.analysis_json,'$.output_language'),'zh') != COALESCE(json_extract(r.data,'$.output_language'),'zh') OR json_extract(l.analysis_json,'$.presentation') IS NULL OR length(json_extract(l.analysis_json,'$.summary')) > CASE WHEN COALESCE(json_extract(r.data,'$.output_language'),'zh')='en' THEN 500 ELSE 180 END)
          THEN 'pending' ELSE l.analysis_state END AS analysis_state,
        CASE WHEN c.analysis_json IS NOT NULL THEN c.analysis_json
          WHEN COALESCE(json_extract(l.analysis_json,'$.output_language'),'zh') = COALESCE(json_extract(r.data,'$.output_language'),'zh') AND json_extract(l.analysis_json,'$.presentation') IS NOT NULL AND length(json_extract(l.analysis_json,'$.summary')) <= CASE WHEN COALESCE(json_extract(r.data,'$.output_language'),'zh')='en' THEN 500 ELSE 180 END THEN l.analysis_json
          ELSE NULL END AS analysis_json
      FROM mail_review_members m JOIN mail_reviews r ON r.id=m.run_id JOIN mail_ledger l ON l.key=m.key
      LEFT JOIN mail_language_cache c ON c.key=l.key
        AND json_extract(c.analysis_json,'$.presentation') IS NOT NULL
        AND c.language=COALESCE(json_extract(r.data,'$.output_language'),'zh')
        AND c.base_analysis=l.analysis_json AND c.base_message IS COALESCE(l.message_json,l.header_json);") .map_err(error)
}
impl Database {
    pub async fn localized_review_item(&self, key: &str, run: &str) -> Result<ReviewItem, String> {
        let key = key.to_owned();
        let run = run.to_owned();
        self.call(move |c| {
            decoded(c.query_row(&format!("SELECT {COLUMNS} FROM mail_review_localized l WHERE l.key=?1 AND l.run_id=?2"),params![key,run],item).map_err(error)?)
        }).await
    }
    pub async fn cache_localized_analysis(
        &self,
        key: &str,
        canonical: &Analysis,
        message: &MailMessage,
        mut localized: Analysis,
    ) -> Result<bool, String> {
        let key = key.to_owned();
        let expected = encode(canonical)?;
        let message = encode(message)?;
        // Classification and exact evidence remain canonical; only prose is localized.
        localized.category = canonical.category.clone();
        localized.purpose = canonical.purpose.clone();
        localized.verification = None;
        localized.evidence = canonical.evidence.clone();
        localized.deadline = canonical.deadline.clone();
        localized.basis = canonical.basis.clone();
        localized.fallback_reason = canonical.fallback_reason.clone();
        self.call(move|c|{
            let (raw,body):(String,Option<String>)=c.query_row("SELECT analysis_json,COALESCE(message_json,header_json) FROM mail_ledger WHERE key=?1",[&key],|r|Ok((r.get(0)?,r.get(1)?))).map_err(error)?;
            let current:Analysis=decode(raw.clone())?;
            if encode(&current)?!=expected || body.as_deref()!=Some(&message){return Ok(false);}
            c.execute("INSERT INTO mail_language_cache(key,language,base_analysis,base_message,analysis_json) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(key,language) DO UPDATE SET base_analysis=excluded.base_analysis,base_message=excluded.base_message,analysis_json=excluded.analysis_json",params![key,localized.output_language,raw,body,encode(&localized)?]).map_err(error)?;Ok(true)
        }).await
    }
}

impl Database {
    pub async fn canonical_mail_analysis(&self, key: &str) -> Result<Option<Analysis>, String> {
        let key = key.to_owned();
        self.call(move |c| {
            let raw: Option<String> = c
                .query_row(
                    "SELECT analysis_json FROM mail_ledger WHERE key=?1",
                    [key],
                    |r| r.get(0),
                )
                .map_err(error)?;
            raw.map(decode).transpose()
        })
        .await
    }
}

impl Database {
    pub async fn mail_location(&self, key: &str) -> Result<(String, String, u32, u32), String> {
        let key = key.to_owned();
        self.call(move |c| {
            c.query_row(
                "SELECT account,mailbox,uid_validity,uid FROM mail_ledger WHERE key=?1",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .map_err(error)
        })
        .await
    }
}
