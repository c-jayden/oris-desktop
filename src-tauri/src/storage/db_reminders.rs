//! Atomically store recurring plans, batch receipts and each scheduled occurrence.
use super::*;
use crate::domain::reminders::{Batch, Plan};
pub(super) fn initialize(c: &Connection) -> Result<(), String> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS reminder_plans(id TEXT PRIMARY KEY,source_id TEXT NOT NULL,data TEXT NOT NULL);CREATE TABLE IF NOT EXISTS reminder_batches(source_id TEXT NOT NULL,batch_id TEXT NOT NULL,fingerprint TEXT NOT NULL,plan_ids TEXT NOT NULL,PRIMARY KEY(source_id,batch_id));CREATE TABLE IF NOT EXISTS reminder_occurrences(job_id TEXT PRIMARY KEY,plan_id TEXT NOT NULL,ordinal INTEGER NOT NULL,scheduled_at INTEGER NOT NULL,UNIQUE(plan_id,ordinal));").map_err(error)
}
pub(super) fn cancel_source(c: &Connection, id: &str) -> Result<(), String> {
    c.execute("UPDATE reminder_plans SET data=json_set(data,'$.cancelled',json('true'),'$.next_at',NULL) WHERE source_id=?1",[id]).map(|_|()).map_err(error)
}
fn read_plan(c: &Connection, id: &str) -> Result<Plan, String> {
    let raw = c
        .query_row("SELECT data FROM reminder_plans WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .map_err(error)?;
    decode(raw)
}
fn save(c: &Connection, plan: &Plan) -> Result<(), String> {
    c.execute("INSERT INTO reminder_plans VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET data=excluded.data",params![plan.id,plan.source_id,encode(plan)?]).map(|_|()).map_err(error)
}
impl Database {
    pub async fn reminder_plans(&self, source: Option<String>) -> Result<Vec<Plan>, String> {
        self.call(move|c|{
            let mut query=c.prepare("SELECT data FROM reminder_plans WHERE (?1 IS NULL OR source_id=?1) ORDER BY COALESCE(json_extract(data,'$.next_at'),9223372036854775807),id LIMIT 1000").map_err(error)?;
            let rows=query.query_map([source],|r|r.get::<_,String>(0)).map_err(error)?.collect::<Result<Vec<_>,_>>().map_err(error)?;
            rows.into_iter().map(decode).collect()
        }).await
    }
    pub async fn create_reminder_batch(
        &self,
        source_id: String,
        batch: Batch,
        now: i64,
    ) -> Result<Vec<Plan>, String> {
        let fingerprint = token_hash(&encode(&batch)?);
        let operation = crate::app::context::operation_id();
        self.call(move|c|{
            let tx=c.transaction().map_err(error)?;
            let raw:String=tx.query_row("SELECT data FROM sources WHERE id=?1",[&source_id],|r|r.get(0)).map_err(error)?;
            let source:Source=decode(raw)?;
            if !source.enabled {return Err("来源已停用".into());}
            let prior:Option<(String,String)>=tx.query_row("SELECT fingerprint,plan_ids FROM reminder_batches WHERE source_id=?1 AND batch_id=?2",params![source_id,batch.batch_id],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(error)?;
            if let Some((saved,ids))=prior {
                if saved!=fingerprint {return Err("IDEMPOTENCY_CONFLICT: 同一 batch_id 的内容已改变".into());}
                return decode::<Vec<String>>(ids)?.iter().map(|id|read_plan(&tx,id)).collect();
            }
            let batch=batch.validate(now)?;
            let active:u32=tx.query_row("SELECT COUNT(*) FROM reminder_plans WHERE source_id=?1 AND json_extract(data,'$.cancelled')=0 AND json_extract(data,'$.next_at') IS NOT NULL",[&source_id],|r|r.get(0)).map_err(error)?;
            if active as usize+batch.plans.len()>1000{return Err("此来源的未结束计划已达到上限".into());}
            let mut result=Vec::new();
            for input in batch.plans {
                let plan=Plan{revision:1,id:uuid::Uuid::new_v4().to_string(),source_id:source_id.clone(),next_at:input.next(now,0)?,input,emitted:0,paused:false,cancelled:false,created_at:now};
                save(&tx,&plan)?;
                operations::link(&tx,operation.as_deref(),"reminder_plan",&plan.id,"result")?;
                result.push(plan);
            }
            tx.execute("INSERT INTO reminder_batches VALUES(?1,?2,?3,?4)",params![source_id,batch.batch_id,fingerprint,encode(&result.iter().map(|p|p.id.clone()).collect::<Vec<_>>())?]).map_err(error)?;
            tx.commit().map_err(error)?;Ok(result)
        }).await
    }
    pub async fn update_reminder_plan(
        &self,
        id: String,
        input: crate::domain::reminders::PlanInput,
        revision: u64,
        source: Option<String>,
        now: i64,
    ) -> Result<Plan, String> {
        let operation = crate::app::context::operation_id();
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            let mut plan = read_plan(&tx, &id)?;
            if source
                .as_ref()
                .is_some_and(|source| source != &plan.source_id)
            {
                return Err("此计划不属于当前来源".into());
            }
            if plan.revision != revision {
                return Err("计划已更新，请关闭编辑后重新打开".into());
            }
            if plan.cancelled {
                return Err("已取消的计划不能编辑，请新建提醒".into());
            }
            if input.key != plan.input.key {
                return Err("不能改变计划标识".into());
            }
            if input.end.count.is_some_and(|count| count <= plan.emitted) {
                return Err(format!("总次数必须大于已安排的 {} 次", plan.emitted));
            }
            let mut batch = Batch {
                version: 1,
                batch_id: "edit".into(),
                anchors: Default::default(),
                plans: vec![input],
            }
            .validate(now)?;
            let input = batch.plans.remove(0);
            let scheduling_changed = !input.schedule.same_timing(&plan.input.schedule)?
                || !input.end.same_limit(&plan.input.end)?;
            if scheduling_changed {
                plan.next_at = input.next(now, plan.emitted)?;
            }
            plan.input = input;
            plan.revision = plan.revision.saturating_add(1);
            save(&tx, &plan)?;
            operations::link(&tx, operation.as_deref(), "reminder_plan", &id, "result")?;
            tx.commit().map_err(error)?;
            Ok(plan)
        })
        .await
    }
    pub async fn reminder_plan_action(
        &self,
        id: String,
        action: String,
        source: Option<String>,
        now: i64,
    ) -> Result<Plan, String> {
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            let mut plan = read_plan(&tx, &id)?;
            if source
                .as_ref()
                .is_some_and(|source| source != &plan.source_id)
            {
                return Err("此计划不属于当前来源".into());
            }
            let previous = (plan.paused, plan.cancelled);
            match action.as_str() {
                "pause" if !plan.cancelled => plan.paused = true,
                "resume" if !plan.cancelled => {
                    if plan.paused {
                        plan.paused = false;
                        plan.next_at = plan.input.next(now, plan.emitted)?;
                    }
                }
                "cancel" => {
                    plan.cancelled = true;
                    plan.next_at = None;
                }
                _ => return Err("计划操作无效".into()),
            }
            // Already emitted occurrences remain independently actionable.
            if previous != (plan.paused, plan.cancelled) {
                plan.revision = plan.revision.saturating_add(1);
                save(&tx, &plan)?;
            }
            tx.commit().map_err(error)?;
            Ok(plan)
        })
        .await
    }
    pub async fn emit_reminders(&self, now: i64) -> Result<usize, String> {
        self.call(move|c|{
            let tx=c.transaction().map_err(error)?;
            let plans: Vec<Plan> = list_json(
                &tx,
                &format!(
                    "SELECT r.data FROM reminder_plans r JOIN sources s ON s.id = json_extract(r.data,'$.source_id') WHERE json_extract(s.data,'$.enabled')=1 AND json_extract(r.data,'$.paused')=0 AND json_extract(r.data,'$.cancelled')=0 AND json_extract(r.data,'$.next_at')<={now} LIMIT 100"
                ),
            )?;
            let mut count=0;
            for mut plan in plans {
                let Some(scheduled)=plan.next_at else{continue};
                let raw:Option<String>=tx.query_row("SELECT data FROM sources WHERE id=?1",[&plan.source_id],|r|r.get(0)).optional().map_err(error)?;
                let Some(raw)=raw else{continue};let source:Source=decode(raw)?;
                if !source.enabled {continue;}
                if plan.input.end.until.as_deref().is_some_and(|until|chrono::DateTime::parse_from_rfc3339(until).is_ok_and(|v|v.timestamp_millis()<now)){
                    plan.next_at=None;save(&tx,&plan)?;continue;
                }
                // At most one outstanding occurrence per plan. A sleeping computer
                // cannot produce a burst of historical reminders on wake.
                let outstanding:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM reminder_occurrences o JOIN jobs j ON j.id=o.job_id WHERE o.plan_id=?1 AND json_extract(j.data,'$.handled')=0 AND json_extract(j.data,'$.deleted')=0 AND j.status NOT IN ('cancelled','skipped','expired','completed','interrupted'))",[&plan.id],|r|r.get(0)).map_err(error)?;
                if outstanding {plan.next_at=plan.input.next(now+1,plan.emitted)?;save(&tx,&plan)?;continue;}
                let job=Job{replay_of:None,playback_run_id:String::new(),playback_history:Default::default(),content:Default::default(),speech:Default::default(),summary_retry:Default::default(),mail_presentations:Vec::new(),output_language:String::new(),summary_event_ids:Vec::new(),summary_mode:None,delivery_mode:None,archived:false,deleted:false,id:uuid::Uuid::new_v4().to_string(),source_id:source.id,source_name:source.name,kind:"reminder".into(),title:plan.input.title.clone(),text:plan.input.text.clone(),original_text:plan.input.text.clone(),event_ids:Vec::new(),status:"queued".into(),wait_reason:None,error:None,priority:"normal".into(),sensitivity:"normal".into(),created_at:now,updated_at:now,ready_at:now,merge_until:now,expires_at:None,handled:false};
                write_job(&tx,&job)?;
                tx.execute("INSERT INTO reminder_occurrences VALUES(?1,?2,?3,?4)",params![job.id,plan.id,plan.emitted,scheduled]).map_err(error)?;
                plan.emitted+=1;
                plan.next_at=plan.input.next(now+1,plan.emitted)?;
                save(&tx,&plan)?;count+=1;
            }
            tx.commit().map_err(error)?;Ok(count)
        }).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn at(value: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(value)
            .unwrap()
            .timestamp_millis()
    }
    fn batch() -> Batch {
        serde_json::from_value(json!({"version":1,"batch_id":"fixture-batch","anchors":{"breakfast":"08:00"},"plans":[{"key":"finite","title":"Fixture","text":"Synthetic reminder","schedule":{"kind":"daily","timezone":"Asia/Shanghai","starts_on":"2026-11-14","times":["@breakfast","20:00"]},"end":{"count":7}}]})).unwrap()
    }
    async fn fixture() -> (tempfile::TempDir, Database) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        db.save_source(
            &Source {
                revision: 0,
                id: "fixture".into(),
                name: "Fixture".into(),
                kind: "webhook".into(),
                enabled: true,
                sensitivity: "normal".into(),
                summary_enabled: false,
                token_hint: None,
                config: json!({}),
                created_at: 0,
            },
            None,
        )
        .await
        .unwrap();
        (dir, db)
    }
    #[tokio::test]
    async fn batches_are_atomic_idempotent_and_source_scoped() {
        let (_dir, db) = fixture().await;
        let now = at("2026-11-14T07:00:00+08:00");
        let mut invalid = batch();
        let mut bad = invalid.plans[0].clone();
        bad.key = "bad".into();
        bad.text.clear();
        invalid.plans.push(bad);
        assert!(db
            .create_reminder_batch("fixture".into(), invalid, now)
            .await
            .is_err());
        assert!(db.reminder_plans(None).await.unwrap().is_empty());
        let plans = db
            .create_reminder_batch("fixture".into(), batch(), now)
            .await
            .unwrap();
        let again = db
            .create_reminder_batch("fixture".into(), batch(), now + 86_400_000)
            .await
            .unwrap();
        assert_eq!(plans[0].id, again[0].id);
        let mut changed = batch();
        changed.plans[0].text = "Different".into();
        assert!(db
            .create_reminder_batch("fixture".into(), changed, now)
            .await
            .is_err());
        assert!(db
            .reminder_plan_action(
                plans[0].id.clone(),
                "cancel".into(),
                Some("other".into()),
                now
            )
            .await
            .is_err());
        assert!(!db.reminder_plans(None).await.unwrap()[0].cancelled);
    }
    #[tokio::test]
    async fn seven_occurrences_survive_restart_and_never_mean_task_completion() {
        let (dir, db) = fixture().await;
        let now = at("2026-11-14T07:00:00+08:00");
        db.create_reminder_batch("fixture".into(), batch(), now)
            .await
            .unwrap();
        for number in 0..7 {
            let plan = db.reminder_plans(None).await.unwrap().remove(0);
            assert_eq!(plan.emitted, number);
            let due = plan.next_at.unwrap();
            assert_eq!(db.emit_reminders(due).await.unwrap(), 1);
            assert_eq!(db.emit_reminders(due).await.unwrap(), 0);
            let jobs = db.reminders().await.unwrap();
            assert!(jobs.iter().all(|job| !job.requires_output_language()));
            let job = jobs.iter().find(|job| job.status == "queued").unwrap();
            db.edit_job(&job.id, |job| {
                job.status = "completed".into();
                Ok(())
            })
            .await
            .unwrap();
        }
        let reopened = Database::open(&dir.path().join("db")).unwrap();
        let plan = reopened.reminder_plans(None).await.unwrap().remove(0);
        assert_eq!(plan.emitted, 7);
        assert!(plan.next_at.is_none());
        let jobs = reopened.reminders().await.unwrap();
        assert_eq!(jobs.len(), 7);
        assert!(jobs.iter().all(|job| !job.handled));
    }
    #[tokio::test]
    async fn unheard_occurrences_coalesce_and_pausing_preserves_remaining_count() {
        let (_dir, db) = fixture().await;
        let now = at("2026-11-14T07:00:00+08:00");
        let id = db
            .create_reminder_batch("fixture".into(), batch(), now)
            .await
            .unwrap()[0]
            .id
            .clone();
        assert_eq!(
            db.emit_reminders(at("2026-11-14T08:00:00+08:00"))
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            db.emit_reminders(at("2026-11-16T21:00:00+08:00"))
                .await
                .unwrap(),
            0
        );
        let plan = db.reminder_plans(None).await.unwrap().remove(0);
        assert_eq!(plan.emitted, 1);
        assert_eq!(plan.next_at, Some(at("2026-11-17T08:00:00+08:00")));
        db.reminder_plan_action(id.clone(), "pause".into(), None, now)
            .await
            .unwrap();
        assert_eq!(
            db.emit_reminders(at("2026-11-18T21:00:00+08:00"))
                .await
                .unwrap(),
            0
        );
        let plan = db
            .reminder_plan_action(
                id.clone(),
                "resume".into(),
                None,
                at("2026-11-20T09:00:00+08:00"),
            )
            .await
            .unwrap();
        assert_eq!(plan.emitted, 1);
        assert_eq!(plan.next_at, Some(at("2026-11-20T20:00:00+08:00")));
        db.reminder_plan_action(id, "cancel".into(), None, now)
            .await
            .unwrap();
        assert_eq!(
            db.emit_reminders(at("2026-11-21T21:00:00+08:00"))
                .await
                .unwrap(),
            0
        );
    }
}

