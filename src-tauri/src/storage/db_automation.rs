//! Transactional script intents. Only accepted work can be claimed; a started
//! script with no durable outcome is never automatically executed again.
use super::*;

pub(super) fn initialize(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS automation_dispatches(
        id TEXT PRIMARY KEY, event_id TEXT NOT NULL, rule_id TEXT NOT NULL,
        rule_version TEXT NOT NULL, rule_json TEXT, payload_json TEXT,
        UNIQUE(event_id,rule_id,rule_version));",
    )
    .map_err(error)
}

pub fn rule_version(rule: &AutomationRule) -> Result<String, String> {
    let mut value = serde_json::to_value(rule).map_err(error)?;
    // Preserve pre-revision event/version tombstones across the additive upgrade.
    if rule.revision == 0 {
        value
            .as_object_mut()
            .ok_or("Invalid rule")?
            .remove("revision");
    }
    Ok(operations::fingerprint("automation.rule", &value))
}

/// The caller holds the same transaction that commits the triggering business
/// change. Claims reference the exact event and rule version observed there.
pub(super) fn publish(
    conn: &Connection,
    event_id: &str,
    event: &str,
    source_id: Option<&str>,
    payload: serde_json::Value,
) -> Result<(), String> {
    let payload = serde_json::json!({"event":event,"source_id":source_id,"data":payload});
    let rules: Vec<AutomationRule> = list_json(conn, "SELECT data FROM automations ORDER BY id")?;
    for rule in rules {
        if !rule.enabled
            || rule.trigger != event
            || rule
                .source_id
                .as_deref()
                .is_some_and(|id| Some(id) != source_id)
        {
            continue;
        }
        let version = rule_version(&rule)?;
        let id = uuid::Uuid::new_v4().to_string();
        let inserted=conn.execute("INSERT OR IGNORE INTO automation_dispatches(id,event_id,rule_id,rule_version,rule_json,payload_json) VALUES(?1,?2,?3,?4,?5,?6)",params![id,event_id,rule.id,version,encode(&rule)?,encode(&payload)?]).map_err(error)?;
        if inserted == 0 {
            continue;
        }
        let now = now_ms();
        let run = AutomationRun {
            id: id.clone(),
            operation_id: Some(id.clone()),
            state: "accepted".into(),
            event_id: Some(event_id.into()),
            rule_version: Some(version.clone()),
            rule_id: rule.id.clone(),
            rule_name: rule.name.clone(),
            event: event.into(),
            started_at: now,
            finished_at: None,
            success: false,
            output: String::new(),
            error: None,
        };
        let key = token_hash(&serde_json::json!([event_id, rule.id, version]).to_string());
        conn.execute("INSERT INTO control_operations VALUES(?1,'automation',?2,'automation.run',?3,'accepted',?4,?4)",params![id,key,version,now]).map_err(error)?;
        conn.execute(
            "INSERT INTO automation_runs VALUES(?1,?2,?3)",
            params![id, now, encode(&run)?],
        )
        .map_err(error)?;
        operations::link(conn, Some(&id), "automation_run", &id, "created")?;
        if let Some(job) = payload["data"]["job_id"].as_str() {
            operations::link(conn, Some(&id), "job", job, "target")?;
        }
    }
    Ok(())
}

#[derive(Debug)]
pub struct ScriptIntent {
    pub run: AutomationRun,
    pub rule: AutomationRule,
    pub payload: serde_json::Value,
}

fn save_run(conn: &Connection, run: &AutomationRun) -> Result<(), String> {
    // UPDATE, not INSERT: clearing history during a running script must not
    // resurrect its output when that process eventually exits.
    conn.execute(
        "UPDATE automation_runs SET data=?2 WHERE id=?1",
        params![run.id, encode(run)?],
    )
    .map_err(error)?;
    Ok(())
}

