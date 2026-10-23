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
#[path = "db_operations/tests.rs"]
mod tests;
