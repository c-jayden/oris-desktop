//! Shared application dispatch. Generated from the baseline action signatures;
//! keep ACTIONS.md and action-contract coverage in sync when changing actions.
use crate::{
    app::{actions, core::Core},
    domain::model::*,
};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

pub const METHODS: &[&str] = &[
    "set_muted",
    "check_and_speak",
    "configure_history_password",
    "unlock_history",
    "lock_history",
    "unlock_history_face",
    "get_snapshot",
    "get_permissions",
    "update_settings",
    "save_secret",
    "remove_secret",
    "secrets.set",
    "secrets.remove",
    "create_source",
    "save_source",
    "rotate_source_token",
    "get_source_token",
    "delete_source",
    "submit_speech",
    "create_reminder",
    "get_reminders",
    "get_reminder_plans",
    "preview_reminder_batch",
    "preview_reminders_from_text",
    "create_reminder_batch",
    "reminder_plan_action",
    "update_reminder_plan",
    "job_action",
    "player_action",
    "presence_action",
    "test_connection",
    "save_automation",
    "delete_automation",
    "clear_history",
    "get_output_devices",
    "get_available_voices",
    "get_camera_devices",
    "start_camera_preview",
    "get_camera_frame",
    "stop_camera_preview",
    "get_notification_apps",
    "submit_sample",
    "authorize_secret",
    "clear_environment_override",
    "adopt_legacy_theme",
    "migrate_legacy_credentials",
    "save_notification_apps",
    "recheck_notifications",
    "get_automation_runs",
    "mail_setup",
    "mail.drafts.discard",
    "plan_mail_review",
    "start_mail_review",
    "get_mail_reviews",
    "get_mail_review_items",
    "cancel_mail_review",
    "get_mail_review_body",
    "enqueue_mail_review_summary",
    "replay_mail_review_summary",
    "reuse_mail_review_results",
    "recheck_sms",
    "save_sms_topics",
    "get_mail_original",
    "recover_mail_summary",
    "retry_full_translation",
    "get_summary_evidence",
    "prepare_reading_points",
];

