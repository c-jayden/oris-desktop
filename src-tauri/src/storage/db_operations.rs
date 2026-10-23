//! Durable control intent. Parameters/results containing business text or secrets
//! are deliberately absent from this ledger.
use super::*;
use serde::Deserialize;

pub(super) fn initialize(conn: &Connection) -> Result<(), String> {
    conn.execute_batch("CREATE TABLE IF NOT EXISTS control_operations(
        id TEXT PRIMARY KEY, principal TEXT NOT NULL, request_key TEXT NOT NULL,
        method TEXT NOT NULL, fingerprint TEXT NOT NULL, state TEXT NOT NULL,
        created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
        UNIQUE(principal,request_key));
        CREATE INDEX IF NOT EXISTS control_operations_state ON control_operations(state);
        CREATE TABLE IF NOT EXISTS operation_resources(
            operation_id TEXT NOT NULL REFERENCES control_operations(id),
            kind TEXT NOT NULL,resource_id TEXT NOT NULL,relation TEXT NOT NULL,
            PRIMARY KEY(operation_id,kind,resource_id,relation));
        CREATE INDEX IF NOT EXISTS operation_resource_lookup ON operation_resources(kind,resource_id);
        CREATE TABLE IF NOT EXISTS operation_cancellations(operation_id TEXT PRIMARY KEY REFERENCES control_operations(id),requested_at INTEGER NOT NULL);")
        .map_err(error)
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Resource {
    pub kind: String,
    pub id: String,
    pub relation: String,
}
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Operation {
    pub id: String,
    pub method: String,
    pub state: String,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default)]
    pub resources: Vec<Resource>,
    #[serde(default)]
    pub cancel_requested: bool,
}

#[derive(Debug)]
pub enum Claim {
    New(Operation),
    Existing(Operation),
    Conflict,
}

fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Operation> {
    Ok(Operation {
        id: row.get(0)?,
        method: row.get(1)?,
        state: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
        resources: Vec::new(),
        cancel_requested: false,
    })
}

pub(super) fn link(
    conn: &Connection,
    operation: Option<&str>,
    kind: &str,
    id: &str,
    relation: &str,
) -> Result<(), String> {
    if let Some(operation) = operation {
        if id.is_empty() || id.len() > 256 || id.chars().any(char::is_control) {
            return Err("Invalid operation resource identity".into());
        }
        conn.execute(
            "INSERT OR IGNORE INTO operation_resources VALUES(?1,?2,?3,?4)",
            params![operation, kind, id, relation],
        )
        .map_err(error)?;
    }
    Ok(())
}
fn with_resources(conn: &Connection, mut operation: Operation) -> Result<Operation, String> {
    operation.cancel_requested = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM operation_cancellations WHERE operation_id=?1)",
            [&operation.id],
            |row| row.get(0),
        )
        .map_err(error)?;
    let mut query=conn.prepare("SELECT kind,resource_id,relation FROM operation_resources WHERE operation_id=?1 ORDER BY kind,resource_id,relation").map_err(error)?;
    operation.resources = query
        .query_map([&operation.id], |row| {
            Ok(Resource {
                kind: row.get(0)?,
                id: row.get(1)?,
                relation: row.get(2)?,
            })
        })
        .map_err(error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(error)?;
    Ok(operation)
}
pub(super) fn playback_links(conn: &Connection, executor: &str, run: &str) -> Result<(), String> {
    conn.execute("INSERT OR IGNORE INTO operation_resources SELECT operation_id,'playback_run',?2,'created' FROM operation_resources WHERE kind='job' AND resource_id=?1 AND relation='created'",params![executor,run]).map_err(error)?;
    Ok(())
}
pub(super) fn review_delivery_links(
    conn: &Connection,
    review: &str,
    job: &str,
) -> Result<(), String> {
    conn.execute("INSERT OR IGNORE INTO operation_resources SELECT operation_id,'job',?2,'result' FROM operation_resources WHERE kind='mail_review' AND resource_id=?1",params![review,job]).map_err(error)?;
    Ok(())
}

pub use crate::domain::operation::fingerprint;

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Query {
    pub limit: usize,
    pub before: Option<(i64, String)>,
    pub state: Option<String>,
}
impl Default for Query {
    fn default() -> Self {
        Self {
            limit: 50,
            before: None,
            state: None,
        }
    }
}
#[derive(Serialize)]
pub struct Page {
    pub items: Vec<Operation>,
    pub next: Option<(i64, String)>,
}
pub use crate::domain::operation::terminal;

