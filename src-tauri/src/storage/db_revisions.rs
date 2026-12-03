//! Per-resource clocks survive deletion. Draft metadata is never authority: the
//! transaction checks the clock before any config/credential binding is changed.
use super::*;

pub(super) fn initialize(c: &Connection) -> Result<(), String> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS configuration_revisions(kind TEXT NOT NULL,id TEXT NOT NULL,revision INTEGER NOT NULL,PRIMARY KEY(kind,id));
        CREATE TABLE IF NOT EXISTS configuration_fingerprints(kind TEXT NOT NULL,id TEXT NOT NULL,fingerprint TEXT NOT NULL,PRIMARY KEY(kind,id));
        INSERT OR IGNORE INTO configuration_revisions SELECT 'source',id,COALESCE(json_extract(data,'$.revision'),0) FROM sources;
        INSERT OR IGNORE INTO configuration_revisions SELECT 'automation_rule',id,COALESCE(json_extract(data,'$.revision'),0) FROM automations;").map_err(error)
}
pub(super) fn current(c: &Connection, kind: &str, id: &str) -> Result<u64, String> {
    c.query_row(
        "SELECT revision FROM configuration_revisions WHERE kind=?1 AND id=?2",
        params![kind, id],
        |row| row.get(0),
    )
    .optional()
    .map_err(error)
    .map(|value| value.unwrap_or(0))
}
pub(super) fn check(
    c: &Connection,
    kind: &str,
    id: &str,
    expected: Option<u64>,
) -> Result<u64, String> {
    let actual = current(c, kind, id)?;
    if expected.is_some_and(|expected| expected != actual) {
        return Err("CONFIGURATION_CONFLICT: Configuration changed; reload before saving".into());
    }
    Ok(actual)
}
pub(super) fn advance(c: &Connection, kind: &str, id: &str, previous: u64) -> Result<u64, String> {
    let next = previous
        .checked_add(1)
        .filter(|value| *value <= i64::MAX as u64)
        .ok_or("Configuration revision exhausted")?;
    c.execute("INSERT INTO configuration_revisions VALUES(?1,?2,?3) ON CONFLICT(kind,id) DO UPDATE SET revision=excluded.revision",params![kind,id,next]).map_err(error)?;
    Ok(next)
}
pub(super) fn reconcile(
    c: &Connection,
    kind: &str,
    id: &str,
    fingerprint: &str,
) -> Result<u64, String> {
    let revision = current(c, kind, id)?;
    let old: Option<String> = c
        .query_row(
            "SELECT fingerprint FROM configuration_fingerprints WHERE kind=?1 AND id=?2",
            params![kind, id],
            |row| row.get(0),
        )
        .optional()
        .map_err(error)?;
    if old.as_deref() == Some(fingerprint) {
        return Ok(revision);
    }
    let next = advance(c, kind, id, revision)?;
    c.execute("INSERT INTO configuration_fingerprints VALUES(?1,?2,?3) ON CONFLICT(kind,id) DO UPDATE SET fingerprint=excluded.fingerprint",params![kind,id,fingerprint]).map_err(error)?;
    Ok(next)
}
fn business<T: Serialize>(value: &T) -> Result<serde_json::Value, String> {
    let mut value = serde_json::to_value(value).map_err(error)?;
    value
        .as_object_mut()
        .ok_or("Invalid configuration")?
        .remove("revision");
    Ok(value)
}
pub(super) fn source(
    c: &Connection,
    source: &mut Source,
    token: Option<&str>,
    expected: Option<u64>,
) -> Result<bool, String> {
    let revision = check(c, "source", &source.id, expected)?;
    let old: Option<(String, Option<String>)> = c
        .query_row(
            "SELECT data,token_hash FROM sources WHERE id=?1",
            [&source.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(error)?;
    let changed = match old {
        Some((raw, old_token)) => {
            business(&decode::<Source>(raw)?)? != business(source)?
                || token.is_some_and(|token| {
                    if token.is_empty() {
                        old_token.is_some()
                    } else {
                        Some(token) != old_token.as_deref()
                    }
                })
        }
        None => true,
    };
    source.revision = if changed {
        advance(c, "source", &source.id, revision)?
    } else {
        revision
    };
    Ok(changed)
}
pub(super) fn rule(
    c: &Connection,
    rule: &mut AutomationRule,
    expected: Option<u64>,
) -> Result<bool, String> {
    let revision = check(c, "automation_rule", &rule.id, expected)?;
    let old: Option<String> = c
        .query_row(
            "SELECT data FROM automations WHERE id=?1",
            [&rule.id],
            |row| row.get(0),
        )
        .optional()
        .map_err(error)?;
    let changed = old
        .map(decode::<AutomationRule>)
        .transpose()?
        .map(|old| business(&old))
        .transpose()?
        .as_ref()
        != Some(&business(rule)?);
    rule.revision = if changed {
        advance(c, "automation_rule", &rule.id, revision)?
    } else {
        revision
    };
    Ok(changed)
}
pub(super) fn deleted(
    c: &Connection,
    kind: &str,
    id: &str,
    expected: Option<u64>,
) -> Result<(), String> {
    let revision = check(c, kind, id, expected)?;
    advance(c, kind, id, revision)?;
    Ok(())
}

impl Database {
    #[cfg(test)]
    pub async fn configuration_revision(&self, kind: &str, id: &str) -> Result<u64, String> {
        let (kind, id) = (kind.to_owned(), id.to_owned());
        self.call(move |c| current(c, &kind, &id)).await
    }
    pub async fn check_configuration(
        &self,
        kind: &str,
        id: &str,
        expected: Option<u64>,
    ) -> Result<(), String> {
        let (kind, id) = (kind.to_owned(), id.to_owned());
        #[cfg(all(any(target_os = "macos", windows), feature = "isolated-release"))]
        let files = self.files.clone();
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            #[cfg(all(any(target_os = "macos", windows), feature = "isolated-release"))]
            if kind == "source" {
                if let Some(files) = files {
                    mail_credentials::refresh(&tx, &files, Some(&id), None)?;
                }
            }
            let result = check(&tx, &kind, &id, expected).map(|_| ());
            tx.commit().map_err(error)?;
            result
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::context::{Call, Expectation, Session, CALL};
    use std::sync::{atomic::AtomicBool, Arc};
    fn call(kind: &str, id: &str, revision: u64) -> Call {
        Call {
            session: Session::new(uuid::Uuid::new_v4(), Arc::new(AtomicBool::new(true))),
            expected_settings_revision: None,
            operation_id: None,
            expected_configuration: Some(Expectation {
                kind: kind.into(),
                id: id.into(),
                revision,
            }),
        }
    }
    fn fixture() -> Source {
        Source {
            revision: 0,
            id: "fixture".into(),
            name: "Original".into(),
            kind: "webhook".into(),
            enabled: true,
            summary_enabled: false,
            sensitivity: "normal".into(),
            token_hint: None,
            config: serde_json::json!({}),
            created_at: 1,
        }
    }
    #[tokio::test]
    async fn stale_source_write_cannot_replace_a_token_and_delete_recreate_keeps_its_clock() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("fixture.sqlite");
        let db = Database::open(&path).unwrap();
        assert_eq!(
            db.save_source(&fixture(), Some("original-token"))
                .await
                .unwrap()
                .revision,
            1
        );
        let original = db.source("fixture").await.unwrap();
        let mut changed = original.clone();
        changed.name = "New".into();
        assert_eq!(
            CALL.scope(call("source", "fixture", 1), db.save_source(&changed, None))
                .await
                .unwrap()
                .revision,
            2
        );
        assert!(CALL
            .scope(
                call("source", "fixture", 1),
                db.save_source(&original, Some("stale-token"))
            )
            .await
            .unwrap_err()
            .starts_with("CONFIGURATION_CONFLICT"));
        assert!(db.authenticate("original-token").await.unwrap().is_some());
        assert!(db.authenticate("stale-token").await.unwrap().is_none());
        CALL.scope(call("source", "fixture", 2), db.delete_source("fixture"))
            .await
            .unwrap();
        assert_eq!(
            db.save_source(&fixture(), Some("new-token"))
                .await
                .unwrap()
                .revision,
            4
        );
        let reopened = Database::open(&path).unwrap();
        assert_eq!(reopened.source("fixture").await.unwrap().revision, 4);
        assert!(CALL
            .scope(
                call("source", "fixture", 2),
                reopened.save_source(&changed, None)
            )
            .await
            .is_err());
    }
    #[tokio::test]
    async fn concurrent_writers_have_one_winner_and_noop_does_not_invalidate_pending_rules() {
        let root = tempfile::tempdir().unwrap();
        let db = Database::open(&root.path().join("fixture.sqlite")).unwrap();
        db.save_source(&fixture(), None).await.unwrap();
        let mut first = fixture();
        first.name = "First".into();
        let mut second = fixture();
        second.name = "Second".into();
        let (a, b) = tokio::join!(
            CALL.scope(call("source", "fixture", 1), db.save_source(&first, None)),
            CALL.scope(call("source", "fixture", 1), db.save_source(&second, None))
        );
        assert_eq!(usize::from(a.is_ok()) + usize::from(b.is_ok()), 1);
        assert_eq!(db.source("fixture").await.unwrap().revision, 2);
        let rule = AutomationRule {
            revision: 0,
            id: "rule".into(),
            name: "Fixture".into(),
            trigger: "presence.returned".into(),
            source_id: None,
            enabled: true,
            executable: "/fixture/program".into(),
            args: Vec::new(),
            timeout_seconds: 1,
        };
        assert_eq!(db.save_automation(&rule).await.unwrap().revision, 1);
        db.publish_automation_event(
            "event".into(),
            "presence.returned".into(),
            None,
            serde_json::json!({}),
        )
        .await
        .unwrap();
        assert_eq!(
            CALL.scope(
                call("automation_rule", "rule", 1),
                db.save_automation(&rule)
            )
            .await
            .unwrap()
            .revision,
            1
        );
        assert_eq!(db.runs().await.unwrap()[0].state, "accepted");
        let mut changed = rule.clone();
        changed.args.push("changed".into());
        assert_eq!(
            CALL.scope(
                call("automation_rule", "rule", 1),
                db.save_automation(&changed)
            )
            .await
            .unwrap()
            .revision,
            2
        );
        assert_eq!(db.runs().await.unwrap()[0].state, "cancelled");
        assert!(CALL
            .scope(
                call("automation_rule", "rule", 1),
                db.delete_automation("rule")
            )
            .await
            .is_err());
    }
    #[cfg(all(target_os = "macos", feature = "isolated-release"))]
    #[tokio::test]
    async fn file_conflict_changes_no_credentials_and_external_edit_advances_revision() {
        use crate::storage::env_file::EnvStore;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("fixture.sqlite");
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        let db = Database::open(&path)
            .unwrap()
            .with_files(root.path(), env.clone())
            .await
            .unwrap();
        db.save_source(&fixture(), Some("original-token"))
            .await
            .unwrap();
        let source = db.source("fixture").await.unwrap();
        let configuration = root.path().join("config.toml");
        let before = std::fs::read(&configuration).unwrap();
        let secret = std::fs::read(root.path().join(".env")).unwrap();
        assert!(CALL
            .scope(
                call("source", "fixture", 0),
                db.save_source(&source, Some("stale-token"))
            )
            .await
            .is_err());
        assert_eq!(std::fs::read(&configuration).unwrap(), before);
        assert_eq!(std::fs::read(root.path().join(".env")).unwrap(), secret);
        let document: toml::Value = toml::from_str(std::str::from_utf8(&before).unwrap()).unwrap();
        assert!(document["sources"].as_array().unwrap()[0]
            .get("revision")
            .is_none());
        let edited = String::from_utf8(before)
            .unwrap()
            .replace("name = \"Original\"", "name = \"External\"");
        std::fs::write(&configuration, edited).unwrap();
        let reloaded = Database::open(&path)
            .unwrap()
            .with_files(
                root.path(),
                EnvStore::open(root.path(), Default::default()).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(reloaded.source("fixture").await.unwrap().name, "External");
        assert_eq!(
            reloaded.source("fixture").await.unwrap().revision,
            source.revision + 1
        );
        assert!(CALL
            .scope(
                call("source", "fixture", source.revision),
                reloaded.save_source(&source, None)
            )
            .await
            .is_err());
        let stable = Database::open(&path)
            .unwrap()
            .with_files(
                root.path(),
                EnvStore::open(root.path(), Default::default()).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            stable.source("fixture").await.unwrap().revision,
            source.revision + 1
        );
    }
}
