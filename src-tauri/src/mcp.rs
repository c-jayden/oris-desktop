//! Built-in Model Context Protocol (MCP) stdio server for AI agents.
//! Speaks JSON-RPC 2.0 over newline-delimited stdin/stdout and forwards actions
//! to the local authenticated `oris-service` control channel.
use serde_json::{json, Value};
use std::{
    io::{BufRead, Write},
    path::Path,
};

const PROTOCOL_VERSION: &str = "2024-11-05";

pub fn tools_manifest() -> Value {
    json!({
        "tools": [
            {
                "name": "oris_speak",
                "description": "Queue exact speech text for ORIS Desktop to speak aloud (or display via caption HUD according to user settings).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "text": {
                            "type": "string",
                            "description": "Exact text ORIS should speak to the user (1-10000 chars)."
                        }
                    },
                    "required": ["text"],
                    "additionalProperties": false
                }
            },
            {
                "name": "oris_create_reminder",
                "description": "Schedule a one-time voice reminder in ORIS Desktop.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "text": {
                            "type": "string",
                            "description": "Reminder message to speak when due."
                        },
                        "at": {
                            "description": "Due time as RFC3339 timestamp (e.g. '2026-12-03T15:30:00+08:00') or Unix epoch milliseconds."
                        }
                    },
                    "required": ["text", "at"],
                    "additionalProperties": false
                }
            },
            {
                "name": "oris_list_reminders",
                "description": "List pending reminders and recurring reminder plans in ORIS Desktop.",
                "inputSchema": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }
            },
            {
                "name": "oris_presence_status",
                "description": "Read current desktop presence state (present/away/locked), meeting/mute/caption status, and pending speech counts without reading private message bodies.",
                "inputSchema": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }
            },
            {
                "name": "oris_playback_control",
                "description": "Control ORIS playback or check for queued messages.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "action": {
                            "type": "string",
                            "enum": ["check_and_speak", "pause", "resume", "skip", "stop", "mute", "unmute"],
                            "description": "Playback control action to execute."
                        }
                    },
                    "required": ["action"],
                    "additionalProperties": false
                }
            },
            {
                "name": "oris_reminder_action",
                "description": "Update an existing reminder occurrence (snooze 10 minutes, mark handled, or cancel).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "id": {
                            "type": "string",
                            "description": "Reminder job ID."
                        },
                        "action": {
                            "type": "string",
                            "enum": ["snooze", "handled", "cancel"],
                            "description": "Action to apply to the reminder."
                        }
                    },
                    "required": ["id", "action"],
                    "additionalProperties": false
                }
            }
        ]
    })
}

pub fn parse_due_ms(value: &Value) -> Result<i64, String> {
    if let Some(ms) = value.as_i64() {
        if ms > 0 {
            return Ok(ms);
        }
        return Err("Reminder timestamp must be positive".into());
    }
    if let Some(raw) = value.as_str() {
        let trimmed = raw.trim();
        if let Ok(ms) = trimmed.parse::<i64>() {
            if ms > 0 {
                return Ok(ms);
            }
        }
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(trimmed) {
            return Ok(dt.timestamp_millis());
        }
        return Err(
            "Invalid reminder timestamp; provide RFC3339 or Unix epoch milliseconds".into(),
        );
    }
    Err("Reminder timestamp must be an RFC3339 string or Unix epoch milliseconds".into())
}

fn ok_response(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn error_response(id: Value, code: i32, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into()
        }
    })
}

fn tool_text_result(payload: Value, is_error: bool) -> Value {
    let text = serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string());
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": is_error
    })
}

fn write_request_key(tool: &str, args: &Value) -> String {
    if let Some(supplied) = args
        .get("idempotency_key")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| {
            !value.is_empty() && value.len() <= 80 && !value.chars().any(char::is_control)
        })
    {
        return format!("mcp:{tool}:{supplied}");
    }
    format!("mcp:{tool}:{}", uuid::Uuid::new_v4())
}