/// Revoke unstarted work when configuration changes, inside the configuration
/// transaction. Reverting A -> B -> A must not revive an old A intent.
pub(super) fn cancel_pending(
    conn: &Connection,
    rule: Option<&str>,
    source: Option<&str>,
) -> Result<(), String> {
    let mut query=conn.prepare("SELECT a.id FROM automation_dispatches a JOIN control_operations o ON o.id=a.id WHERE o.state='accepted' AND (?1 IS NULL OR a.rule_id=?1) AND (?2 IS NULL OR json_extract(a.payload_json,'$.source_id')=?2)").map_err(error)?;
    let rows = query
        .query_map(params![rule, source], |row| row.get::<_, String>(0))
        .map_err(error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    drop(query);
    for id in rows {
        cancel_unstarted_id(conn, &id)?;
    }
    Ok(())
}
pub(super) fn cancel_unstarted_id(conn: &Connection, id: &str) -> Result<(), String> {
    let updated=conn.execute("UPDATE control_operations SET state='cancelled',updated_at=?2 WHERE id=?1 AND state='accepted'",params![id,now_ms()]).map_err(error)?;
    if updated == 1 {
        conn.execute(
            "UPDATE automation_dispatches SET rule_json=NULL,payload_json=NULL WHERE id=?1",
            [id],
        )
        .map_err(error)?;
        let raw: Option<String> = conn
            .query_row(
                "SELECT data FROM automation_runs WHERE id=?1",
                [id],
                |row| row.get(0),
            )
            .optional()
            .map_err(error)?;
        if let Some(raw) = raw {
            let mut run: AutomationRun = decode(raw)?;
            run.state = "cancelled".into();
            run.finished_at = Some(now_ms());
            run.error = Some("Cancelled before execution".into());
            save_run(conn, &run)?;
        }
    }
    Ok(())
}

impl Database {
    pub async fn stop_script_unknown(&self, mut run: AutomationRun) -> Result<(), String> {
        self.call(move|conn|{
            let tx=conn.transaction().map_err(error)?;
            if tx.execute("UPDATE control_operations SET state='outcome_unknown',updated_at=?2 WHERE id=?1 AND state='running'",params![run.id,now_ms()]).map_err(error)?==1{
                run.state="outcome_unknown".into();run.success=false;run.finished_at=Some(now_ms());run.error=Some("Execution stopped on request; external effects may already have occurred. This script will not be repeated automatically.".into());save_run(&tx,&run)?;
                tx.execute("UPDATE automation_dispatches SET rule_json=NULL,payload_json=NULL WHERE id=?1",[run.id]).map_err(error)?;
            }tx.commit().map_err(error)
        }).await
    }
    pub async fn publish_automation_event(
        &self,
        event_id: String,
        event: String,
        source_id: Option<String>,
        payload: serde_json::Value,
    ) -> Result<(), String> {
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            publish(&tx, &event_id, &event, source_id.as_deref(), payload)?;
            tx.commit().map_err(error)
        })
        .await
    }
    pub async fn claim_script(&self) -> Result<Option<ScriptIntent>, String> {
        self.call(|conn| {
            let tx=conn.transaction().map_err(error)?;
            let mut statement=tx.prepare("SELECT a.id,a.rule_json,a.payload_json,r.data FROM automation_dispatches a JOIN control_operations o ON o.id=a.id LEFT JOIN automation_runs r ON r.id=a.id WHERE o.state='accepted' ORDER BY o.created_at,a.id LIMIT 32").map_err(error)?;
            let rows=statement.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,Option<String>>(3)?))).map_err(error)?.collect::<Result<Vec<_>,_>>().map_err(error)?;drop(statement);
            for (id,rule_json,payload_json,run_json) in rows {
                let rule:AutomationRule=decode(rule_json)?;
                let current:Option<String>=tx.query_row("SELECT data FROM automations WHERE id=?1",[&rule.id],|row|row.get(0)).optional().map_err(error)?;
                let payload:serde_json::Value=decode(payload_json)?;
                let source_active=if let Some(source)=payload["source_id"].as_str(){
                    tx.query_row("SELECT COALESCE(json_extract(data,'$.enabled'),0) FROM sources WHERE id=?1",[source],|row|row.get::<_,bool>(0)).optional().map_err(error)?.unwrap_or(false)
                }else{true};
                let active=source_active && current.map(decode::<AutomationRule>).transpose()?.is_some_and(|current|current.enabled && rule_version(&current).ok()==rule_version(&rule).ok());
                let Some(raw)=run_json else {tx.execute("UPDATE control_operations SET state='cancelled',updated_at=?2 WHERE id=?1",params![id,now_ms()]).map_err(error)?;tx.execute("UPDATE automation_dispatches SET rule_json=NULL,payload_json=NULL WHERE id=?1",[id]).map_err(error)?;continue;};
                let mut run:AutomationRun=decode(raw)?;
                if !active {
                    run.state="cancelled".into();run.finished_at=Some(now_ms());run.error=Some("Rule changed or was disabled before execution".into());
                    tx.execute("UPDATE control_operations SET state='cancelled',updated_at=?2 WHERE id=?1 AND state='accepted'",params![id,now_ms()]).map_err(error)?;
                    tx.execute("UPDATE automation_dispatches SET rule_json=NULL,payload_json=NULL WHERE id=?1",[&id]).map_err(error)?;save_run(&tx,&run)?;continue;
                }
                run.state="running".into();run.started_at=now_ms();
                tx.execute("UPDATE control_operations SET state='running',updated_at=?2 WHERE id=?1 AND state='accepted'",params![id,now_ms()]).map_err(error)?;save_run(&tx,&run)?;
                let intent=ScriptIntent{run,rule,payload};tx.commit().map_err(error)?;return Ok(Some(intent));
            }
            tx.commit().map_err(error)?;Ok(None)
        }).await
    }
    pub async fn finish_script(&self, mut run: AutomationRun) -> Result<(), String> {
        self.call(move|conn| {
            let tx=conn.transaction().map_err(error)?;
            let updated=tx.execute("UPDATE control_operations SET state=?2,updated_at=?3 WHERE id=?1 AND state='running'",params![run.id,if run.success{"succeeded"}else{"failed"},now_ms()]).map_err(error)?;
            if updated==1 {
                run.state=if run.success{"succeeded"}else{"failed"}.into();run.finished_at=Some(now_ms());save_run(&tx,&run)?;
                tx.execute("UPDATE automation_dispatches SET rule_json=NULL,payload_json=NULL WHERE id=?1",[run.id]).map_err(error)?;
            }
            tx.commit().map_err(error)
        }).await
    }
    pub async fn recover_scripts(&self) -> Result<(), String> {
        self.call(|conn| {
            let tx=conn.transaction().map_err(error)?;
            let runs:Vec<AutomationRun>=list_json(&tx,"SELECT r.data FROM automation_runs r JOIN control_operations o ON o.id=r.id WHERE o.principal='automation' AND o.state IN ('running','outcome_unknown')")?;
            for mut run in runs {
                run.state="outcome_unknown".into();run.finished_at=Some(now_ms());run.success=false;
                run.error=Some("The service stopped after execution began; the external outcome is unknown. This script will not be repeated automatically.".into());save_run(&tx,&run)?;
                tx.execute("UPDATE control_operations SET state='outcome_unknown',updated_at=?2 WHERE id=?1",params![run.id,now_ms()]).map_err(error)?;
                tx.execute("UPDATE automation_dispatches SET rule_json=NULL,payload_json=NULL WHERE id=?1",[run.id]).map_err(error)?;
            }
            tx.commit().map_err(error)
        }).await
    }
}

