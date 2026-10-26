// Reuse matching review scopes and localized results while keeping delivery identities stable.
use super::*;
use crate::domain::mail_review::{identity, ReviewRun};

pub(super) fn scope_key(run: &ReviewRun, uids: &[u32]) -> String {
    let mut uids = uids.to_vec();
    uids.sort_unstable();
    uids.dedup();
    let folder = if run.mailbox.eq_ignore_ascii_case("INBOX") {
        "INBOX"
    } else {
        &run.mailbox
    };
    token_hash(
        &serde_json::to_string(&(
            &run.account,
            folder,
            run.uid_validity,
            &run.from,
            &run.through,
            &run.output_language,
            uids,
        ))
        .expect("serializable review identity"),
    )
}
pub(super) fn members(conn: &Connection, id: &str) -> Result<Vec<u32>, String> {
    let mut q=conn.prepare("SELECT l.uid FROM mail_review_members m JOIN mail_review_localized l ON l.key=m.key AND l.run_id=m.run_id WHERE m.run_id=?1 ORDER BY l.uid").map_err(error)?;
    let rows = q.query_map([id], |r| r.get(0)).map_err(error)?;
    rows.collect::<Result<_, _>>().map_err(error)
}
pub(super) fn matching(
    conn: &Connection,
    run: &ReviewRun,
    uids: &[u32],
) -> Result<Vec<ReviewRun>, String> {
    let mut q=conn.prepare("SELECT r.data FROM mail_reviews r WHERE json_extract(r.data,'$.account')=?1 AND json_extract(r.data,'$.uid_validity')=?2 AND json_extract(r.data,'$.from')=?3 AND json_extract(r.data,'$.through')=?4 ORDER BY EXISTS(SELECT 1 FROM mail_review_delivery d WHERE d.run_id=r.id) DESC,r.created_at DESC,r.id DESC").map_err(error)?;
    let rows = q
        .query_map(
            params![run.account, run.uid_validity, run.from, run.through],
            |r| r.get::<_, String>(0),
        )
        .map_err(error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    let key = scope_key(run, uids);
    let mut matches = Vec::new();
    for raw in rows {
        let candidate: ReviewRun = decode(raw)?;
        if scope_key(&candidate, &members(conn, &candidate.id)?) == key {
            matches.push(candidate);
        }
    }
    Ok(matches)
}
pub(super) fn delivery(conn: &Connection, id: &str) -> Result<Option<String>, String> {
    conn.query_row("SELECT job_id FROM mail_review_delivery WHERE run_id=?1 UNION ALL SELECT job_id FROM mail_review_delivery_alias WHERE run_id=?1 LIMIT 1",[id],|r|r.get(0)).optional().map_err(error)
}
impl Database {
    // Rechecking a scope and its exact UID set is one atomic lookup/create operation.
    pub async fn prepare_review(
        &self,
        run: ReviewRun,
        mut uids: Vec<u32>,
    ) -> Result<(ReviewRun, bool), String> {
        uids.sort_unstable();
        uids.dedup();
        let operation = crate::app::context::operation_id();
        self.call(move|c|{
            let tx=c.transaction().map_err(error)?;
            if let Some(mut previous)=matching(&tx,&run,&uids)?.into_iter().next(){
                let (total,done,failed,usable):(usize,usize,usize,usize)=tx.query_row("SELECT COUNT(*),COALESCE(SUM(l.analysis_state IN ('done','expired')),0),COALESCE(SUM(l.analysis_state='failed'),0),COALESCE(SUM(l.analysis_state='done' AND l.analysis_json IS NOT NULL),0) FROM mail_review_members m JOIN mail_review_localized l ON l.key=m.key AND l.run_id=m.run_id WHERE m.run_id=?1",[&previous.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(error)?;
                previous.total=total;previous.completed=done;previous.failed=failed;
                let reused=usable==total && !matches!(previous.state.as_str(),"running"|"queued");
                operations::link(&tx,operation.as_deref(),"mail_review",&previous.id,"result")?;tx.commit().map_err(error)?;return Ok((previous,reused));
            }
            tx.execute("INSERT INTO mail_reviews(id,source_id,created_at,data) VALUES(?1,?2,?3,?4)",params![run.id,run.source_id,run.created_at,encode(&run)?]).map_err(error)?;
            for uid in uids{let key=identity(&run.account,&run.mailbox,run.uid_validity,uid);tx.execute("INSERT OR IGNORE INTO mail_ledger(key,account,mailbox,uid_validity,uid) VALUES(?1,?2,?3,?4,?5)",params![key,run.account,run.mailbox,run.uid_validity,uid]).map_err(error)?;tx.execute("INSERT INTO mail_review_members(run_id,key) VALUES(?1,?2)",params![run.id,key]).map_err(error)?;}
            operations::link(&tx,operation.as_deref(),"mail_review",&run.id,"created")?;tx.commit().map_err(error)?;Ok((run,false))
        }).await
    }
}

impl Database {
    pub async fn review_can_summarize(&self, id: &str) -> Result<bool, String> {
        let id = id.to_owned();
        self.call(move|c|{
        let raw:String=c.query_row("SELECT data FROM mail_reviews WHERE id=?1",[&id],|r|r.get(0)).map_err(error)?;let run:ReviewRun=decode(raw)?;
        if matches!(run.state.as_str(),"running"|"queued"|"cancelled"){return Ok(false);}
        let (usable,pending):(usize,usize)=c.query_row("SELECT COALESCE(SUM(l.analysis_state='done' AND l.analysis_json IS NOT NULL),0),COALESCE(SUM(l.analysis_state NOT IN ('done','expired','failed')),0) FROM mail_review_members m JOIN mail_review_localized l ON l.key=m.key AND l.run_id=m.run_id WHERE m.run_id=?1",[&id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(error)?;
        if usable==0 || pending!=0 {return Ok(false);}
        let mut query=c.prepare("SELECT l.analysis_json,COALESCE(l.message_json,l.header_json) FROM mail_review_members m JOIN mail_review_localized l ON l.key=m.key AND l.run_id=m.run_id WHERE m.run_id=?1 AND l.analysis_state='done' AND l.analysis_json IS NOT NULL").map_err(error)?;
        let rows=query.query_map([id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?))).map_err(error)?;
        for row in rows {let (raw,mail)=row.map_err(error)?;let analysis:crate::domain::mail_review::Analysis=decode(raw)?;let mail:Option<crate::integrations::mail::MailMessage>=mail.map(decode).transpose()?;if !crate::domain::mail_policy::is_promotion(&analysis,mail.as_ref())&&!crate::domain::mail_policy::is_verification_mail(&analysis,mail.as_ref()){return Ok(true);}}
        Ok(false)
    }).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{domain::mail_review::Analysis, integrations::mail::MailMessage};
    fn run(id: &str) -> ReviewRun {
        ReviewRun {
            output_language: "zh".into(),
            id: id.into(),
            source_id: "mail".into(),
            source_name: "Fixture".into(),
            account_label: "fixture".into(),
            account: "account".into(),
            mailbox: "INBOX".into(),
            uid_validity: 1,
            from: "2026-10-01".into(),
            through: "2026-10-07".into(),
            state: "ready".into(),
            total: 1,
            completed: 0,
            failed: 0,
            error: None,
            created_at: now_ms(),
            updated_at: now_ms(),
            attempt: String::new(),
            model: "fixture".into(),
        }
    }
    async fn done(db: &Database, r: &ReviewRun, uid: u32) {
        let key = db
            .cache_mail(
                &r.account,
                &r.mailbox,
                r.uid_validity,
                MailMessage {
                    uid,
                    subject: "Fixture".into(),
                    from: "sender".into(),
                    date: "date".into(),
                    body: "Body".into(),
                },
            )
            .await
            .unwrap();
        assert!(db.claim_mail(&key, &r.id).await.unwrap());
        db.finish_mail(
            &key,
            &r.id,
            Ok(Analysis {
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
                category: "important".into(),
                summary: "Fixture".into(),
                reason: "Body".into(),
                evidence: "Body".into(),
                deadline: None,
            }),
        )
        .await
        .unwrap();
    }
    #[tokio::test]
    async fn exact_rechecks_reuse_and_concurrent_cross_runs_share_a_summary() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let db = Database::open(&path).unwrap();
        let (a, b) = tokio::join!(
            db.prepare_review(run("a"), vec![1]),
            db.prepare_review(run("b"), vec![1])
        );
        let (original, reused) = a.unwrap();
        assert!(!reused);
        assert_eq!(b.unwrap().0.id, original.id);
        done(&db, &original, 1).await;
        let (same, reused) = db.prepare_review(run("c"), vec![1]).await.unwrap();
        assert!(reused);
        assert_eq!(same.id, original.id);
        assert!(db.queue_review(&same.id).await.is_err());
        assert!(db.review_can_summarize(&same.id).await.unwrap());
        // Legacy completed results have no receipt; readiness fills the missing job without claiming AI work.
        assert!(db.review_delivery(&same.id).await.unwrap().is_none());
        db.finalize_review(same.clone(), "normal".into())
            .await
            .unwrap();
        let job = db.review_delivery(&same.id).await.unwrap().unwrap();
        let other = run("legacy-other");
        db.create_review(other.clone(), vec![1]).await.unwrap();
        db.finalize_review(other.clone(), "normal".into())
            .await
            .unwrap();
        assert_eq!(
            db.review_delivery(&other.id).await.unwrap(),
            Some(job.clone())
        );
        assert_eq!(db.jobs().await.unwrap().len(), 1);
        let reopened = Database::open(&path).unwrap();
        reopened
            .finalize_review(other, "normal".into())
            .await
            .unwrap();
        assert_eq!(reopened.jobs().await.unwrap().len(), 1);
        let key = identity("account", "INBOX", 1, 1);
        assert!(!db.claim_mail(&key, "new").await.unwrap());
        let (expanded, reused) = db
            .prepare_review(run("expanded"), vec![1, 2])
            .await
            .unwrap();
        assert!(!reused);
        assert_ne!(expanded.id, same.id);
        assert!(!db.review_can_summarize(&expanded.id).await.unwrap());
        db.fail_unread_mail(&identity("account", "INBOX", 1, 2), "fixture failure")
            .await
            .unwrap();
        let (_, reused) = db
            .prepare_review(run("expanded-check"), vec![1, 2])
            .await
            .unwrap();
        assert!(!reused);
        for (id, account, folder, validity) in [
            ("account", "other", "INBOX", 1),
            ("folder", "account", "Archive", 1),
            ("version", "account", "INBOX", 2),
        ] {
            let mut separate = run(id);
            separate.account = account.into();
            separate.mailbox = folder.into();
            separate.uid_validity = validity;
            assert!(!db.prepare_review(separate, vec![1]).await.unwrap().1);
        }
    }
    #[tokio::test]
    async fn ready_intents_recover_without_ai_and_explicit_replays_are_idempotent_and_gated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let db = Database::open(&path).unwrap();
        let source = Source {
            revision: 0,
            id: "mail".into(),
            name: "Fixture".into(),
            kind: "mail".into(),
            enabled: false,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 1,
        };
        db.save_source(&source, None).await.unwrap();
        let (r, _) = db.prepare_review(run("pending"), vec![1]).await.unwrap();
        db.queue_review(&r.id).await.unwrap();
        let r = db.review(&r.id).await.unwrap();
        done(&db, &r, 1).await;
        let restarted = Database::open(&path).unwrap();
        restarted.recover_reviews().await.unwrap();
        restarted.recover_review_deliveries().await.unwrap();
        restarted.recover_review_deliveries().await.unwrap();
        let first = restarted.review_delivery(&r.id).await.unwrap().unwrap();
        assert_eq!(restarted.jobs().await.unwrap().len(), 1);
        restarted
            .edit_job(&first, |j| {
                j.status = "completed".into();
                Ok(())
            })
            .await
            .unwrap();
        let request = uuid::Uuid::new_v4().to_string();
        let (x, y) = tokio::join!(
            restarted.replay_review_summary(&r.id, &request),
            restarted.replay_review_summary(&r.id, &request)
        );
        let replay = x.unwrap();
        assert_eq!(y.unwrap(), replay);
        assert_ne!(replay, first);
        assert_eq!(
            restarted.job(&replay).await.unwrap().replay_of.as_deref(),
            Some(first.as_str())
        );
        assert_eq!(restarted.job(&replay).await.unwrap().status, "queued");
        assert_eq!(restarted.jobs().await.unwrap().len(), 1);
        assert_eq!(
            restarted
                .replay_review_summary(&r.id, &uuid::Uuid::new_v4().to_string())
                .await
                .unwrap(),
            replay
        );
        assert_eq!(restarted.jobs().await.unwrap().len(), 1);
        let old_version: String = restarted
            .call(|c| {
                c.query_row(
                    "SELECT result_version FROM mail_review_scope_delivery LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .map_err(error)
            })
            .await
            .unwrap();
        assert!(!old_version.is_empty());
        restarted.clear_history().await.unwrap();
        let remaining: usize = restarted
            .call(|c| {
                c.query_row("SELECT COUNT(*) FROM mail_review_scope_delivery", [], |r| {
                    r.get(0)
                })
                .map_err(error)
            })
            .await
            .unwrap();
        assert_eq!(remaining, 0);
    }
}

#[cfg(test)]
mod language_tests {
    use super::*;
    use crate::{domain::mail_review::Analysis, integrations::mail::MailMessage};
    #[tokio::test]
    async fn language_cache_preserves_identity_old_review_and_invalidation() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let zh:ReviewRun=serde_json::from_value(serde_json::json!({"id":"zh","source_id":"mail","source_name":"Fixture","account":"account","mailbox":"INBOX","uid_validity":1,"from":"2026-10-01","through":"2026-10-07","state":"ready","total":1,"completed":0,"failed":0,"error":null,"created_at":1,"updated_at":1})).unwrap();
        assert_eq!(zh.output_language, "zh");
        db.prepare_review(zh.clone(), vec![1]).await.unwrap();
        let mail=MailMessage{uid:1,subject:"Account verification".into(),from:"Example Team".into(),date:"2026-10-01".into(),body:"Verify your account. New uploads are blocked until verification. アカウントを確認してください。".into()};
        let key = db
            .cache_mail("account", "INBOX", 1, mail.clone())
            .await
            .unwrap();
        let canonical:Analysis=serde_json::from_value(serde_json::json!({"presentation":{"title":"账户验证","sender":"示例团队","body":"验证账户。"},"category":"action","summary":"邮件要求验证账户，并说明验证完成前不能上传。","reason":"身份核验请求","evidence":"Verify your account.","deadline":null})).unwrap();
        assert!(db.claim_mail(&key, "zh").await.unwrap());
        db.finish_mail(&key, "zh", Ok(canonical.clone()))
            .await
            .unwrap();
        let mut en = zh.clone();
        en.id = "en".into();
        en.output_language = "en".into();
        assert!(!db.prepare_review(en.clone(), vec![1]).await.unwrap().1);
        assert!(!db.review_can_summarize("en").await.unwrap());
        assert_eq!(
            db.localized_review_item(&key, "en").await.unwrap().state,
            "pending"
        );
        assert!(db
            .localized_review_item(&key, "en")
            .await
            .unwrap()
            .analysis
            .is_none());
        db.queue_review("en").await.unwrap();
        let mut translated = canonical.clone();
        translated.output_language = "en".into();
        translated.summary="The email requests account verification and says uploads are blocked until it is complete.".into();
        translated.reason = "Account verification request".into();
        assert!(db
            .cache_localized_analysis(&key, &canonical, &mail, translated.clone())
            .await
            .unwrap());
        assert_eq!(
            db.localized_review_item(&key, "zh")
                .await
                .unwrap()
                .analysis
                .unwrap()
                .summary,
            canonical.summary
        );
        assert_eq!(
            db.localized_review_item(&key, "en")
                .await
                .unwrap()
                .analysis
                .unwrap()
                .summary,
            translated.summary
        );
        assert_eq!(
            db.review_item(&key)
                .await
                .unwrap()
                .analysis
                .unwrap()
                .summary,
            canonical.summary
        );
        assert!(!db.claim_mail(&key, "again").await.unwrap());
        let mut changed = mail.clone();
        changed.body.push_str(" Updated body.");
        db.cache_mail("account", "INBOX", 1, changed).await.unwrap();
        assert!(db
            .localized_review_item(&key, "en")
            .await
            .unwrap()
            .analysis
            .is_none());
        assert!(!db
            .cache_localized_analysis(&key, &canonical, &mail, translated)
            .await
            .unwrap());
        db.clear_history().await.unwrap();
        let count: usize = db
            .call(|c| {
                c.query_row("SELECT COUNT(*) FROM mail_language_cache", [], |r| r.get(0))
                    .map_err(error)
            })
            .await
            .unwrap();
        assert_eq!(count, 0);
    }
}