pub async fn handle_request<F, Fut>(request: Value, call_service: F) -> Option<Value>
where
    F: FnOnce(String, Value, Option<String>) -> Fut,
    Fut: std::future::Future<Output = Result<Value, String>>,
{
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    let id = request.get("id").cloned();
    // JSON-RPC notifications have no id and require no reply.
    let Some(id) = id else {
        return None;
    };
    match method {
        "initialize" => Some(ok_response(
            id,
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "oris-desktop",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        )),
        "ping" => Some(ok_response(id, json!({}))),
        "tools/list" => Some(ok_response(id, tools_manifest())),
        "tools/call" => {
            let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let dispatched = match name {
                "oris_speak" => {
                    let Some(text) = args
                        .get("text")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    else {
                        return Some(ok_response(
                            id,
                            tool_text_result(json!({"error": "text is required"}), true),
                        ));
                    };
                    call_service(
                        "submit_speech".into(),
                        json!({ "text": text }),
                        Some(write_request_key(name, &args)),
                    )
                    .await
                }
                "oris_create_reminder" => {
                    let Some(text) = args
                        .get("text")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    else {
                        return Some(ok_response(
                            id,
                            tool_text_result(json!({"error": "text is required"}), true),
                        ));
                    };
                    let due = match args
                        .get("at")
                        .ok_or("at is required")
                        .and_then(|v| parse_due_ms(v).map_err(|_| "invalid at timestamp"))
                    {
                        Ok(ms) => ms,
                        Err(msg) => {
                            return Some(ok_response(
                                id,
                                tool_text_result(json!({"error": msg}), true),
                            ))
                        }
                    };
                    call_service(
                        "create_reminder".into(),
                        json!({ "text": text, "at": due }),
                        Some(write_request_key(name, &args)),
                    )
                    .await
                }
                "oris_list_reminders" => {
                    call_service("get_reminders".into(), json!({}), None).await
                }
                "oris_presence_status" => call_service("get_snapshot".into(), json!({}), None)
                    .await
                    .map(|snapshot| {
                        json!({
                            "presence": snapshot["presence"],
                            "playback": snapshot["playback"],
                            "muted": snapshot["settings"]["muted"],
                            "muted_until": snapshot["settings"]["muted_until"],
                            "caption_mode": snapshot["settings"]["caption_mode"],
                            "tts_billing_blocked": snapshot["tts_billing_blocked"],
                            "counts": snapshot["counts"],
                        })
                    }),
                "oris_playback_control" => {
                    let action = args.get("action").and_then(Value::as_str).unwrap_or("");
                    let key = Some(write_request_key(name, &args));
                    match action {
                        "check_and_speak" => {
                            call_service("check_and_speak".into(), json!({}), key).await
                        }
                        "pause" | "resume" | "skip" | "stop" => {
                            call_service("player_action".into(), json!({ "action": action }), key)
                                .await
                        }
                        "mute" => {
                            call_service("set_muted".into(), json!({ "muted": true }), key).await
                        }
                        "unmute" => {
                            call_service("set_muted".into(), json!({ "muted": false }), key).await
                        }
                        _ => Err("Unsupported playback action".into()),
                    }
                }
                "oris_reminder_action" => {
                    let id_arg = args.get("id").and_then(Value::as_str).unwrap_or("");
                    let action = args.get("action").and_then(Value::as_str).unwrap_or("");
                    if id_arg.is_empty() || !matches!(action, "snooze" | "handled" | "cancel") {
                        Err(
                            "Valid reminder id and action (snooze/handled/cancel) are required"
                                .into(),
                        )
                    } else {
                        call_service(
                            "job_action".into(),
                            json!({ "id": id_arg, "action": action }),
                            Some(write_request_key(name, &args)),
                        )
                        .await
                    }
                }
                _ => {
                    return Some(error_response(
                        id,
                        -32601,
                        format!("Unknown MCP tool: {name}"),
                    ))
                }
            };
            match dispatched {
                Ok(result) => Some(ok_response(id, tool_text_result(result, false))),
                Err(error) => Some(ok_response(
                    id,
                    tool_text_result(json!({ "error": error }), true),
                )),
            }
        }
        _ => Some(error_response(
            id,
            -32601,
            format!("Unsupported MCP method: {method}"),
        )),
    }
}

#[cfg(any(unix, all(windows, feature = "isolated-release")))]
pub fn serve_stdio(data_dir: &Path) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "Cannot initialize MCP stdio runtime")?;
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| format!("MCP stdin read failed: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed: Value = match serde_json::from_str(trimmed) {
            Ok(value) => value,
            Err(_) => {
                let err = error_response(Value::Null, -32700, "Invalid JSON-RPC payload");
                let _ = writeln!(out, "{err}");
                let _ = out.flush();
                continue;
            }
        };
        let dir = data_dir.to_path_buf();
        let response = runtime.block_on(handle_request(
            parsed,
            move |method, params, request_key| async move {
                let mut client = crate::control::client::Client::connect(&dir).await?;
                client.call(&method, params, request_key.as_deref()).await
            },
        ));
        if let Some(reply) = response {
            writeln!(out, "{reply}").map_err(|e| format!("MCP stdout write failed: {e}"))?;
            out.flush()
                .map_err(|e| format!("MCP stdout flush failed: {e}"))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn handles_initialize_list_and_speak_calls() {
        let init = handle_request(
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
            |_, _, _| async { Ok(json!({})) },
        )
        .await
        .unwrap();
        assert_eq!(init["result"]["protocolVersion"], PROTOCOL_VERSION);

        let list = handle_request(
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            |_, _, _| async { Ok(json!({})) },
        )
        .await
        .unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 6);

        let spoke = handle_request(
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "oris_speak",
                    "arguments": { "text": "Build finished" }
                }
            }),
            |method, params, request_key| async move {
                assert_eq!(method, "submit_speech");
                assert_eq!(params["text"], "Build finished");
                assert!(request_key
                    .as_deref()
                    .is_some_and(|key| key.starts_with("mcp:oris_speak:")));
                Ok(json!({ "id": "job-1", "status": "queued" }))
            },
        )
        .await
        .unwrap();
        assert_eq!(spoke["result"]["isError"], false);

        let notif = handle_request(
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            |_, _, _| async { Ok(json!({})) },
        )
        .await;
        assert!(notif.is_none());
    }

    #[test]
    fn parses_rfc3339_and_epoch_ms_reminder_timestamps() {
        assert_eq!(
            parse_due_ms(&json!(1_796_280_000_000i64)).unwrap(),
            1_796_280_000_000
        );
        let parsed = parse_due_ms(&json!("2026-12-03T15:30:00+08:00")).unwrap();
        assert!(parsed > 1_700_000_000_000);
        assert!(parse_due_ms(&json!("not-a-date")).is_err());
    }
}