fn owner_operation(conn: &Connection, id: &str) -> Result<Option<Operation>, String> {
    conn.query_row("SELECT id,method,state,created_at,updated_at FROM control_operations WHERE id=?1 AND principal IN ('owner','automation')",[id],from_row).optional().map_err(error)?.map(|operation|with_resources(conn,operation)).transpose()
}

impl Database {
    /// Enqueue during future destruction, without spawning another async task.
    /// The shutdown database barrier then includes this uncertain-outcome marker.
    pub fn abandon_operation(&self, id: String) {
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        let replay = self.replay.clone();
        if self.sender.send(Box::new(move|conn|{
            if conn.execute("UPDATE control_operations SET state='outcome_unknown',updated_at=?2 WHERE id=?1 AND state='running'",params![id,now_ms()]).is_err(){log::error!("OPERATION_ABANDON_RECORD_FAILED; detail=redacted");}
            #[cfg(all(target_os="macos",feature="isolated-release"))]
            if let Some(fence)=replay.lock().ok().and_then(|value|value.clone()){if fence.checkpoint(conn).is_err(){log::error!("OPERATION_ABANDON_FENCE_FAILED; detail=redacted");}}
        })).is_err(){log::error!("OPERATION_ABANDON_QUEUE_CLOSED; detail=redacted");}
    }
    pub async fn claim_operation(
        &self,
        principal: &str,
        key: &str,
        method: &str,
        fingerprint: &str,
    ) -> Result<Claim, String> {
        let (principal, key, method, fingerprint) = (
            principal.to_owned(),
            key.to_owned(),
            method.to_owned(),
            fingerprint.to_owned(),
        );
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            let old = tx.query_row("SELECT id,method,state,created_at,updated_at,fingerprint FROM control_operations WHERE principal=?1 AND request_key=?2",params![principal,key],|row| Ok((from_row(row)?,row.get::<_,String>(5)?))).optional().map_err(error)?;
            if let Some((operation,hash)) = old { return Ok(if hash == fingerprint && operation.method == method { Claim::Existing(with_resources(&tx,operation)?) } else { Claim::Conflict }); }
            let now = now_ms();
            let operation = Operation { id:uuid::Uuid::new_v4().to_string(),method,state:"accepted".into(),created_at:now,updated_at:now,resources:Vec::new(),cancel_requested:false };
            tx.execute("INSERT INTO control_operations VALUES(?1,?2,?3,?4,?5,'accepted',?6,?6)",params![operation.id,principal,key,operation.method,fingerprint,now]).map_err(error)?;
            tx.commit().map_err(error)?;
            Ok(Claim::New(operation))
        }).await
    }
    pub async fn transition_operation(
        &self,
        id: &str,
        expected: &str,
        next: &str,
    ) -> Result<bool, String> {
        if !matches!(
            (expected, next),
            ("accepted", "running" | "cancelled")
                | (
                    "running",
                    "succeeded" | "failed" | "cancelled" | "outcome_unknown"
                )
        ) {
            return Err("Invalid operation transition".into());
        }
        let (id, expected, next) = (id.to_owned(), expected.to_owned(), next.to_owned());
        self.call(move |conn| {
            Ok(conn
                .execute(
                    "UPDATE control_operations SET state=?3,updated_at=?4 WHERE id=?1 AND state=?2",
                    params![id, expected, next, now_ms()],
                )
                .map_err(error)?
                == 1)
        })
        .await
    }
    /// Called once under the executor lock, before workers/control mutations start.
    pub async fn recover_operations(&self) -> Result<(), String> {
        self.call(|conn| {
            conn.execute("UPDATE control_operations SET state='outcome_unknown',updated_at=?1 WHERE state='running'",[now_ms()]).map_err(error)?;
            Ok(())
        }).await
    }
    pub async fn operation(&self, id: &str, principal: &str) -> Result<Option<Operation>, String> {
        let (id, principal) = (id.to_owned(), principal.to_owned());
        self.call(move |conn| conn.query_row("SELECT id,method,state,created_at,updated_at FROM control_operations WHERE id=?1 AND principal=?2",params![id,principal],from_row).optional().map_err(error)?.map(|operation|with_resources(conn,operation)).transpose()).await
    }
    pub async fn link_operation(
        &self,
        operation: &str,
        kind: &str,
        id: &str,
        relation: &str,
    ) -> Result<(), String> {
        let (operation, kind, id, relation) = (
            operation.to_owned(),
            kind.to_owned(),
            id.to_owned(),
            relation.to_owned(),
        );
        self.call(move |conn| link(conn, Some(&operation), &kind, &id, &relation))
            .await
    }
    pub async fn owner_operation(&self, id: &str) -> Result<Option<Operation>, String> {
        let id = id.to_owned();
        self.call(move |conn| owner_operation(conn, &id)).await
    }
    pub async fn operation_page(&self, query: Query) -> Result<Page, String> {
        if !(1..=100).contains(&query.limit)
            || query.state.as_deref().is_some_and(|state| {
                !matches!(
                    state,
                    "accepted"
                        | "running"
                        | "succeeded"
                        | "failed"
                        | "cancelled"
                        | "outcome_unknown"
                )
            })
            || query.before.as_ref().is_some_and(|(_, id)| id.len() > 128)
        {
            return Err("Invalid operation query".into());
        }
        self.call(move|conn|{
            let (time,id)=query.before.map(|(time,id)|(Some(time),id)).unwrap_or((None,String::new()));
            let mut statement=conn.prepare("SELECT id,method,state,created_at,updated_at FROM control_operations WHERE principal IN ('owner','automation') AND (?1 IS NULL OR state=?1) AND (?2 IS NULL OR created_at<?2 OR (created_at=?2 AND id<?3)) ORDER BY created_at DESC,id DESC LIMIT ?4").map_err(error)?;
            let mut items=statement.query_map(params![query.state,time,id,query.limit+1],from_row).map_err(error)?.collect::<Result<Vec<_>,_>>().map_err(error)?;drop(statement);
            let more=items.len()>query.limit;items.truncate(query.limit);let next=if more{items.last().map(|operation|(operation.created_at,operation.id.clone()))}else{None};
            let items=items.into_iter().map(|operation|with_resources(conn,operation)).collect::<Result<_,_>>()?;Ok(Page{items,next})
        }).await
    }
    pub async fn request_operation_cancel(&self, id: &str) -> Result<Option<Operation>, String> {
        let id = id.to_owned();
        self.call(move |conn| {
            let tx = conn.transaction().map_err(error)?;
            let Some(operation) = owner_operation(&tx, &id)? else {
                return Ok(None);
            };
            if !terminal(&operation.state) {
                tx.execute(
                    "INSERT OR IGNORE INTO operation_cancellations VALUES(?1,?2)",
                    params![id, now_ms()],
                )
                .map_err(error)?;
                if operation.state == "accepted" {
                    automation::cancel_unstarted_id(&tx, &id)?;
                }
            }
            let operation = owner_operation(&tx, &id)?;
            tx.commit().map_err(error)?;
            Ok(operation)
        })
        .await
    }
    pub async fn operation_cancel_requested(&self, id: &str) -> Result<bool, String> {
        let id = id.to_owned();
        self.call(move |conn| {
            conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM operation_cancellations WHERE operation_id=?1)",
                [id],
                |row| row.get(0),
            )
            .map_err(error)
        })
        .await
    }
    pub async fn wait_operation_cancel(&self, id: &str) {
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            if self.operation_cancel_requested(id).await.unwrap_or(false) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    #[tokio::test]
    async fn source_intent_survives_failed_file_transaction_without_claiming_a_committed_result() {
        use crate::app::context::{Call, Session, CALL};
        use std::sync::{atomic::AtomicBool, Arc};
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("db");
        let env =
            crate::storage::env_file::EnvStore::open(root.path(), Default::default()).unwrap();
        let db = Database::open(&path)
            .unwrap()
            .with_files(root.path(), env)
            .await
            .unwrap();
        let Claim::New(op) = db
            .claim_operation("owner", "create-uncertain", "create_source", "hash")
            .await
            .unwrap()
        else {
            panic!()
        };
        db.transition_operation(&op.id, "accepted", "running")
            .await
            .unwrap();
        db.call(|c|c.execute_batch("CREATE TABLE intent_parent(id INTEGER PRIMARY KEY);CREATE TABLE intent_child(parent INTEGER REFERENCES intent_parent(id) DEFERRABLE INITIALLY DEFERRED);CREATE TRIGGER reject_source AFTER INSERT ON sources WHEN NEW.id='intent-source' BEGIN INSERT INTO intent_child VALUES(1); END;").map_err(error)).await.unwrap();
        let before = std::fs::read(root.path().join("config.toml")).unwrap();
        let source = Source {
            revision: 0,
            id: "intent-source".into(),
            name: "Fixture".into(),
            kind: "webhook".into(),
            enabled: false,
            sensitivity: "normal".into(),
            summary_enabled: false,
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 1,
        };
        let call = Call {
            session: Session::new(uuid::Uuid::new_v4(), Arc::new(AtomicBool::new(true))),
            expected_settings_revision: None,
            operation_id: Some(op.id.clone()),
            expected_configuration: None,
        };
        assert!(CALL
            .scope(call, db.save_source(&source, None))
            .await
            .is_err());
        assert_eq!(
            std::fs::read(root.path().join("config.toml")).unwrap(),
            before
        );
        assert!(db.source(&source.id).await.is_err());
        db.recover_operations().await.unwrap();
        let stored = db.owner_operation(&op.id).await.unwrap().unwrap();
        assert_eq!(stored.state, "outcome_unknown");
        assert!(stored
            .resources
            .iter()
            .any(|resource| resource.kind == "source"
                && resource.id == source.id
                && resource.relation == "intent"));
        assert!(!stored
            .resources
            .iter()
            .any(|resource| resource.relation == "result"));
    }
    #[tokio::test]
    async fn duplicate_conflict_and_crash_do_not_repeat_unknown_effects() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("fixture.sqlite")).unwrap();
        let Claim::New(op) = db
            .claim_operation("owner", "key", "rotate_source_token", "hash")
            .await
            .unwrap()
        else {
            panic!()
        };
        assert!(matches!(
            db.claim_operation("owner", "key", "rotate_source_token", "hash")
                .await
                .unwrap(),
            Claim::Existing(_)
        ));
        assert!(matches!(
            db.claim_operation("owner", "key", "rotate_source_token", "changed")
                .await
                .unwrap(),
            Claim::Conflict
        ));
        assert!(db
            .transition_operation(&op.id, "accepted", "running")
            .await
            .unwrap());
        assert!(!db
            .transition_operation(&op.id, "accepted", "running")
            .await
            .unwrap());
        db.recover_operations().await.unwrap();
        assert_eq!(
            db.operation(&op.id, "owner").await.unwrap().unwrap().state,
            "outcome_unknown"
        );
        assert!(db.operation(&op.id, "different").await.unwrap().is_none());
        assert!(db
            .transition_operation(&op.id, "outcome_unknown", "running")
            .await
            .is_err());
    }
    #[tokio::test]
    async fn abandoned_operation_is_recorded_before_the_shutdown_barrier() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(&dir.path().join("fixture.sqlite")).unwrap();
        let Claim::New(op) = db
            .claim_operation("owner", "fixture-key", "fixture", "hash")
            .await
            .unwrap()
        else {
            panic!()
        };
        db.transition_operation(&op.id, "accepted", "running")
            .await
            .unwrap();
        db.abandon_operation(op.id.clone());
        db.call(|_| Ok(())).await.unwrap();
        assert_eq!(
            db.operation(&op.id, "owner").await.unwrap().unwrap().state,
            "outcome_unknown"
        );
    }
    #[tokio::test]
    async fn cancellation_distinguishes_unstarted_running_and_terminal_work() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("fixture.sqlite")).unwrap();
        let Claim::New(first) = db
            .claim_operation("owner", "first", "fixture", "hash")
            .await
            .unwrap()
        else {
            panic!()
        };
        let first = db
            .request_operation_cancel(&first.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first.state, "cancelled");
        assert!(first.cancel_requested);
        assert!(!db
            .transition_operation(&first.id, "accepted", "running")
            .await
            .unwrap());
        let Claim::New(running) = db
            .claim_operation("owner", "running", "fixture", "hash")
            .await
            .unwrap()
        else {
            panic!()
        };
        db.transition_operation(&running.id, "accepted", "running")
            .await
            .unwrap();
        let requested = db
            .request_operation_cancel(&running.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(requested.state, "running");
        assert!(requested.cancel_requested);
        tokio::time::timeout(
            std::time::Duration::from_secs(1),
            db.wait_operation_cancel(&running.id),
        )
        .await
        .unwrap();
        db.abandon_operation(running.id.clone());
        assert_eq!(
            db.owner_operation(&running.id)
                .await
                .unwrap()
                .unwrap()
                .state,
            "outcome_unknown"
        );
        let Claim::New(completed) = db
            .claim_operation("owner", "completed", "fixture", "hash")
            .await
            .unwrap()
        else {
            panic!()
        };
        db.transition_operation(&completed.id, "accepted", "running")
            .await
            .unwrap();
        db.transition_operation(&completed.id, "running", "succeeded")
            .await
            .unwrap();
        let completed = db
            .request_operation_cancel(&completed.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(completed.state, "succeeded");
        assert!(!completed.cancel_requested);
        let Claim::New(other) = db
            .claim_operation("future-agent", "other", "fixture", "hash")
            .await
            .unwrap()
        else {
            panic!()
        };
        assert!(db
            .request_operation_cancel(&other.id)
            .await
            .unwrap()
            .is_none());
    }
    #[tokio::test]
    async fn operation_pages_keep_stable_order_and_hide_other_principals() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("fixture.sqlite")).unwrap();
        for index in 0..5 {
            db.claim_operation(
                if index == 4 { "automation" } else { "owner" },
                &format!("key-{index}"),
                "fixture",
                "hash",
            )
            .await
            .unwrap();
        }
        db.claim_operation("future-agent", "private", "fixture", "hash")
            .await
            .unwrap();
        db.call(|conn| {
            conn.execute("UPDATE control_operations SET created_at=42", [])
                .map_err(error)?;
            Ok(())
        })
        .await
        .unwrap();
        let mut cursor = None;
        let mut ids = std::collections::HashSet::new();
        loop {
            let page = db
                .operation_page(Query {
                    limit: 2,
                    before: cursor,
                    state: None,
                })
                .await
                .unwrap();
            for item in page.items {
                assert!(ids.insert(item.id));
            }
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(ids.len(), 5);
        assert!(db
            .operation_page(Query {
                limit: 101,
                ..Default::default()
            })
            .await
            .is_err());
    }
    #[tokio::test]
    async fn job_playback_links_survive_lost_response_and_failed_link_rolls_back_input() {
        use crate::app::context::{Call, Session, CALL};
        use std::sync::{atomic::AtomicBool, Arc};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.sqlite");
        let db = Database::open(&path).unwrap();
        let source = Source {
            revision: 0,
            id: "fixture".into(),
            name: "Fixture".into(),
            kind: "webhook".into(),
            enabled: true,
            summary_enabled: false,
            sensitivity: "normal".into(),
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 0,
        };
        db.save_source(&source, None).await.unwrap();
        let Claim::New(op) = db
            .claim_operation("owner", "fixture-key", "submit_speech", "hash")
            .await
            .unwrap()
        else {
            panic!()
        };
        let call = |operation_id| Call {
            session: Session::new(uuid::Uuid::new_v4(), Arc::new(AtomicBool::new(true))),
            expected_settings_revision: None,
            operation_id: Some(operation_id),
            expected_configuration: None,
        };
        let input = Incoming {
            text: "Private fixture body".into(),
            ..Default::default()
        };
        let (job, _) = CALL
            .scope(
                call(op.id.clone()),
                db.ingest(source.clone(), input.clone(), "speak".into(), None, 0),
            )
            .await
            .unwrap();
        db.ensure_playback_run(&job.id).await.unwrap();
        let job = db.job(&job.id).await.unwrap();
        let reopened = Database::open(&path).unwrap();
        let Claim::Existing(retry) = reopened
            .claim_operation("owner", "fixture-key", "submit_speech", "hash")
            .await
            .unwrap()
        else {
            panic!()
        };
        assert!(retry
            .resources
            .iter()
            .any(|resource| resource.kind == "job" && resource.id == job.id));
        assert!(retry
            .resources
            .iter()
            .any(|resource| resource.kind == "playback_run" && resource.id == job.playback_run_id));
        assert!(!serde_json::to_string(&retry)
            .unwrap()
            .contains("Private fixture body"));
        assert!(CALL
            .scope(
                call("missing-operation".into()),
                db.ingest(
                    source,
                    input,
                    "speak".into(),
                    Some("not-accepted".into()),
                    0
                )
            )
            .await
            .is_err());
        assert_eq!(db.jobs().await.unwrap().len(), 1);
        let receipts: i64 = db
            .call(|c| {
                c.query_row(
                    "SELECT COUNT(*) FROM receipts WHERE key='not-accepted'",
                    [],
                    |r| r.get(0),
                )
                .map_err(error)
            })
            .await
            .unwrap();
        assert_eq!(receipts, 0);
    }
    #[test]
    fn fingerprint_ignores_object_order_but_keeps_array_order() {
        let a = serde_json::json!({"a":1,"b":{"c":2,"d":3}});
        let b = serde_json::from_str("{\"b\":{\"d\":3,\"c\":2},\"a\":1}").unwrap();
        assert_eq!(fingerprint("method", &a), fingerprint("method", &b));
        assert_ne!(
            fingerprint("method", &serde_json::json!([1, 2])),
            fingerprint("method", &serde_json::json!([2, 1]))
        );
    }
}
