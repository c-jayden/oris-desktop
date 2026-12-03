// Accept local clients and provide the shared connection state used by request handlers.
mod connection;
mod requests;
use super::{
    dispatch,
    events::Events,
    framed_writer::FramedWriter,
    protocol::{self, Request},
};
use crate::{
    app::{
        context::{self, Call, Session, SessionEnd},
        core::Core,
    },
    storage::db::operations::{self, Claim},
};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::{broadcast, watch, Mutex, Semaphore},
};

pub struct Server {
    pub core: Arc<Core>,
    pub events: Arc<Events>,
    pub token: String,
    pub stop: watch::Sender<bool>,
    pub workers_enabled: bool,
    pub leases: Arc<super::leases::Leases>,
    pub preview_control: tokio::sync::Mutex<()>,
    pub request_slots: Arc<Semaphore>,
    pub safety_slots: Arc<Semaphore>,
    pub requests: crate::app::tasks::BackgroundTasks,
    pub preview_slots: Arc<Semaphore>,
}

fn error(id: Value, code: &'static str, message: &'static str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
fn same_token(expected: &str, supplied: &str) -> bool {
    let mut difference = expected.len() ^ supplied.len();
    for (i, byte) in expected.bytes().enumerate() {
        difference |= (byte ^ supplied.as_bytes().get(i).copied().unwrap_or(0)) as usize;
    }
    difference == 0
}
fn public(method: &str) -> bool {
    matches!(
        method,
        "get_snapshot"
            | "get_permissions"
            | "unlock_history"
            | "lock_history"
            | "unlock_history_face"
            | "set_muted"
            | "player_action"
            | "check_and_speak"
            | "presence_action"
    )
}
fn ephemeral(method: &str) -> bool {
    matches!(
        method,
        "unlock_history"
            | "lock_history"
            | "unlock_history_face"
            | "get_camera_frame"
            | "stop_camera_preview"
            | "start_camera_preview"
    )
}
fn read(method: &str) -> bool {
    method.starts_with("get_")
        || matches!(
            method,
            "preview_reminder_batch" | "preview_reminders_from_text"
        )
}

fn configuration_expectation(
    request: &Request,
) -> Result<Option<context::Expectation>, (&'static str, &'static str)> {
    let params = &request.params;
    let (kind, id, embedded) = match request.method.as_str() {
        "save_secret" | "remove_secret" | "secrets.set" | "secrets.remove" => (
            "credential",
            params["name"].as_str().filter(|name| {
                matches!(
                    *name,
                    "minimax"
                        | "minimax_cn"
                        | "minimax_global"
                        | "minimax_custom"
                        | "tts_openai"
                        | "summary"
                        | "summary_fallback"
                        | "calendar_ics"
                )
            }),
            None,
        ),
        "save_source" => (
            "source",
            params["source"]["id"].as_str(),
            params["source"]["revision"].as_u64(),
        ),
        "mail_setup" if params["save"] == true => (
            "source",
            params["draft"]["id"].as_str(),
            params["draft"]["revision"].as_u64(),
        ),
        "rotate_source_token" | "delete_source" => ("source", params["id"].as_str(), None),
        "save_sms_topics" => ("source", params["source_id"].as_str(), None),
        "save_notification_apps" if params["source_id"].is_string() => {
            ("source", params["source_id"].as_str(), None)
        }
        "save_automation"
            if params["rule"]["id"]
                .as_str()
                .is_some_and(|id| !id.is_empty()) =>
        {
            (
                "automation_rule",
                params["rule"]["id"].as_str(),
                params["rule"]["revision"].as_u64(),
            )
        }
        "delete_automation" => ("automation_rule", params["id"].as_str(), None),
        _ => return Ok(None),
    };
    let id = id
        .filter(|id| !id.is_empty() && id.len() <= 128)
        .ok_or(("invalid_params", "Configuration ID required"))?;
    let revision = request.expected_revision.or(embedded).ok_or((
        "revision_required",
        "Read the configuration and supply its draft revision before saving",
    ))?;
    if embedded.is_some_and(|embedded| embedded != revision) {
        return Err(("invalid_params", "Conflicting configuration revisions"));
    }
    let id = if kind == "credential" && crate::storage::secrets::is_minimax_alias(id) {
        let origin = crate::storage::secrets::requested_minimax_origin(
            id,
            params["expected_origin"].as_str(),
        )
        .map_err(|_| {
            (
                "invalid_params",
                "Matching MiniMax expected_origin required",
            )
        })?;
        crate::storage::secrets::minimax_origin_slot(&origin)
            .map_err(|_| ("invalid_params", "Invalid MiniMax origin"))?
    } else {
        id.to_owned()
    };
    Ok(Some(context::Expectation {
        kind: kind.into(),
        id,
        revision,
    }))
}

struct OperationOutcome {
    core: Arc<Core>,
    id: Option<String>,
}
impl Drop for OperationOutcome {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            self.core.db.abandon_operation(id);
        }
    }
}

#[cfg(test)]
#[path = "server/tests.rs"]
mod tests;
