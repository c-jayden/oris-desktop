//! Availability reports do not expose message bodies, credentials or OS error
//! strings. Optional capability failures leave storage/control usable.
use super::core::Runtime;
use crate::domain::model::Settings;
use serde_json::{json, Value};

pub fn report(
    host: Value,
    runtime: &Runtime,
    settings: &Settings,
    workers: bool,
    sms_enabled: bool,
) -> Value {
    let mut capabilities = serde_json::Map::new();
    let shell = host["native_shell_enabled"] == true;
    for (name, field) in [("tray", "tray_ready"), ("shortcuts", "shortcuts_ready")] {
        let state = if !shell {
            "disabled"
        } else if host[field] == true {
            "ready"
        } else if runtime.host_errors.contains_key(name) {
            "unavailable"
        } else {
            "starting"
        };
        capabilities.insert(name.into(), json!({"state":state}));
    }
    let http = if !workers || !settings.server.enabled {
        "disabled"
    } else if runtime.api_running {
        "ready"
    } else if runtime.api_error.is_some() {
        "unavailable"
    } else {
        "starting"
    };
    capabilities.insert("source_http".into(), json!({"state":http}));
    let camera = if !workers || !settings.camera_assist_enabled {
        "disabled"
    } else if matches!(
        runtime.presence.camera_permission.as_str(),
        "authorized" | "granted"
    ) && runtime.presence.identity_storage_error.is_none()
    {
        "ready"
    } else {
        "unavailable"
    };
    capabilities.insert("camera_assist".into(), json!({"state":camera}));
    for (name, enabled, status) in [
        (
            "notification_collection",
            settings.notifications_enabled,
            &runtime.notification_access,
        ),
        ("sms_collection", sms_enabled, &runtime.sms_access),
    ] {
        let state = if !workers || !enabled {
            "disabled"
        } else if status["available"] == true {
            "ready"
        } else if status["status"] == "unchecked" {
            "starting"
        } else {
            "unavailable"
        };
        capabilities.insert(name.into(), json!({"state":state}));
    }
    let degraded = capabilities.values().any(|capability| {
        matches!(
            capability["state"].as_str(),
            Some("unavailable" | "starting")
        )
    });
    let bound = host["installed"] == true;
    json!({"state":if runtime.stopping {"stopping"} else if degraded {"degraded"} else {"ready"},"readiness":{"control":true,"storage":true},"host":host,"capabilities":capabilities,"installation":{"bound":bound},"acceptance":"unverified","unverified":["real_user_installation","signed_host_permissions","physical_devices","session_sleep_wake"]})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn capability_failure_is_degraded_but_does_not_hide_control_readiness() {
        let mut runtime = Runtime::default();
        let mut settings = Settings {
            camera_assist_enabled: false,
            ..Settings::default()
        };
        settings.notifications_enabled = false;
        let host = json!({"native_shell_enabled":true,"tray_ready":true,"shortcuts_ready":false});
        runtime
            .host_errors
            .insert("shortcuts".into(), "PRIVATE OS ERROR".into());
        runtime.api_running = true;
        let status = report(host.clone(), &runtime, &settings, true, false);
        assert_eq!(status["state"], "degraded");
        assert_eq!(status["readiness"]["control"], true);
        assert_eq!(status["capabilities"]["shortcuts"]["state"], "unavailable");
        assert!(!status.to_string().contains("PRIVATE"));
        assert_eq!(status["acceptance"], "unverified");
        assert_eq!(status["installation"]["bound"], false);
        let mut ready_host = host.clone();
        ready_host["shortcuts_ready"] = json!(true);
        let status = report(ready_host, &runtime, &settings, true, false);
        assert_eq!(status["state"], "ready");
        runtime.stopping = true;
        assert_eq!(
            report(host, &runtime, &settings, true, false)["state"],
            "stopping"
        );
    }
}
