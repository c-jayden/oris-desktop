// Track actual playback runs and replay ownership separately from the original message record.
use super::*;
pub(super) fn initialize(c: &Connection) -> Result<(), String> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS playback_runs(run_id TEXT PRIMARY KEY,job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,executor_id TEXT NOT NULL,text_key TEXT NOT NULL,requested_at INTEGER NOT NULL,completed_at INTEGER,finished_at INTEGER);CREATE INDEX IF NOT EXISTS playback_runs_owner ON playback_runs(job_id,completed_at);CREATE TABLE IF NOT EXISTS playback_baselines(job_id TEXT PRIMARY KEY REFERENCES jobs(id) ON DELETE CASCADE,earlier_unknown INTEGER NOT NULL);").map_err(error)
}
pub(super) fn link_legacy_reviews(c: &Connection) -> Result<(), String> {
    let exists:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='mail_review_scope_delivery')",[],|r|r.get(0)).map_err(error)?;
    if !exists {
        return Ok(());
    }
    let mut st=c.prepare("SELECT job_id,last_replay_job FROM mail_review_scope_delivery WHERE last_replay_job IS NOT NULL AND job_id<>last_replay_job").map_err(error)?;
    let aliases = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    drop(st);
    for (origin, executor) in aliases {
        let (Ok(parent), Ok(mut job)) = (job_from(c, &origin), job_from(c, &executor)) else {
            continue;
        };
        if parent.deleted
            || job.deleted
            || job.replay_of.is_some()
            || parent.text != job.text
            || parent.original_text != job.original_text
        {
            continue;
        }
        job.replay_of = Some(origin);
        job.kind = "speak".into();
        job.source_id = "local-ui".into();
        job.content.translation_state = "not_needed".into();
        job.content.reading = Default::default();
        write_job(c, &job)?;
        c.execute(
            "UPDATE jobs SET source_id='local-ui' WHERE id=?1",
            [&job.id],
        )
        .map_err(error)?;
    }
    Ok(())
}
pub(super) fn history(c: &Connection, id: &str) -> Result<PlaybackHistory, String> {
    let (successes,last): (u64,Option<i64>)=c.query_row("SELECT COUNT(*),MAX(completed_at) FROM playback_runs WHERE job_id=?1 AND completed_at IS NOT NULL",[id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(error)?;
    let unknown = c
        .query_row(
            "SELECT earlier_unknown FROM playback_baselines WHERE job_id=?1",
            [id],
            |r| r.get::<_, bool>(0),
        )
        .optional()
        .map_err(error)?
        .unwrap_or(false);
    let mut st=c.prepare("SELECT completed_at FROM playback_runs WHERE job_id=?1 AND completed_at IS NOT NULL ORDER BY completed_at DESC LIMIT 20").map_err(error)?;
    let times = st
        .query_map([id], |r| r.get::<_, i64>(0))
        .map_err(error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    let active=c.query_row("SELECT j.status,COALESCE(json_extract(j.data,'$.error'),json_extract(j.data,'$.wait_reason')) FROM playback_runs r JOIN jobs j ON j.id=r.executor_id WHERE r.job_id=?1 AND r.completed_at IS NULL AND COALESCE(json_extract(j.data,'$.deleted'),0)=0 AND json_extract(j.data,'$.replay_of') IS NOT NULL ORDER BY r.requested_at DESC LIMIT 1",[id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?))).optional().map_err(error)?;
    let (active_state, active_error) = active
        .map(|(state, error)| (Some(state), error))
        .unwrap_or_default();
    Ok(PlaybackHistory {
        successes,
        earlier_unknown: unknown,
        last_success: last,
        completed_times: times,
        active_state,
        active_error,
    })
}
pub(super) fn cancel_for_deleted(c: &Connection, id: &str) -> Result<(), String> {
    let rows: Vec<Job> = list_json_args(
        c,
        "SELECT data FROM jobs WHERE json_extract(data,'$.replay_of')=?1",
        id,
    )?;
    for mut job in rows {
        job.deleted = true;
        if !job.terminal() {
            job.status = "cancelled".into();
        }
        write_job(c, &job)?;
    }
    c.execute("DELETE FROM speech_audio WHERE job_id=?1 OR job_id IN (SELECT id FROM jobs WHERE json_extract(data,'$.replay_of')=?1)",[id]).map_err(error)?;
    Ok(())
}
fn list_json_args(c: &Connection, sql: &str, id: &str) -> Result<Vec<Job>, String> {
    let mut st = c.prepare(sql).map_err(error)?;
    let rows = st
        .query_map([id], |r| r.get::<_, String>(0))
        .map_err(error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    rows.into_iter().map(decode).collect()
}
pub(super) fn finish(c: &Connection, job: &Job) -> Result<bool, String> {
    let owner = job.replay_of.as_deref().unwrap_or(&job.id);
    if let Some(origin) = &job.replay_of {
        let Ok(original) = job_from(c, origin)
            .and_then(|j| mail_visibility::project(c, j)?.ok_or("原记录已隐藏".into()))
        else {
            return Ok(false);
        };
        if original.deleted
            || original.text != job.text
            || original.output_language != job.output_language
        {
            return Ok(false);
        }
    }
    if !job.playback_run_id.is_empty() {
        c.execute("UPDATE playback_runs SET completed_at=COALESCE(finished_at,?1) WHERE run_id=?2 AND executor_id=?3 AND completed_at IS NULL",params![now_ms(),job.playback_run_id,job.id]).map_err(error)?;
    }
    if job.replay_of.is_some() {
        let mut original = job_from(c, owner)?;
        original.speech = job.speech.clone();
        original.speech.next = original.speech.parts.len();
        write_job(c, &original)?;
        c.execute("INSERT OR IGNORE INTO speech_audio(job_id,part_key,audio) SELECT ?1,part_key,audio FROM speech_audio WHERE job_id=?2",params![owner,job.id]).map_err(error)?;
        c.execute("DELETE FROM speech_audio WHERE job_id=?1", [&job.id])
            .map_err(error)?;
    }
    Ok(true)
}
impl Database {
    pub async fn replay_owner(&self, id: &str) -> Result<Option<String>, String> {
        let id = id.to_owned();
        self.call(move |c| Ok(job_from(c, &id)?.replay_of)).await
    }
    pub async fn valid_replay(&self, job: &Job) -> Result<bool, String> {
        let job = job.clone();
        self.call(move |c| {
            if let Some(id) = &job.replay_of {
                let Ok(origin) = job_from(c, id)
                    .and_then(|j| mail_visibility::project(c, j)?.ok_or("原记录已隐藏".into()))
                else {
                    return Ok(false);
                };
                Ok(!origin.deleted
                    && origin.text == job.text
                    && origin.output_language == job.output_language)
            } else {
                Ok(true)
            }
        })
        .await
    }
    pub async fn ensure_playback_run(&self, id: &str) -> Result<(), String> {
        let id = id.to_owned();
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            let c = &tx;
            let mut job = job_from(c, &id)?;
            if job.deleted || job.terminal() {
                return Err("播放任务已结束".into());
            }
            let prior: Option<String> = c
                .query_row(
                    "SELECT text_key FROM playback_runs WHERE run_id=?1",
                    [&job.playback_run_id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(error)?;
            if job.playback_run_id.is_empty() || prior.as_deref() != Some(&token_hash(&job.text)) {
                job.playback_run_id = uuid::Uuid::new_v4().to_string();
                c.execute(
                    "INSERT INTO playback_runs VALUES(?1,?2,?3,?4,?5,NULL,NULL)",
                    params![
                        job.playback_run_id,
                        job.replay_of.as_deref().unwrap_or(&id),
                        id,
                        token_hash(&job.text),
                        now_ms()
                    ],
                )
                .map_err(error)?;
                write_job(c, &job)?;
            }
            operations::playback_links(c, &id, &job.playback_run_id)?;
            tx.commit().map_err(error)
        })
        .await
    }
    pub async fn enqueue_replay(&self, id: &str) -> Result<Job, String> {
        let id = id.to_owned();
        let operation = crate::app::context::operation_id();
        self.call(move|conn|{
  let tx=conn.transaction().map_err(error)?;let origin=job_from(&tx,&id)?;
  if origin.deleted||origin.replay_of.is_some()||origin.text.trim().is_empty(){return Err("原记录不可重播".into());}
  if !notification_policy::allowed(&tx,&origin)? { return Err("此应用仅播报发件人，旧正文播报不可重播".into()); }
  let mut jobs=list_json_args(&tx,"SELECT data FROM jobs WHERE json_extract(data,'$.replay_of')=?1 AND status<>'completed' AND COALESCE(json_extract(data,'$.deleted'),0)=0 ORDER BY created_at DESC LIMIT 1",&id)?;
  if let Some(mut job)=jobs.pop(){
   if job.text==origin.text&&job.output_language==origin.output_language{
    job.content.translation_state="not_needed".into();job.content.reading=Default::default();
    if !matches!(job.status.as_str(),"playing"|"paused"|"synthesizing") {let cancelled=matches!(job.status.as_str(),"cancelled"|"skipped");job.status="queued".into();job.error=None;job.ready_at=now_ms();if cancelled&&job.speech.next>=job.speech.parts.len(){job.speech.next=0;tx.execute("UPDATE playback_runs SET finished_at=NULL WHERE run_id=?1",[&job.playback_run_id]).map_err(error)?;}}
    write_job(&tx,&job)?;operations::link(&tx,operation.as_deref(),"job",&job.id,"result")?;operations::link(&tx,operation.as_deref(),"playback_run",&job.playback_run_id,"result")?;tx.commit().map_err(error)?;return Ok(job);
   }else{job.status="cancelled".into();job.deleted=true;write_job(&tx,&job)?;}
  }
  let mut job=origin.clone();job.id=uuid::Uuid::new_v4().to_string();job.replay_of=Some(id.clone());job.playback_run_id=uuid::Uuid::new_v4().to_string();job.playback_history=Default::default();job.source_id="local-ui".into();job.kind="speak".into();job.content.translation_state="not_needed".into();job.content.reading=Default::default();job.handled=false;job.archived=false;job.deleted=false;job.status="queued".into();job.error=None;job.wait_reason=None;job.ready_at=now_ms();job.created_at=now_ms();job.updated_at=now_ms();job.expires_at=None;job.speech.parts.retain(|part|!part.welcome);job.speech.next=0;job.speech.welcome_token=None;
  write_job(&tx,&job)?;tx.execute("INSERT INTO playback_runs VALUES(?1,?2,?3,?4,?5,NULL,NULL)",params![job.playback_run_id,id,job.id,token_hash(&job.text),now_ms()]).map_err(error)?;operations::link(&tx,operation.as_deref(),"job",&job.id,"created")?;operations::link(&tx,operation.as_deref(),"playback_run",&job.playback_run_id,"created")?;tx.commit().map_err(error)?;Ok(job)
 }).await
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    async fn fixture() -> (tempfile::TempDir, Database, Job) {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let source = Source {
            revision: 0,
            id: "local-ui".into(),
            name: "Synthetic local".into(),
            kind: "local".into(),
            enabled: true,
            summary_enabled: false,
            sensitivity: "normal".into(),
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 1,
        };
        db.save_source(&source, None).await.unwrap();
        let job = db
            .ingest(
                source,
                Incoming {
                    text: "Test statement.".into(),
                    title: "Original title".into(),
                    ..Default::default()
                },
                "speak".into(),
                None,
                0,
            )
            .await
            .unwrap()
            .0;
        (dir, db, job)
    }
    #[tokio::test]
    async fn successful_replays_are_events_on_one_visible_original_and_reuse_audio() {
        let (_dir, db, job) = fixture().await;
        db.ensure_playback_run(&job.id).await.unwrap();
        db.cache_speech_audio(&job.id, "voice-part", vec![1, 2, 3])
            .await
            .unwrap();
        assert!(db.complete_job(&job.id).await.unwrap());
        assert!(!db.complete_job(&job.id).await.unwrap());
        assert_eq!(db.job(&job.id).await.unwrap().playback_history.successes, 1);
        db.mark_handled(&job.id, true).await.unwrap();
        db.set_history_visibility(&job.id, "archive").await.unwrap();
        let before = db.job(&job.id).await.unwrap();
        let replay = db.enqueue_replay(&job.id).await.unwrap();
        let again = db.enqueue_replay(&job.id).await.unwrap();
        assert_eq!(replay.id, again.id);
        assert_eq!(db.jobs().await.unwrap().len(), 1);
        assert_eq!(db.unspoken_count().await.unwrap(), 0);
        assert_eq!(
            db.speech_audio(&replay.id, "voice-part").await.unwrap(),
            Some(vec![1, 2, 3])
        );
        db.edit_job(&replay.id, |j| {
            j.status = "playing".into();
            Ok(())
        })
        .await
        .unwrap();
        assert!(!db.complete_job(&replay.id).await.unwrap());
        assert!(!db.complete_job(&replay.id).await.unwrap());
        let done = db.job(&job.id).await.unwrap();
        assert_eq!(done.playback_history.successes, 2);
        assert_eq!(done.title, before.title);
        assert_eq!(done.created_at, before.created_at);
        assert_eq!(done.status, before.status);
        assert!(done.handled && done.archived);
        assert_eq!(done.original_text, before.original_text);
        let third = db.enqueue_replay(&job.id).await.unwrap();
        assert_ne!(third.id, replay.id);
        assert_eq!(db.jobs().await.unwrap().len(), 1);
    }
    #[tokio::test]
    async fn failed_and_interrupted_runs_resume_the_same_checkpoint_without_counting_twice() {
        let (_dir, db, job) = fixture().await;
        db.complete_job(&job.id).await.unwrap();
        let replay = db.enqueue_replay(&job.id).await.unwrap();
        let parts = vec![
            crate::domain::content::SpeechPart {
                text: "One.".into(),
                key: "one".into(),
                welcome: false,
            },
            crate::domain::content::SpeechPart {
                text: "Two.".into(),
                key: "two".into(),
                welcome: false,
            },
        ];
        db.speech_plan(&replay.id, "v".into(), parts.clone(), None)
            .await
            .unwrap();
        assert!(!db
            .speech_checkpoint(&replay.id, "v", 0, false)
            .await
            .unwrap());
        db.edit_job(&replay.id, |j| {
            j.status = "failed".into();
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(db.job(&job.id).await.unwrap().playback_history.successes, 0);
        let resumed = db.enqueue_replay(&job.id).await.unwrap();
        assert_eq!(resumed.id, replay.id);
        assert_eq!(resumed.speech.next, 1);
        assert_eq!(resumed.playback_run_id, replay.playback_run_id);
        db.edit_job(&replay.id, |j| {
            j.status = "playing".into();
            Ok(())
        })
        .await
        .unwrap();
        db.recover().await.unwrap();
        assert_eq!(db.enqueue_replay(&job.id).await.unwrap().speech.next, 1);
        assert!(db
            .speech_checkpoint(&replay.id, "v", 1, false)
            .await
            .unwrap());
        db.edit_job(&replay.id, |j| {
            j.status = "playing".into();
            Ok(())
        })
        .await
        .unwrap();
        db.recover().await.unwrap();
        let resumed = db.enqueue_replay(&job.id).await.unwrap();
        assert_eq!(resumed.speech.next, 2);
        db.complete_job(&replay.id).await.unwrap();
        db.complete_job(&replay.id).await.unwrap();
        assert_eq!(db.job(&job.id).await.unwrap().playback_history.successes, 1);
    }
    #[tokio::test]
    async fn deletion_cancels_replay_and_deleted_legacy_rows_never_reappear() {
        let (_dir, db, job) = fixture().await;
        db.complete_job(&job.id).await.unwrap();
        let replay = db.enqueue_replay(&job.id).await.unwrap();
        db.set_history_visibility(&job.id, "delete").await.unwrap();
        assert!(!db.valid_replay(&replay).await.unwrap());
        assert!(db.enqueue_replay(&job.id).await.is_err());
        assert!(db.jobs().await.unwrap().is_empty());
        assert!(!db.complete_job(&replay.id).await.unwrap());
        let stored = db.job(&replay.id).await.unwrap();
        assert!(stored.deleted);
        assert_eq!(stored.status, "cancelled");
    }
}
#[cfg(test)]
mod upgrade_tests {
    use super::*;
    #[tokio::test]
    async fn v5_history_is_unknown_instead_of_invented_and_deleted_replays_stay_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.sqlite");
        let db = Database::open(&path).unwrap();
        let source = Source {
            revision: 0,
            id: "local-ui".into(),
            name: "Local".into(),
            kind: "local".into(),
            enabled: true,
            summary_enabled: false,
            sensitivity: "normal".into(),
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 1,
        };
        db.save_source(&source, None).await.unwrap();
        let original = db
            .ingest(
                source.clone(),
                Incoming {
                    text: "Original statement.".into(),
                    title: "Original title".into(),
                    ..Default::default()
                },
                "speak".into(),
                None,
                0,
            )
            .await
            .unwrap()
            .0;
        db.complete_job(&original.id).await.unwrap();
        let deleted = db
            .ingest(
                source,
                Incoming {
                    text: "Old replay.".into(),
                    title: "重播 · Original title".into(),
                    ..Default::default()
                },
                "speak".into(),
                None,
                0,
            )
            .await
            .unwrap()
            .0;
        db.complete_job(&deleted.id).await.unwrap();
        db.set_history_visibility(&deleted.id, "delete")
            .await
            .unwrap();
        db.call(|c| {
            c.execute("UPDATE meta SET value='5' WHERE key='schema_version'", [])
                .map_err(error)?;
            Ok(())
        })
        .await
        .unwrap();
        let upgraded = Database::open(&path).unwrap();
        let old = upgraded.job(&original.id).await.unwrap();
        assert!(old.playback_history.earlier_unknown);
        assert_eq!(old.playback_history.successes, 0);
        assert_eq!(old.playback_history.last_success, None);
        assert_eq!(upgraded.jobs().await.unwrap().len(), 1);
        assert!(upgraded.job(&deleted.id).await.unwrap().deleted);
        assert!(upgraded.enqueue_replay(&deleted.id).await.is_err());
    }
}
#[cfg(test)]
mod regroup_tests {
    use super::*;
    #[tokio::test]
    async fn voice_or_segment_size_changes_keep_completed_text_not_an_unsafe_part_count() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let source = Source {
            revision: 0,
            id: "s".into(),
            name: "Synthetic".into(),
            kind: "local".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 1,
        };
        db.save_source(&source, None).await.unwrap();
        let job = db
            .ingest(
                source,
                Incoming {
                    text: "One. Two. Three.".into(),
                    ..Default::default()
                },
                "speak".into(),
                None,
                0,
            )
            .await
            .unwrap()
            .0;
        use crate::domain::content::SpeechPart;
        let make = |text: &str, key: &str| SpeechPart {
            text: text.into(),
            key: key.into(),
            welcome: false,
        };
        db.speech_plan(
            &job.id,
            "small".into(),
            vec![
                make("One. ", "old-one"),
                make("Two. ", "old-two"),
                make("Three.", "old-three"),
            ],
            None,
        )
        .await
        .unwrap();
        db.cache_speech_audio(&job.id, "old-one", vec![1])
            .await
            .unwrap();
        assert!(!db
            .speech_checkpoint(&job.id, "small", 0, false)
            .await
            .unwrap());
        let regrouped = db
            .speech_plan(
                &job.id,
                "large".into(),
                vec![make("One. Two. Three.", "full-large")],
                None,
            )
            .await
            .unwrap();
        assert_eq!(regrouped.next, 1);
        assert_eq!(regrouped.parts.len(), 2);
        assert_eq!(regrouped.parts[1].text, "Two. Three.");
        assert_ne!(regrouped.parts[0].key, "old-one");
        assert_eq!(
            db.speech_audio(&job.id, "old-one").await.unwrap(),
            Some(vec![1])
        );
        assert!(!regrouped.parts[..regrouped.next]
            .iter()
            .any(|p| p.text.contains("Two")));
    }
    #[tokio::test]
    async fn an_unplayed_text_revision_can_get_a_new_run_without_fabricating_a_success() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let source = Source {
            revision: 0,
            id: "s".into(),
            name: "Synthetic".into(),
            kind: "local".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 1,
        };
        db.save_source(&source, None).await.unwrap();
        let job = db
            .ingest(
                source,
                Incoming {
                    text: "First draft.".into(),
                    ..Default::default()
                },
                "speak".into(),
                None,
                0,
            )
            .await
            .unwrap()
            .0;
        db.ensure_playback_run(&job.id).await.unwrap();
        let old = db.job(&job.id).await.unwrap().playback_run_id;
        db.edit_job(&job.id, |j| {
            j.text = "Updated draft.".into();
            Ok(())
        })
        .await
        .unwrap();
        db.ensure_playback_run(&job.id).await.unwrap();
        let new = db.job(&job.id).await.unwrap();
        assert_ne!(old, new.playback_run_id);
        assert_eq!(new.playback_history.successes, 0);
    }
}
#[cfg(test)]
mod no_model_replay_tests {
    use super::*;
    #[tokio::test]
    async fn replay_never_creates_a_second_translation_or_points_job() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("db")).unwrap();
        let source = Source {
            revision: 0,
            id: "local-ui".into(),
            name: "Synthetic".into(),
            kind: "local".into(),
            enabled: true,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 1,
        };
        db.save_source(&source, None).await.unwrap();
        let job = db
            .ingest(
                source,
                Incoming {
                    text: "Briefing text.".into(),
                    ..Default::default()
                },
                "speak".into(),
                None,
                0,
            )
            .await
            .unwrap()
            .0;
        db.complete_job(&job.id).await.unwrap();
        db.edit_job(&job.id, |j| {
            j.content.translation_state = "pending".into();
            j.content.reading.state = "pending".into();
            Ok(())
        })
        .await
        .unwrap();
        let replay = db.enqueue_replay(&job.id).await.unwrap();
        assert_eq!(replay.content.translation_state, "not_needed");
        assert!(replay.content.reading.state.is_empty());
        let pending = db.translation_jobs().await.unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, job.id);
        assert_eq!(db.jobs().await.unwrap().len(), 1);
    }
}