pub async fn invoke(core: &Arc<Core>, method: &str, params: Value) -> Result<Value, String> {
    let params = if params.is_null() {
        serde_json::json!({})
    } else {
        params
    };
    match method {
        "set_muted" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                muted: bool,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::set_muted(actions::App::new(core), p.muted).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "check_and_speak" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {}
            let _: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::check_and_speak(actions::App::new(core)).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "configure_history_password" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                password: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::configure_history_password(actions::App::new(core), p.password).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "unlock_history" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                password: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::unlock_history(actions::App::new(core), p.password).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "lock_history" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {}
            let _: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::lock_history(actions::App::new(core)).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "unlock_history_face" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {}
            let _: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::unlock_history_face(actions::App::new(core)).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "get_snapshot" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {}
            let _: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::get_snapshot(actions::App::new(core)).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "get_permissions" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {}
            let _: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::get_permissions().await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "update_settings" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                patch: Value,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::update_settings(actions::App::new(core), p.patch).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "secrets.set" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                name: String,
                value: String,
                #[serde(default)]
                expected_origin: Option<String>,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            actions::provider_write_for_origin(
                actions::App::new(core),
                p.name,
                Some(p.value),
                p.expected_origin,
            )
            .await
        }
        "secrets.remove" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                name: String,
                #[serde(default)]
                expected_origin: Option<String>,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            actions::provider_write_for_origin(
                actions::App::new(core),
                p.name,
                None,
                p.expected_origin,
            )
            .await
        }
        "save_secret" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                name: String,
                value: String,
                #[serde(default)]
                expected_origin: Option<String>,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::save_secret_for_origin(
                    actions::App::new(core),
                    p.name,
                    p.value,
                    p.expected_origin,
                )
                .await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "remove_secret" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                name: String,
                #[serde(default)]
                expected_origin: Option<String>,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            actions::provider_write_for_origin(
                actions::App::new(core),
                p.name,
                None,
                p.expected_origin,
            )
            .await?;
            Ok(Value::Null)
        }
        "create_source" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                name: String,
                kind: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::create_source(actions::App::new(core), p.name, p.kind).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "save_source" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                source: Source,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::save_source(actions::App::new(core), p.source).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "get_source_token" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::get_source_token(actions::App::new(core), p.id).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "rotate_source_token" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::rotate_source_token(actions::App::new(core), p.id).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "delete_source" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::delete_source(actions::App::new(core), p.id).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "preview_reminders_from_text" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                text: String,
                #[serde(default)]
                clarification: String,
                timezone: String,
                batch_id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid reminder description")?;
            actions::preview_reminders_from_text(
                actions::App::new(core),
                p.text,
                p.clarification,
                p.timezone,
                p.batch_id,
            )
            .await
        }
        "get_reminder_plans" => actions::get_reminder_plans(actions::App::new(core)).await,
        "preview_reminder_batch" | "create_reminder_batch" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                batch: crate::domain::reminders::Batch,
            }
            let p: Params = serde_json::from_value(params).map_err(|_| "Invalid reminder batch")?;
            if method == "preview_reminder_batch" {
                actions::preview_reminder_batch(actions::App::new(core), p.batch).await
            } else {
                actions::create_reminder_batch(actions::App::new(core), p.batch).await
            }
        }
        "update_reminder_plan" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
                plan: crate::domain::reminders::PlanInput,
                revision: u64,
            }
            let p: Params = serde_json::from_value(params).map_err(|_| "Invalid reminder edit")?;
            actions::update_reminder_plan(actions::App::new(core), p.id, p.plan, p.revision).await
        }
        "reminder_plan_action" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
                action: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid reminder action")?;
            actions::reminder_plan_action(actions::App::new(core), p.id, p.action).await
        }
        "get_reminders" => {
            serde_json::to_value(actions::get_reminders(actions::App::new(core)).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "create_reminder" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                text: String,
                at: i64,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::create_reminder(actions::App::new(core), p.text, p.at).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "submit_speech" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                text: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::submit_speech(actions::App::new(core), p.text).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "job_action" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
                action: String,
                confirm_private: Option<bool>,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::job_action(actions::App::new(core), p.id, p.action, p.confirm_private)
                    .await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "player_action" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                action: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::player_action(actions::App::new(core), p.action).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "presence_action" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                action: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::presence_action(actions::App::new(core), p.action).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "test_connection" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                kind: String,
                source_id: Option<String>,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::test_connection(actions::App::new(core), p.kind, p.source_id).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "save_automation" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                rule: AutomationRule,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::save_automation(actions::App::new(core), p.rule).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "delete_automation" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::delete_automation(actions::App::new(core), p.id).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "clear_history" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {}
            let _: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::clear_history(actions::App::new(core)).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "get_output_devices" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {}
            let _: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::get_output_devices().await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "get_available_voices" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                refresh: Option<bool>,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::get_available_voices(actions::App::new(core), p.refresh).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "get_camera_devices" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {}
            let _: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::get_camera_devices().await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "start_camera_preview" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {}
            let _: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::start_camera_preview(actions::App::new(core)).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "get_camera_frame" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                session_id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::get_camera_frame(actions::App::new(core), p.session_id).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "stop_camera_preview" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                session_id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::stop_camera_preview(p.session_id).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "get_notification_apps" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {}
            let _: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::get_notification_apps().await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "submit_sample" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                text: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::submit_sample(actions::App::new(core), p.text).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "authorize_secret" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                name: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::authorize_secret(actions::App::new(core), p.name).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "clear_environment_override" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                variable: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::clear_environment_override(actions::App::new(core), p.variable).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "adopt_legacy_theme" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                theme: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::adopt_legacy_theme(actions::App::new(core), p.theme).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "migrate_legacy_credentials" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {}
            let _: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::migrate_legacy_credentials(actions::App::new(core)).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "save_notification_apps" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                bundle_ids: Vec<String>,
                source_id: Option<String>,
                options: Option<crate::domain::notification_policy::NotificationOptions>,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::save_notification_apps(
                    actions::App::new(core),
                    p.bundle_ids,
                    p.source_id,
                    p.options,
                )
                .await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "recheck_notifications" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {}
            let _: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::recheck_notifications(actions::App::new(core)).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "get_automation_runs" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                cursor: Option<(i64, String)>,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::get_automation_runs(actions::App::new(core), p.cursor).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "mail.drafts.discard" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
            }
            let params: Params =
                serde_json::from_value(params).map_err(|_| "Invalid mail draft identity")?;
            core.db.discard_mail_draft(&params.id).await?;
            if core.db.cleanup_mail_credentials().await.is_err() {
                log::warn!("MAIL_CREDENTIAL_CLEANUP_PENDING; detail=redacted");
            }
            core.changed();
            Ok(Value::Null)
        }
        "mail_setup" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                draft: Source,
                password: String,
                save: bool,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::mail_setup(actions::App::new(core), p.draft, p.password, p.save).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "plan_mail_review" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                source_id: String,
                from: String,
                through: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::plan_mail_review(actions::App::new(core), p.source_id, p.from, p.through)
                    .await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "start_mail_review" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::start_mail_review(actions::App::new(core), p.id).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "get_mail_reviews" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {}
            let _: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::get_mail_reviews(actions::App::new(core)).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "get_mail_review_items" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
                before: Option<u32>,
                category: Option<String>,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::get_mail_review_items(actions::App::new(core), p.id, p.before, p.category)
                    .await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "cancel_mail_review" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::cancel_mail_review(actions::App::new(core), p.id).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "get_mail_review_body" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
                uid: u32,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::get_mail_review_body(actions::App::new(core), p.id, p.uid).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "enqueue_mail_review_summary" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::enqueue_mail_review_summary(actions::App::new(core), p.id).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "replay_mail_review_summary" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
                request_id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::replay_mail_review_summary(actions::App::new(core), p.id, p.request_id)
                    .await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "reuse_mail_review_results" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::reuse_mail_review_results(actions::App::new(core), p.id).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "recheck_sms" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {}
            let _: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(actions::recheck_sms(actions::App::new(core)).await?)
                .map_err(|_| "Response serialization failed".into())
        }
        "save_sms_topics" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                source_id: String,
                topics: Vec<String>,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::save_sms_topics(actions::App::new(core), p.source_id, p.topics).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "get_mail_original" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                job_id: String,
                event_id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::get_mail_original(actions::App::new(core), p.job_id, p.event_id).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "recover_mail_summary" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                job_id: String,
                event_id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::recover_mail_summary(actions::App::new(core), p.job_id, p.event_id)
                    .await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "retry_full_translation" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::retry_full_translation(actions::App::new(core), p.id).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "get_summary_evidence" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
                event_id: String,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::get_summary_evidence(actions::App::new(core), p.id, p.event_id).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        "prepare_reading_points" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Params {
                id: String,
                retry: bool,
            }
            let p: Params =
                serde_json::from_value(params).map_err(|_| "Invalid action parameters")?;
            serde_json::to_value(
                actions::prepare_reading_points(actions::App::new(core), p.id, p.retry).await?,
            )
            .map_err(|_| "Response serialization failed".into())
        }
        _ => Err("Unknown action".into()),
    }
}