#[cfg(test)]
mod edit_tests {
    use super::*;
    use serde_json::json;
    #[tokio::test]
    async fn edits_preserve_occurrences_progress_pause_and_reject_stale_writers() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let source = Source {
            revision: 0,
            id: "source".into(),
            name: "Fixture".into(),
            kind: "webhook".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: json!({}),
            created_at: 0,
        };
        db.save_source(&source, None).await.unwrap();
        let batch:Batch=serde_json::from_value(json!({"version":1,"batch_id":"edit","plans":[{"key":"fixture","title":"Before","text":"Original occurrence","schedule":{"kind":"interval","start_at":"2030-01-01T00:00:00Z","every_minutes":60},"end":{"count":7,"until":"2031-01-01T00:00:00Z"}}]})).unwrap();
        let plan = db
            .create_reminder_batch(source.id.clone(), batch.clone(), 0)
            .await
            .unwrap()
            .remove(0);
        let now = plan.next_at.unwrap();
        assert_eq!(db.emit_reminders(now).await.unwrap(), 1);
        let paused = db
            .reminder_plan_action(plan.id.clone(), "pause".into(), None, now)
            .await
            .unwrap();
        let mut edit = paused.input.clone();
        edit.title = "After".into();
        edit.text = "Future occurrence".into();
        edit.schedule = crate::domain::reminders::Schedule::Interval {
            start_at: "2030-01-01T00:00:00Z".into(),
            every_minutes: 120,
        };
        assert!(db
            .update_reminder_plan(
                plan.id.clone(),
                edit.clone(),
                paused.revision,
                Some("other".into()),
                now + 1
            )
            .await
            .is_err());
        assert!(db
            .update_reminder_plan(plan.id.clone(), edit.clone(), plan.revision, None, now + 1)
            .await
            .is_err());
        let updated = db
            .update_reminder_plan(
                plan.id.clone(),
                edit.clone(),
                paused.revision,
                None,
                now + 1,
            )
            .await
            .unwrap();
        assert_eq!(updated.emitted, 1);
        assert!(updated.paused);
        assert_eq!(updated.next_at, Some(now + 7_200_000));
        assert!(updated.input.end.until.is_some());
        assert_eq!(db.reminders().await.unwrap()[0].text, "Original occurrence");
        assert!(db
            .update_reminder_plan(plan.id.clone(), edit, paused.revision, None, now + 1)
            .await
            .is_err());
        let replay = db
            .create_reminder_batch(source.id, batch, now + 1)
            .await
            .unwrap();
        assert_eq!(replay[0].input.title, "After");
        let resumed = db
            .reminder_plan_action(plan.id.clone(), "resume".into(), None, now + 1)
            .await
            .unwrap();
        let repeated = db
            .reminder_plan_action(plan.id, "resume".into(), None, now + 8_000_000)
            .await
            .unwrap();
        assert_eq!(repeated.revision, resumed.revision);
        assert_eq!(repeated.next_at, resumed.next_at);
    }
    #[tokio::test]
    async fn emit_reminders_skips_disabled_sources_without_starving_enabled() {
        use crate::domain::reminders::{End, PlanInput, Schedule};
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("oris.sqlite")).unwrap();
        let mut disabled = Source {
            revision: 0,
            id: "disabled-source".into(),
            name: "Disabled".into(),
            kind: "webhook".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: json!({}),
            created_at: 0,
        };
        db.save_source(&disabled, None).await.unwrap();
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-15T10:00:00+08:00")
            .unwrap()
            .timestamp_millis();
        let batch = Batch {
            version: 1,
            batch_id: "disabled-source-test".into(),
            anchors: Default::default(),
            plans: vec![PlanInput {
                key: "p1".into(),
                title: "Disabled".into(),
                text: "Disabled".into(),
                schedule: Schedule::Once {
                    at: "2026-11-15T09:59:00+08:00".into(),
                },
                end: End::default(),
            }],
        };
        db.create_reminder_batch(disabled.id.clone(), batch, now - 120_000)
            .await
            .unwrap();
        disabled.enabled = false;
        db.save_source(&disabled, None).await.unwrap();
        assert_eq!(db.emit_reminders(now).await.unwrap(), 0);
        disabled.enabled = true;
        db.save_source(&disabled, None).await.unwrap();
        assert_eq!(db.emit_reminders(now).await.unwrap(), 1);
    }
}
