//! Read models for clients; business state remains owned by Core.
use super::*;

impl Core {
    pub async fn snapshot(&self) -> Result<Value, String> {
        self.snapshot_state(true).await
    }
    pub async fn workspace_state(&self) -> Result<Value, String> {
        self.snapshot_state(false).await
    }
    async fn snapshot_state(&self, include_content: bool) -> Result<Value, String> {
        let (settings, settings_revision) = {
            let _control = self.settings_control.lock().await;
            (
                self.settings.read().await.clone(),
                self.db.settings_revision().await?,
            )
        };
        let rt = self.runtime.lock().await;
        let presence = rt.presence.clone();
        let playback = rt.playback.clone();
        let diagnostics = json!({"host":self.host.status(),"host_errors":rt.host_errors,"stopping":rt.stopping,"api_bound":rt.api_bound,"api_addresses":rt.api_bound.as_ref().filter(|s|s.host=="0.0.0.0").map(|s|crate::platform::network::addresses(s.port)).unwrap_or_default(),"api_running":rt.api_running,"api_error":rt.api_error,"sms":rt.sms_access,"notification_access":rt.notification_access,"mail":rt.mail,"env_loaded":self.env_path.as_ref().is_some_and(|p|p.is_file()),"env_path":self.env_path.as_ref().map(|p|p.display().to_string())});
        drop(rt);
        let credential_status = self.provider_status_for(&settings.speech).await?;
        let mut sources = self.db.sources().await?;
        for s in &mut sources {
            if s.kind == "webhook" {
                s.config["last_received_at"] = json!(self
                    .db
                    .meta(&format!("source_last_received:{}", s.id))
                    .await?
                    .and_then(|v| v.parse::<i64>().ok()));
            }
            if s.kind == "mail" {
                let conf: MailConfig = serde_json::from_value(s.config.clone()).unwrap_or_default();
                let credential = mail::password(&conf);
                s.config["password_configured"] = json!(credential.is_ok());
                let origin = secrets::get_secret_origin(&format!(
                    "mail:{}",
                    if conf.credential_id.is_empty() {
                        &s.id
                    } else {
                        &conf.credential_id
                    }
                ));
                s.config["credential_unavailable"] = json!(
                    credential.is_err()
                        && matches!(origin.as_str(), "unavailable" | "legacy_pending")
                );
                s.config["credential_origin"] = json!(origin);
            }
        }
        let voice_tested = self.site_verified(&settings).await?;
        let mut mail_tested = serde_json::Map::new();
        for source in sources.iter().filter(|s| s.kind == "mail") {
            let saved = self.db.meta(&format!("mail_test:{}", source.id)).await?;
            mail_tested.insert(
                source.id.clone(),
                json!(saved.is_some_and(|v| !v.is_empty() && v == mail_test_signature(source))),
            );
        }
        let onboarding = json!({"voice_tested": voice_tested, "mail_tested": mail_tested,
            "sample_job_id": self.db.meta("sample_job_id").await?,
            "sample_completed": self.db.meta("sample_completed").await?.as_deref() == Some("true")});
        let active_voice = settings.speech.credential();
        let minimax = credential_status[active_voice]["configured"] == true;
        let tts_openai = credential_status["tts_openai"]["configured"] == true;
        let summary = credential_status["summary"]["configured"] == true;
        let summary_fallback = credential_status["summary_fallback"]["configured"] == true;
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let (ics_secret, ics_deleted_tombstone) = match self.db.files.as_ref() {
            Some(files) => {
                let env_val = files.env.get("ORIS_CALENDAR_ICS_URL");
                let file_val = files.env.file_value("ORIS_CALENDAR_ICS_URL");
                let deleted = env_val.as_deref().is_none_or(|v| v.trim().is_empty())
                    && file_val.as_deref().is_some_and(|v| v.trim().is_empty());
                (env_val, deleted)
            }
            None => (
                crate::storage::secrets::get_secret("calendar_ics")
                    .ok()
                    .flatten(),
                false,
            ),
        };
        #[cfg(not(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        )))]
        let (ics_secret, ics_deleted_tombstone) = (
            crate::storage::secrets::get_secret("calendar_ics")
                .ok()
                .flatten(),
            false,
        );
        let calendar_ics = credential_status["calendar_ics"]["configured"] == true
            || (!ics_deleted_tombstone && !settings.calendar_ics_url.trim().is_empty());
        let calendar_ics_host = ics_secret
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                (!ics_deleted_tombstone && !settings.calendar_ics_url.trim().is_empty())
                    .then(|| settings.calendar_ics_url.clone())
            })
            .and_then(|url| crate::integrations::calendar_ics::ics_host_label(&url));
        let missing = services::review_missing(&settings.summary, summary);
        let (jobs, events) = if include_content {
            (
                serde_json::to_value(self.db.jobs().await?).map_err(|_| "Cannot encode jobs")?,
                serde_json::to_value(self.db.events().await?)
                    .map_err(|_| "Cannot encode events")?,
            )
        } else {
            let sample = onboarding["sample_job_id"].as_str().map(str::to_owned);
            let active = if let Some(id) = playback.job_id.as_ref() {
                self.db
                    .replay_owner(id)
                    .await
                    .ok()
                    .flatten()
                    .or_else(|| Some(id.clone()))
            } else {
                None
            };
            let ids = std::collections::BTreeSet::from_iter(sample.into_iter().chain(active))
                .into_iter()
                .collect();
            (
                serde_json::to_value(self.db.message_rows(ids).await?)
                    .map_err(|_| "Cannot encode state rows")?,
                json!([]),
            )
        };
        let runs = if include_content {
            self.db.runs().await?
        } else {
            self.db.run_rows().await?
        };
        let mut value = json!({"summary_readiness":{"ready":missing.is_empty(),"missing":missing},"onboarding":onboarding,"settings":settings.api_value(),"secret_status":{"minimax":minimax,"tts_openai":tts_openai,"summary":summary,"summary_fallback":summary_fallback,"calendar_ics":calendar_ics},"secret_origins":{"minimax":credential_status[active_voice]["origin"],"tts_openai":credential_status["tts_openai"]["origin"],"summary":credential_status["summary"]["origin"],"summary_fallback":credential_status["summary_fallback"]["origin"],"calendar_ics":credential_status["calendar_ics"]["origin"]},"secret_revisions":{"minimax":credential_status[active_voice]["revision"],"tts_openai":credential_status["tts_openai"]["revision"],"summary":credential_status["summary"]["revision"],"summary_fallback":credential_status["summary_fallback"]["revision"],"calendar_ics":credential_status["calendar_ics"]["revision"]},"calendar_ics_host":calendar_ics_host,"presence":presence,"playback":playback,"diagnostics":diagnostics,"sources":sources,"jobs":jobs,"events":events,"automations":self.db.automations().await?,"automation_runs":runs});
        value["usage_7d"] = serde_json::to_value(self.db.usage_7d().await?)
            .map_err(|_| "Cannot encode usage stats")?;
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        {
            let root = crate::storage::paths::mac_data_dir()?;
            value["configuration"] = json!({"store":"files","config_path":root.join("config.toml"),"env_path":root.join(".env"),"log_path":root.join("logs"),"overrides":config::environment_overrides(),"legacy_migration":crate::storage::legacy_credentials::status(&sources),"client_theme_pending":self.db.files.as_ref().is_some_and(|f| f.theme_pending())});
        }
        #[cfg(all(windows, feature = "isolated-release"))]
        {
            let files = self
                .db
                .files
                .as_ref()
                .ok_or("Managed configuration is unavailable")?;
            value["configuration"] = json!({"store":"files","config_path":self.data_dir.join("config.toml"),"env_path":files.env.data_path(),"env_storage":"windows_dpapi","log_path":self.log_dir,"overrides":config::environment_overrides(),"legacy_migration":{"attempted":false,"pending":0,"available":false,"error":"Windows migration adapter is not verified"},"client_theme_pending":files.theme_pending()});
        }
        if !include_content {
            value["query_contract"] = json!("paged-v1");
            value["counts"] = serde_json::to_value(self.db.message_counts().await?)
                .map_err(|_| "Cannot encode counts")?;
        }
        // Check after all database reads: a lock during a read must redact that response.
        let rt = self.runtime.lock().await;
        value["history_lock"] = rt.history.status();
        if !rt.history.is_locked() {
            value["caption_time_picker"] = json!(rt.caption_time_picker);
        }
        value["settings_revision"] = json!(settings_revision);
        value["presence"]["basis"] = json!(rt.presence_basis);
        value["settings"]["muted"] = json!(rt.muted);
        if let Some(active) = value["playback"]["job_id"].as_str().map(str::to_owned) {
            if let Some(origin) = self.db.replay_owner(&active).await.ok().flatten() {
                value["playback"]["job_id"] = json!(origin);
            }
        }
        value["refresh"] = json!({"id":rt.refresh.id,"completed_at":rt.refresh.completed_at,"errors":rt.refresh.errors,"running":rt.refresh.running,"results":rt.refresh.results});
        value["shortcut_error"] = json!(rt.shortcut_error);
        value["tts_billing_blocked"] = json!(rt
            .tts_billing_blocked
            .as_ref()
            .map(|(_, reason)| reason.clone()));
        value["minimax_credentials"] = json!({"minimax":credential_status["minimax"], "minimax_cn":credential_status["minimax_cn"], "minimax_global":credential_status["minimax_global"],"minimax_custom":credential_status["minimax_custom"]});
        for site in ["cn", "global", "original"] {
            let mut candidate = settings.clone();
            candidate.speech = settings.speech.for_site(site)?;
            candidate.speech.provider = "minimax".into();
            let slot = candidate.speech.credential();
            if credential_status[slot]["configured"] == true {
                value["minimax_credentials"][slot]["verified"] =
                    json!(self.site_verified(&candidate).await?);
            }
        }
        value["capabilities"] = native::capabilities();
        if rt.history.is_locked() {
            let mut public_settings = Settings::default().api_value();
            public_settings["muted"] = json!(rt.muted);
            public_settings["theme"] = json!(settings.theme);
            public_settings["show_in_dock"] = json!(settings.show_in_dock);
            public_settings["presence_enabled"] = json!(settings.presence_enabled);
            public_settings["camera_assist_enabled"] = json!(settings.camera_assist_enabled);
            public_settings["speech"]["volume"] = json!(settings.speech.volume);
            value["settings"] = public_settings;
            for key in [
                "jobs",
                "events",
                "sources",
                "automations",
                "automation_runs",
            ] {
                value[key] = json!([]);
            }
            value["refresh"] = json!({"running":rt.refresh.running,"results":{}});
            value["diagnostics"] = json!({"api_running":rt.api_running});
            value["onboarding"] = json!({});
            value["counts"] = json!({"unspoken":0,"queued":0,"total":0});
            value["calendar_ics_host"] = json!(null);
            value["minimax_credentials"] = json!({});
            if let Some(presence) = value["presence"].as_object_mut() {
                presence.insert("next_meeting_title".into(), json!(null));
                presence.insert("next_meeting_start_ms".into(), json!(null));
            }
            if let Some(playback) = value["playback"].as_object_mut() {
                playback.insert("job_id".into(), json!(null));
            }
        }
        Ok(value)
    }
}