impl Database {
    pub async fn automations(&self) -> Result<Vec<AutomationRule>, String> {
        self.call(|c| list_json(c, "SELECT data FROM automations ORDER BY id"))
            .await
    }
    pub async fn save_automation(&self, r: &AutomationRule) -> Result<AutomationRule, String> {
        let mut r = r.clone();
        let expected = crate::app::context::expected_configuration("automation_rule", &r.id);
        let operation = crate::app::context::operation_id();
        self.call(move|c|{let tx=c.transaction().map_err(error)?;
            if revisions::rule(&tx,&mut r,expected)?{automation::cancel_pending(&tx,Some(&r.id),None)?;}
            tx.execute("INSERT INTO automations(id,data) VALUES(?1,?2) ON CONFLICT(id) DO UPDATE SET data=excluded.data",params![r.id,encode(&r)?]).map_err(error)?;
            operations::link(&tx,operation.as_deref(),"automation_rule",&r.id,"result")?;tx.commit().map_err(error)?;Ok(r)
        }).await
    }
    pub async fn delete_automation(&self, id: &str) -> Result<(), String> {
        let expected = crate::app::context::expected_configuration("automation_rule", id);
        let id = id.to_owned();
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            revisions::deleted(&tx, "automation_rule", &id, expected)?;
            automation::cancel_pending(&tx, Some(&id), None)?;
            tx.execute("DELETE FROM automations WHERE id=?1", [id])
                .map_err(error)?;
            tx.commit().map_err(error)
        })
        .await
    }
    #[cfg(test)]
    pub async fn record_run(&self, r: AutomationRun) -> Result<(), String> {
        self.call(move |c| {
            c.execute(
                "INSERT OR REPLACE INTO automation_runs(id,created_at,data) VALUES(?1,?2,?3)",
                params![r.id, r.started_at, encode(&r)?],
            )
            .map_err(error)?;
            Ok(())
        })
        .await
    }
    pub async fn run_rows(&self) -> Result<Vec<AutomationRun>, String> {
        self.call(|conn|{let mut runs:Vec<AutomationRun>=list_json(conn,"SELECT json_set(data,'$.output','') FROM automation_runs ORDER BY created_at DESC,id DESC LIMIT 1")?;for run in &mut runs{run.output.clear();}Ok(runs)}).await
    }
    pub async fn run_detail(&self, id: &str) -> Result<AutomationRun, String> {
        let id = id.to_owned();
        self.call(move |conn| {
            let raw = conn
                .query_row(
                    "SELECT data FROM automation_runs WHERE id=?1",
                    [id],
                    |row| row.get(0),
                )
                .map_err(error)?;
            decode(raw)
        })
        .await
    }
    pub async fn runs(&self) -> Result<Vec<AutomationRun>, String> {
        self.call(|c| {
            list_json(
                c,
                "SELECT data FROM automation_runs ORDER BY created_at DESC, id DESC LIMIT 100",
            )
        })
        .await
    }
    pub async fn runs_page(
        &self,
        cursor: Option<(i64, String)>,
    ) -> Result<Vec<AutomationRun>, String> {
        self.call(move |c| {
            let (time,id) = cursor.map(|(time,id)| (Some(time),id)).unwrap_or((None,String::new()));
            let mut query = c.prepare("SELECT data FROM automation_runs WHERE (?1 IS NULL OR created_at < ?1 OR (created_at = ?1 AND id < ?2)) ORDER BY created_at DESC, id DESC LIMIT 51").map_err(error)?;
            let rows = query.query_map(params![time,id], |row| row.get::<_,String>(0)).map_err(error)?;
            rows.map(|row| decode(row.map_err(error)?)).collect()
        }).await
    }
}

#[cfg(test)]
#[path = "db_automation/tests.rs"]
mod tests;
