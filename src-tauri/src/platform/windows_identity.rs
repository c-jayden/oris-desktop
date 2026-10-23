//! Journaled per-user sparse identity transition/removal. Certificate import,
//! other users and forced application shutdown are outside this API.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PackageIdentity {
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub family: String,
    pub full_name: String,
    pub application_id: String,
    pub executable: String,
}
fn version(value: &str) -> Result<[u16; 4], String> {
    let parts = value
        .split('.')
        .map(|part| part.parse::<u16>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Invalid identity version")?;
    let parts: [u16; 4] = parts
        .try_into()
        .map_err(|_| "Identity version requires four parts")?;
    if format!("{}.{}.{}.{}", parts[0], parts[1], parts[2], parts[3]) != value {
        return Err("Identity version must use its canonical numeric spelling".into());
    }
    Ok(parts)
}
impl PackageIdentity {
    pub fn validate(&self) -> Result<(), String> {
        if self.name != "JaydenH.ORIS"
            || self.application_id != "OrisDesktop"
            || !matches!(
                self.executable.as_str(),
                "oris-service.exe" | "oris-desktop.exe"
            )
            || self.publisher.is_empty()
            || self.publisher.len() > 512
            || !self.family.starts_with("JaydenH.ORIS_")
            || self.family.len() > 255
            || self.full_name.len() > 255
            || !self.full_name.starts_with("JaydenH.ORIS_")
            || [
                self.publisher.as_str(),
                self.family.as_str(),
                self.full_name.as_str(),
            ]
            .iter()
            .any(|value| value.chars().any(char::is_control))
        {
            return Err("Sparse identity is outside the supported ORIS primary owner".into());
        }
        version(&self.version)?;
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Registration {
    pub identity: PackageIdentity,
    pub external_location: PathBuf,
}
impl Registration {
    fn validate(&self) -> Result<(), String> {
        self.identity.validate()?;
        if !self.external_location.is_absolute() {
            return Err("Identity external location must be absolute".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    pub schema: u32,
    pub user_sid: String,
    pub signer_sha256: String,
    pub rollback: bool,
    pub before: Option<Registration>,
    pub next: Registration,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Observed {
    Before,
    Ready,
}
impl Transition {
    pub fn validate(&self) -> Result<(), String> {
        self.next.validate()?;
        if self.schema != 1
            || self.next.identity.executable != "oris-service.exe"
            || !self.user_sid.starts_with("S-1-")
            || self.user_sid.len() > 184
            || !self.user_sid[2..]
                .bytes()
                .all(|v| v.is_ascii_digit() || v == b'-')
            || self.signer_sha256.len() != 64
            || !self
                .signer_sha256
                .bytes()
                .all(|v| v.is_ascii_digit() || matches!(v, b'a'..=b'f'))
        {
            return Err("Invalid installed identity transition/user/signer".into());
        }
        if let Some(before) = &self.before {
            before.validate()?;
            let old = &before.identity;
            let next = &self.next.identity;
            if old.family != next.family || old.publisher != next.publisher {
                return Err(
                    "Primary identity family/publisher transition requires separate migration"
                        .into(),
                );
            }
            if version(&next.version)? < version(&old.version)? && !self.rollback {
                return Err("Identity downgrade requires explicit compatible app rollback".into());
            }
            if old.version == next.version && before != &self.next {
                return Err("A different identity target requires a distinct signed package version; never remove/re-register the same version".into());
            }
        }
        Ok(())
    }
    pub fn observed(&self, current: Option<&Registration>) -> Result<Observed, String> {
        self.validate()?;
        if current == Some(&self.next) {
            return Ok(Observed::Ready);
        }
        if current == self.before.as_ref() {
            return Ok(Observed::Before);
        }
        Err(
            "Registered identity differs from both journaled owners; no deployment requested"
                .into(),
        )
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Removal {
    pub schema: u32,
    pub user_sid: String,
    pub signer_sha256: String,
    pub owner: Registration,
}
impl Removal {
    pub fn validate(&self) -> Result<(), String> {
        Transition {
            schema: self.schema,
            user_sid: self.user_sid.clone(),
            signer_sha256: self.signer_sha256.clone(),
            rollback: false,
            before: None,
            next: self.owner.clone(),
        }
        .validate()
    }
    pub fn present(&self, current: Option<&Registration>) -> Result<bool, String> {
        self.validate()?;
        match current {
            None => Ok(false),
            Some(value) if value == &self.owner => Ok(true),
            _ => Err("Registered owner changed; no identity removal requested".into()),
        }
    }
}

#[cfg(windows)]
mod native;
#[cfg(windows)]
pub use native::{
    apply, capture, capture_removal, package_is_registered, removal_is_absent, remove,
    require_host, validate_installed, validate_removal, validate_target, Attempt,
};

#[cfg(test)]
mod tests {
    use super::*;
    fn registration(v: &str, dir: &str) -> Registration {
        let dir = if cfg!(windows) {
            format!(r"C:\fixture\{dir}")
        } else {
            format!("/fixture/{dir}")
        };
        Registration {
            identity: PackageIdentity {
                name: "JaydenH.ORIS".into(),
                publisher: "CN=Fixture".into(),
                version: v.into(),
                family: "JaydenH.ORIS_fixture".into(),
                full_name: format!("JaydenH.ORIS_{v}_neutral__fixture"),
                application_id: "OrisDesktop".into(),
                executable: "oris-service.exe".into(),
            },
            external_location: dir.into(),
        }
    }
    fn transition() -> Transition {
        Transition {
            schema: 1,
            user_sid: "S-1-5-21-123".into(),
            signer_sha256: "a".repeat(64),
            rollback: false,
            before: Some(registration("1.0.0.0", "old")),
            next: registration("1.0.1.0", "next"),
        }
    }
    #[test]
    fn identity_recovery_accepts_only_the_recorded_old_or_exact_ready_target() {
        let plan = transition();
        assert_eq!(
            plan.observed(plan.before.as_ref()).unwrap(),
            Observed::Before
        );
        assert_eq!(plan.observed(Some(&plan.next)).unwrap(), Observed::Ready);
        assert!(plan.observed(None).is_err());
        let mut foreign = plan.next.clone();
        foreign.external_location.push("other");
        assert!(plan.observed(Some(&foreign)).is_err());
        let mut fresh = plan;
        fresh.before = None;
        assert_eq!(fresh.observed(None).unwrap(), Observed::Before);
    }
    #[test]
    fn same_version_repointing_and_family_or_publisher_changes_are_refused() {
        let mut plan = transition();
        plan.next.identity.version = "1.0.0.0".into();
        assert!(plan.validate().is_err());
        let mut plan = transition();
        plan.next.identity.publisher = "CN=Other".into();
        assert!(plan.validate().is_err());
        let mut plan = transition();
        plan.next.identity.family.push_str("other");
        assert!(plan.validate().is_err());
        let mut plan = transition();
        plan.next.identity.executable = "oris-desktop.exe".into();
        assert!(plan.validate().is_err());
    }
    #[test]
    fn downgrade_requires_explicit_rollback_and_keeps_the_current_registration_lineage() {
        let mut plan = transition();
        plan.next = registration("0.9.0.0", "rollback");
        assert!(plan.validate().is_err());
        plan.rollback = true;
        plan.validate().unwrap();
        let mut altered = plan.before.clone().unwrap();
        altered.identity.version = "2.0.0.0".into();
        assert!(plan.observed(Some(&altered)).is_err());
        assert!(version("01.0.0.0").is_err());
        assert!(version("1.2.3").is_err());
        assert!(version("1.2.3.65536").is_err());
    }
    #[test]
    fn removal_is_exact_and_an_already_absent_identity_is_forward_idempotent() {
        let transition = transition();
        let plan = Removal {
            schema: 1,
            user_sid: transition.user_sid,
            signer_sha256: transition.signer_sha256,
            owner: transition.next,
        };
        assert!(plan.present(Some(&plan.owner)).unwrap());
        assert!(!plan.present(None).unwrap());
        let mut changed = plan.owner.clone();
        changed.external_location.push("other");
        assert!(plan.present(Some(&changed)).is_err());
        changed = plan.owner.clone();
        changed.identity.version = "9.0.0.0".into();
        assert!(plan.present(Some(&changed)).is_err());
    }
}
