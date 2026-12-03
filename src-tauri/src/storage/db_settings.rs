// Commit settings with revision checks and coordinate persisted values with file-backed configuration.
use super::*;

pub(super) fn revision(conn: &Connection) -> Result<u64, String> {
    let value: Option<String> = conn
        .query_row(
            "SELECT value FROM meta WHERE key='settings_revision'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(error)?;
    value
        .map(|value| {
            value
                .parse()
                .map_err(|_| "Invalid settings revision".into())
        })
        .unwrap_or(Ok(0))
}

pub(super) fn fingerprint(
    settings: &Settings,
    resolve: &impl Fn(&str) -> Option<String>,
) -> Result<String, String> {
    let mut effective = settings.clone();
    crate::storage::config::apply_environment_from(&mut effective, resolve);
    let bindings = crate::storage::config::ENV_FIELDS
        .iter()
        .map(|(key, _)| (*key, resolve(key)))
        .collect::<Vec<_>>();
    Ok(crate::domain::operation::fingerprint(
        "settings.effective",
        &serde_json::json!([settings.api_value(), effective.api_value(), bindings]),
    ))
}
pub(super) fn store_fingerprint(conn: &Connection, value: &str) -> Result<(), String> {
    conn.execute("INSERT INTO meta VALUES('settings_fingerprint',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[value]).map_err(error)?;
    Ok(())
}

impl Database {
    pub async fn reconcile_settings_revision(&self) -> Result<u64, String> {
        let settings = self.settings().await?;
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let files = self.files.clone();
        self.call(move|conn|{
            #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
            let resolve=|key:&str|files.as_ref().and_then(|files|files.env.get(key));
            #[cfg(not(all(any(target_os="macos",target_os="windows"),feature="isolated-release")))]
            let resolve=crate::storage::config::environment_value;
            let signature=fingerprint(&settings,&resolve)?;let tx=conn.transaction().map_err(error)?;
            let old:Option<String>=tx.query_row("SELECT value FROM meta WHERE key='settings_fingerprint'",[],|row|row.get(0)).optional().map_err(error)?;
            let mut current=revision(&tx)?;
            if old.as_deref()!=Some(&signature){current=current.checked_add(1).ok_or("Settings revision exhausted")?;tx.execute("INSERT INTO meta VALUES('settings_revision',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[current.to_string()]).map_err(error)?;store_fingerprint(&tx,&signature)?;}
            tx.commit().map_err(error)?;Ok(current)
        }).await
    }
    pub async fn settings_revision(&self) -> Result<u64, String> {
        self.call(|conn| revision(conn)).await
    }
    #[cfg(test)]
    pub async fn save_settings_checked(
        &self,
        settings: &Settings,
        expected: Option<u64>,
    ) -> Result<u64, String> {
        self.save_settings_intent(settings, expected, false, false)
            .await
    }
    pub async fn save_settings_intent(
        &self,
        settings: &Settings,
        expected: Option<u64>,
        finish_legacy_theme: bool,
        start_notifications: bool,
    ) -> Result<u64, String> {
        let settings = settings.clone();
        let operation = crate::app::context::operation_id();
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let files = self.files.clone();
        self.call(move|conn| {
            let tx=conn.transaction().map_err(error)?;
            let current=revision(&tx)?;
            if expected.is_some_and(|expected|expected!=current){return Err("CONFIGURATION_CONFLICT: Settings changed; reload before saving".into());}
            let next=current.checked_add(1).ok_or("Settings revision exhausted")?;
            tx.execute("INSERT INTO meta VALUES('settings_revision',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[next.to_string()]).map_err(error)?;
            #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
            let signature=fingerprint(&settings,&|key|files.as_ref().and_then(|files|files.env.get(key)))?;
            #[cfg(not(all(any(target_os="macos",target_os="windows"),feature="isolated-release")))]
            let signature=fingerprint(&settings,&crate::storage::config::environment_value)?;
            store_fingerprint(&tx,&signature)?;
            operations::link(&tx,operation.as_deref(),"settings","singleton","result")?;
            #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
            let checkpoint=files.as_ref().map(|files|files.checkpoint()).transpose()?;
            #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
            if let Some(files)=&files{files.save_settings_intent(&settings,finish_legacy_theme)?;}else{
                tx.execute("INSERT INTO meta VALUES('settings',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[encode(&settings.persisted_value())?]).map_err(error)?;
            }
            #[cfg(not(all(any(target_os="macos",target_os="windows"),feature="isolated-release")))]
            tx.execute("INSERT INTO meta VALUES('settings',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[encode(&settings.persisted_value())?]).map_err(error)?;
            if start_notifications {
                let started=now_ms().to_string();
                for key in ["notification_enabled_at", "notification_cursor"] {
                    tx.execute("INSERT INTO meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![key,started]).map_err(error)?;
                }
            }
            if let Err(error)=tx.commit().map_err(error) {
                #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
                if let (Some(files),Some(checkpoint))=(files,checkpoint){if files.restore(checkpoint).is_err(){files.block();}}
                return Err(error);
            }
            Ok(next)
        }).await
    }
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    pub async fn adopt_theme_checked(
        &self,
        theme: String,
        expected: u64,
    ) -> Result<Option<Settings>, String> {
        if !matches!(theme.as_str(), "light" | "dark" | "system") {
            return Err("外观设置无效".into());
        }
        let Some(files) = self.files.clone() else {
            return Ok(None);
        };
        let operation = crate::app::context::operation_id();
        self.call(move|conn|{
            let tx=conn.transaction().map_err(error)?;
            if revision(&tx)?!=expected{return Err("CONFIGURATION_CONFLICT: Settings changed; reload before adopting a legacy theme".into());}
            if !files.theme_pending(){return Ok(None);}
            let mut settings=files.settings()?;settings.theme=theme;crate::storage::config::validate(&settings)?;
            let next=expected.checked_add(1).ok_or("Settings revision exhausted")?;
            tx.execute("INSERT INTO meta VALUES('settings_revision',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[next.to_string()]).map_err(error)?;
            store_fingerprint(&tx,&fingerprint(&settings,&|key|files.env.get(key))?)?;
            operations::link(&tx,operation.as_deref(),"settings","singleton","result")?;
            let checkpoint=files.checkpoint()?;files.save_settings_intent(&settings,true)?;
            if let Err(error)=tx.commit().map_err(error){if files.restore(checkpoint).is_err(){files.block();}return Err(error);}
            Ok(Some(settings))
        }).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    async fn theme_fixture() -> (tempfile::TempDir, Database) {
        let root = tempfile::tempdir().unwrap();
        let env =
            crate::storage::env_file::EnvStore::open(root.path(), Default::default()).unwrap();
        let db = Database::open(&root.path().join("fixture.sqlite"))
            .unwrap()
            .with_files(root.path(), env)
            .await
            .unwrap();
        db.reconcile_settings_revision().await.unwrap();
        (root, db)
    }
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    #[tokio::test]
    async fn legacy_theme_is_one_revisioned_commit_and_does_not_advance_on_restart() {
        let (root, db) = theme_fixture().await;
        let first = db.settings_revision().await.unwrap();
        assert!(db.files.as_ref().unwrap().theme_pending());
        let saved = db
            .adopt_theme_checked("dark".into(), first)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(saved.theme, "dark");
        assert!(!db.files.as_ref().unwrap().theme_pending());
        assert_eq!(db.settings_revision().await.unwrap(), first + 1);
        assert!(db
            .adopt_theme_checked("light".into(), first + 1)
            .await
            .unwrap()
            .is_none());
        assert_eq!(db.settings_revision().await.unwrap(), first + 1);
        db.close().await.unwrap();
        let db = Database::open(&root.path().join("fixture.sqlite"))
            .unwrap()
            .with_files(
                root.path(),
                crate::storage::env_file::EnvStore::open(root.path(), Default::default()).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(db.reconcile_settings_revision().await.unwrap(), first + 1);
        assert_eq!(db.settings().await.unwrap().theme, "dark");
    }
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    #[tokio::test]
    async fn stale_theme_and_explicit_same_value_choice_cannot_be_replaced_by_a_client_import() {
        let (root, db) = theme_fixture().await;
        let first = db.settings_revision().await.unwrap();
        let mut settings = db.settings().await.unwrap();
        settings.salutation = "Current writer".into();
        db.save_settings_checked(&settings, Some(first))
            .await
            .unwrap();
        let before = std::fs::read(root.path().join("config.toml")).unwrap();
        assert!(db
            .adopt_theme_checked("dark".into(), first)
            .await
            .unwrap_err()
            .starts_with("CONFIGURATION_CONFLICT"));
        assert_eq!(
            std::fs::read(root.path().join("config.toml")).unwrap(),
            before
        );
        assert!(db.files.as_ref().unwrap().theme_pending());
        db.save_settings_intent(&settings, Some(first + 1), true, false)
            .await
            .unwrap();
        assert!(!db.files.as_ref().unwrap().theme_pending());
        assert!(db
            .adopt_theme_checked("dark".into(), first + 2)
            .await
            .unwrap()
            .is_none());
        assert_eq!(db.settings().await.unwrap().theme, settings.theme);
        assert_eq!(db.settings().await.unwrap().salutation, "Current writer");
    }
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    #[tokio::test]
    async fn failed_theme_commit_restores_pending_file_and_durable_revision() {
        let (root, db) = theme_fixture().await;
        let first = db.settings_revision().await.unwrap();
        let before = std::fs::read(root.path().join("config.toml")).unwrap();
        db.call(|c|c.execute_batch("CREATE TABLE theme_parent(id INTEGER PRIMARY KEY);CREATE TABLE theme_child(parent INTEGER REFERENCES theme_parent(id) DEFERRABLE INITIALLY DEFERRED);CREATE TRIGGER reject_theme AFTER UPDATE ON meta WHEN NEW.key='settings_revision' BEGIN INSERT INTO theme_child VALUES(1); END;").map_err(error)).await.unwrap();
        assert!(db.adopt_theme_checked("dark".into(), first).await.is_err());
        assert_eq!(
            std::fs::read(root.path().join("config.toml")).unwrap(),
            before
        );
        assert_eq!(db.settings_revision().await.unwrap(), first);
        assert!(db.files.as_ref().unwrap().theme_pending());
        assert!(db.files.as_ref().unwrap().healthy());
    }
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    #[tokio::test]
    async fn boot_changes_advance_the_draft_revision_but_ordinary_restart_does_not() {
        use crate::storage::env_file::EnvStore;
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("fixture.sqlite");
        let env = EnvStore::open(root.path(), Default::default()).unwrap();
        let db = Database::open(&path)
            .unwrap()
            .with_files(root.path(), env.clone())
            .await
            .unwrap();
        let first = db.reconcile_settings_revision().await.unwrap();
        assert_eq!(first, 1);
        assert_eq!(db.reconcile_settings_revision().await.unwrap(), first);
        let configuration = root.path().join("config.toml");
        let text = std::fs::read_to_string(&configuration)
            .unwrap()
            .replace("salutation = \"先生\"", "salutation = \"External\"");
        std::fs::write(configuration, text).unwrap();
        let reopened = Database::open(&path)
            .unwrap()
            .with_files(
                root.path(),
                EnvStore::open(root.path(), Default::default()).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            reopened.reconcile_settings_revision().await.unwrap(),
            first + 1
        );
        assert!(reopened
            .save_settings_checked(&Settings::default(), Some(first))
            .await
            .unwrap_err()
            .starts_with("CONFIGURATION_CONFLICT"));
        crate::storage::env_file::EnvStore::fixture_write(
            root.path(),
            "ORIS_SUMMARY_MODEL=external-model\n",
        );
        let after = Database::open(&path)
            .unwrap()
            .with_files(
                root.path(),
                EnvStore::open(root.path(), Default::default()).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            after.reconcile_settings_revision().await.unwrap(),
            first + 2
        );
        assert_eq!(
            after.reconcile_settings_revision().await.unwrap(),
            first + 2
        );
    }
    #[tokio::test]
    async fn stale_writes_fail_and_revision_survives_reopen() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("fixture.sqlite");
        let db = Database::open(&path).unwrap();
        let first = Settings {
            salutation: "First writer".into(),
            ..Settings::default()
        };
        assert_eq!(db.save_settings_checked(&first, Some(0)).await.unwrap(), 1);
        let mut stale = first.clone();
        stale.salutation = "Stale writer".into();
        assert!(db
            .save_settings_checked(&stale, Some(0))
            .await
            .unwrap_err()
            .starts_with("CONFIGURATION_CONFLICT"));
        let reopened = Database::open(&path).unwrap();
        assert_eq!(reopened.settings_revision().await.unwrap(), 1);
        assert_eq!(
            reopened.settings().await.unwrap().salutation,
            "First writer"
        );
    }
    #[cfg(all(
        any(target_os = "macos", target_os = "windows"),
        feature = "isolated-release"
    ))]
    #[tokio::test]
    async fn stale_file_write_changes_neither_config_nor_revision() {
        let root = tempfile::tempdir().unwrap();
        let env =
            crate::storage::env_file::EnvStore::open(root.path(), Default::default()).unwrap();
        let db = Database::open(&root.path().join("fixture.sqlite"))
            .unwrap()
            .with_files(root.path(), env)
            .await
            .unwrap();
        let settings = Settings::default();
        db.save_settings_checked(&settings, Some(0)).await.unwrap();
        let before = std::fs::read(root.path().join("config.toml")).unwrap();
        let mut changed = settings;
        changed.salutation = "Stale".into();
        assert!(db.save_settings_checked(&changed, Some(0)).await.is_err());
        assert_eq!(
            std::fs::read(root.path().join("config.toml")).unwrap(),
            before
        );
        assert_eq!(db.settings_revision().await.unwrap(), 1);
    }
}
