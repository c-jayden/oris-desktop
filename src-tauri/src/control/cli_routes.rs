//! CLI vocabulary is a protocol adapter; application behavior stays in Service.
use serde_json::Value;
pub const ROUTES: &[(&str, &str, &str, &str)] = &[
    ("mail", "drafts", "mail.drafts.list", "{}"),
    ("mail", "discard-draft", "mail.drafts.discard", "{}"),
    ("service", "status", "service.status", "{}"),
    ("service", "stop", "service.stop", "{}"),
    ("service", "open", "service.open_gui", "{}"),
    ("messages", "list", "messages.list", "{}"),
    ("messages", "get", "messages.detail", "{}"),
    ("messages", "events", "messages.events", "{}"),
    ("messages", "text", "messages.text", "{}"),
    ("messages", "action", "job_action", "{}"),
    (
        "messages",
        "handled",
        "job_action",
        r#"{"action":"handled"}"#,
    ),
    (
        "messages",
        "unhandled",
        "job_action",
        r#"{"action":"unhandled"}"#,
    ),
    (
        "messages",
        "archive",
        "job_action",
        r#"{"action":"archive"}"#,
    ),
    (
        "messages",
        "restore",
        "job_action",
        r#"{"action":"restore"}"#,
    ),
    ("messages", "delete", "job_action", r#"{"action":"delete"}"#),
    ("messages", "retry", "job_action", r#"{"action":"retry"}"#),
    ("playback", "speak", "submit_speech", "{}"),
    ("playback", "sample", "submit_sample", "{}"),
    ("playback", "check", "check_and_speak", "{}"),
    ("playback", "replay", "job_action", r#"{"action":"replay"}"#),
    (
        "playback",
        "pause",
        "player_action",
        r#"{"action":"pause"}"#,
    ),
    (
        "playback",
        "resume",
        "player_action",
        r#"{"action":"resume"}"#,
    ),
    ("playback", "stop", "player_action", r#"{"action":"stop"}"#),
    ("playback", "skip", "player_action", r#"{"action":"skip"}"#),
    ("playback", "mute", "set_muted", r#"{"muted":true}"#),
    ("playback", "unmute", "set_muted", r#"{"muted":false}"#),
    ("reminders", "draft", "preview_reminders_from_text", "{}"),
    ("reminders", "edit", "update_reminder_plan", "{}"),
    ("reminders", "plans", "get_reminder_plans", "{}"),
    ("reminders", "preview-batch", "preview_reminder_batch", "{}"),
    ("reminders", "create-batch", "create_reminder_batch", "{}"),
    ("reminders", "plan-action", "reminder_plan_action", "{}"),
    ("reminders", "list", "get_reminders", "{}"),
    ("reminders", "create", "create_reminder", "{}"),
    (
        "reminders",
        "snooze",
        "job_action",
        r#"{"action":"snooze"}"#,
    ),
    ("sources", "token", "get_source_token", "{}"),
    ("sources", "list", "sources.list", "{}"),
    ("sources", "create", "create_source", "{}"),
    ("sources", "save", "save_source", "{}"),
    ("sources", "delete", "delete_source", "{}"),
    ("sources", "rotate-token", "rotate_source_token", "{}"),
    (
        "sources",
        "notification-apps",
        "get_notification_apps",
        "{}",
    ),
    (
        "sources",
        "save-notification-apps",
        "save_notification_apps",
        "{}",
    ),
    (
        "sources",
        "recheck-notifications",
        "recheck_notifications",
        "{}",
    ),
    ("sources", "recheck-sms", "recheck_sms", "{}"),
    ("sources", "sms-topics", "save_sms_topics", "{}"),
    ("mail", "setup", "mail_setup", "{}"),
    ("mail", "plan", "plan_mail_review", "{}"),
    ("mail", "start", "start_mail_review", "{}"),
    ("mail", "reviews", "get_mail_reviews", "{}"),
    ("mail", "items", "get_mail_review_items", "{}"),
    ("mail", "body", "get_mail_review_body", "{}"),
    ("mail", "cancel", "cancel_mail_review", "{}"),
    ("mail", "summarize", "enqueue_mail_review_summary", "{}"),
    ("mail", "replay", "replay_mail_review_summary", "{}"),
    ("mail", "reuse", "reuse_mail_review_results", "{}"),
    ("mail", "original", "get_mail_original", "{}"),
    ("mail", "recover-summary", "recover_mail_summary", "{}"),
    ("content", "translate", "retry_full_translation", "{}"),
    ("content", "evidence", "get_summary_evidence", "{}"),
    ("content", "reading", "prepare_reading_points", "{}"),
    ("settings", "get", "settings.get", "{}"),
    ("settings", "update", "update_settings", "{}"),
    (
        "settings",
        "clear-override",
        "clear_environment_override",
        "{}",
    ),
    ("secrets", "status", "secrets.status", "{}"),
    ("secrets", "set", "secrets.set", "{}"),
    ("secrets", "remove", "secrets.remove", "{}"),
    ("secrets", "authorize", "authorize_secret", "{}"),
    ("secrets", "migrate", "migrate_legacy_credentials", "{}"),
    ("history", "status", "history.status", "{}"),
    ("history", "password", "configure_history_password", "{}"),
    ("history", "lock", "lock_history", "{}"),
    ("history", "clear", "clear_history", "{}"),
    ("presence", "action", "presence_action", "{}"),
    ("devices", "permissions", "get_permissions", "{}"),
    ("devices", "cameras", "get_camera_devices", "{}"),
    ("devices", "outputs", "get_output_devices", "{}"),
    ("devices", "preview", "preview.watch", "{}"),
    ("devices", "preview-start", "start_camera_preview", "{}"),
    ("devices", "preview-frame", "get_camera_frame", "{}"),
    ("devices", "preview-stop", "stop_camera_preview", "{}"),
    ("voices", "list", "get_available_voices", "{}"),
    (
        "voices",
        "refresh",
        "get_available_voices",
        r#"{"refresh":true}"#,
    ),
    ("voices", "audition", "submit_sample", "{}"),
    ("voices", "test", "test_connection", r#"{"kind":"minimax"}"#),
    ("automations", "list", "automations.list", "{}"),
    ("automations", "save", "save_automation", "{}"),
    ("automations", "delete", "delete_automation", "{}"),
    ("automations", "runs", "get_automation_runs", "{}"),
    ("operations", "get", "operations.get", "{}"),
    ("operations", "list", "operations.list", "{}"),
    ("operations", "cancel", "operations.cancel", "{}"),
    ("operations", "follow", "operations.follow", "{}"),
    ("events", "watch", "events.watch", "{}"),
    ("diagnostics", "get", "diagnostics.get", "{}"),
];

pub fn resolve(words: &[String], mut params: Value) -> Result<(String, Value), String> {
    match words {
        [one] if one == "actions" => Ok(("actions.list".into(), params)),
        [one, two] if one == "call" => Ok((two.clone(), params)),
        [family, action] => {
            let (_, _, method, preset) = ROUTES
                .iter()
                .find(|(group, name, _, _)| family == group && action == name)
                .ok_or("Unknown command; use --help")?;
            let preset: Value =
                serde_json::from_str(preset).expect("Static route presets are valid JSON");
            let object = params
                .as_object_mut()
                .ok_or("Command parameters must be an object")?;
            for (key, value) in preset.as_object().expect("Static presets are objects") {
                if object.get(key).is_some_and(|existing| existing != value) {
                    return Err("Input parameters conflict with the selected command".into());
                }
                object.insert(key.clone(), value.clone());
            }
            Ok(((*method).into(), params))
        }
        _ => Err("Unknown command; use --help".into()),
    }
}
pub fn help() -> String {
    let mut text="ORIS CLI\n\noris --data-dir ABSOLUTE FAMILY ACTION [--params-stdin|--unlock-stdin] [--request-key KEY] [--expected-revision N]\noris --data-dir ABSOLUTE call METHOD [options]\noris --data-dir ABSOLUTE actions\n\n".to_string();
    let mut family = "";
    for (group, action, _, _) in ROUTES {
        if *group != family {
            if !family.is_empty() {
                text.push('\n');
            }
            text.push_str(group);
            text.push(':');
            family = group;
        }
        text.push(' ');
        text.push_str(action);
    }
    text.push_str("\n\nOn macOS, installed packages resolve their bound ~/.oris by default; development binaries require --data-dir. Windows installed executables resolve the protected user default; development/setup requires explicit --data-dir. service install/rollback require --package and explicit --target-app. --no-start publishes without starting; --no-workers/--no-supervisor are macOS development installation policies and require --allow-development-package with private fixture data/HOME. Windows development install requires --allow-development-package --no-workers and its UUID supervisor; production publication is unavailable. service installation-status reads the private binding. On macOS, service archive-previous moves only matching signed ORIS.previous-UUID.app bundles into .oris-archives.noindex beside the installed app, without stopping the Service or modifying business data. Successful installs/reconciliation archive their predecessor automatically; previous_app returns its archived path. service reconcile-install finishes a stopped interrupted installation forward, preserving current DB/credentials; --no-start keeps it stopped. Windows identity deployment with an unknown outcome is observed before any retry; --retry-identity-registration explicitly permits another exact request only after native completion has been checked. Windows service uninstall/reconcile-uninstall retain data and a current backup; --retry-identity-removal permits an exact removal retry only after native completion is checked. service cleanup-package requires explicit --package, a stopped owner and a separate CLI outside that code directory; it removes only captured code, refuses live images/unknown files, and is resumable. Reinstall preserved data with explicit service install; ordinary startup refuses an uninstalled tombstone. service package-check --package ABSOLUTE validates the signed Service bundle without opening business storage or installing it. --allow-development-package permits explicit development fixture inspection/installation only. Secrets and parameters are JSON on stdin. --unlock-stdin accepts {\"password\":\"...\",\"params\":{...}} and unlocks only this command's connection. Settings writes require a revision from settings get. Reuse write request keys after a lost response. Operation follow prints JSON lines and stops at a terminal state. Cancellation requests do not undo effects; a started operation can finish with outcome_unknown. Queries never start the service. Offline service backup/prepare/reconcile/recovery-status use canonical data paths, require the executor stopped and never start workers or restore old data. On Windows, service migrate also requires explicit --legacy-executable and --legacy-credentials-dir; it fences that old image and converts only the staged copy. service migrate --legacy-data-dir ABSOLUTE copies a stopped legacy dataset only into a new --data-dir, preserves the original and retains its executor lock on later Service starts. Explicit service start/restart accepts --resources, --service-binary, --gui-app and isolated-test --no-workers/--platform-ui options. devices preview holds an explicit console preview lease, prints frame JSON lines and supports --count. Raw preview commands require a live visible owner lease. Device authorization may display native UI.\n");
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn aliases_preserve_explicit_actions_and_reject_conflicting_input() {
        let words = vec!["messages".into(), "archive".into()];
        let (method, params) = resolve(&words, json!({"id":"fixture"})).unwrap();
        assert_eq!(method, "job_action");
        assert_eq!(params["action"], "archive");
        assert!(resolve(&words, json!({"id":"fixture","action":"delete"})).is_err());
        for (_, _, _, preset) in ROUTES {
            assert!(serde_json::from_str::<Value>(preset).unwrap().is_object());
        }
    }
}
