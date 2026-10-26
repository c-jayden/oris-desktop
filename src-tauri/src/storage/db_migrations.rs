// Upgrade older SQLite layouts and preserve the data needed by newer job and receipt models.
use super::*;
use serde_json::{json, Value};

const VERSION: u64 = 6;

pub(super) fn migrate(conn: &mut Connection, path: &Path, existing: bool) -> Result<(), String> {
    let version: String = conn
        .query_row(
            "SELECT value FROM meta WHERE key='schema_version'",
            [],
            |row| row.get(0),
        )
        .map_err(error)?;
    let version = version
        .parse::<u64>()
        .map_err(|_| "Invalid database schema version")?;
    if version > VERSION {
        return Err("This database was created by a newer ORIS version".into());
    }
    if version == VERSION {
        return Ok(());
    }
    // SQLite's backup API includes committed WAL pages, unlike copying the main file.
    if existing {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("oris.sqlite");
        let backup = path.with_file_name(format!(
            "{name}.before-v{VERSION}-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        conn.backup(rusqlite::DatabaseName::Main, &backup, None)
            .map_err(error)?;
    }
    let tx = conn.transaction().map_err(error)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS briefing_members(
            briefing_job_id TEXT NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
            original_job_id TEXT NOT NULL UNIQUE REFERENCES jobs(id) ON DELETE CASCADE,
            episode_id TEXT NOT NULL,
            ordinal INTEGER NOT NULL,
            PRIMARY KEY(briefing_job_id, original_job_id)
        );
        CREATE INDEX IF NOT EXISTS briefing_members_parent ON briefing_members(briefing_job_id,ordinal);
        UPDATE sources SET data=json_set(data,'$.sensitivity','normal');
        UPDATE events SET data=json_set(data,'$.sensitivity','normal');
        UPDATE jobs SET data=json_set(data,'$.sensitivity','normal');",
    ).map_err(error)?;
    let settings: Option<String> = tx
        .query_row("SELECT value FROM meta WHERE key='settings'", [], |row| {
            row.get(0)
        })
        .optional()
        .map_err(error)?;
    if let Some(raw) = settings {
        let mut settings: Value = serde_json::from_str(&raw).map_err(error)?;
        let object = settings
            .as_object_mut()
            .ok_or("Saved settings must be an object")?;
        let old_muted = object
            .get("paused")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || object
                .get("quiet")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        let muted = object
            .get("muted")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || old_muted;
        object.insert("muted".into(), json!(muted));
        object.insert("paused".into(), json!(false));
        object.insert("quiet".into(), json!(false));
        object.entry("presence_enabled").or_insert(json!(true));
        object
            .entry("camera_assist_enabled")
            .or_insert(json!(false));
        object
            .entry("shortcuts")
            .or_insert(json!({"check_and_speak":null,"toggle_mute":null}));
        tx.execute(
            "UPDATE meta SET value=?1 WHERE key='settings'",
            [encode(&settings)?],
        )
        .map_err(error)?;
    }
    if version < 4 {
        tx.execute("UPDATE sources SET data=json_set(data,'$.summary_enabled',json('true')) WHERE json_extract(data,'$.kind')='mail'", []).map_err(error)?;
    }
    playback::initialize(&tx)?;
    if version < 6 {
        tx.execute("INSERT OR IGNORE INTO playback_baselines(job_id,earlier_unknown) SELECT id,1 FROM jobs WHERE json_extract(data,'$.status')='completed' AND COALESCE(json_extract(data,'$.deleted'),0)=0",[]).map_err(error)?;
    }
    tx.execute(
        "UPDATE meta SET value=?1 WHERE key='schema_version'",
        [VERSION.to_string()],
    )
    .map_err(error)?;
    tx.commit().map_err(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_mail_defaults_are_enabled_once_without_changing_other_sources() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v3.sqlite");
        let mut conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT NOT NULL); CREATE TABLE jobs(id TEXT PRIMARY KEY,data TEXT); CREATE TABLE sources(data TEXT); CREATE TABLE events(data TEXT); INSERT INTO meta VALUES('schema_version','3'); INSERT INTO sources VALUES('{\"kind\":\"mail\",\"summary_enabled\":false}'),('{\"kind\":\"webhook\",\"summary_enabled\":false}');").unwrap();
        migrate(&mut conn, &path, true).unwrap();
        let enabled: bool = conn.query_row("SELECT json_extract(data,'$.summary_enabled') FROM sources WHERE json_extract(data,'$.kind')='mail'", [], |r|r.get(0)).unwrap();
        assert!(enabled);
        conn.execute(
            "UPDATE sources SET data=json_set(data,'$.summary_enabled',json('false'))",
            [],
        )
        .unwrap();
        migrate(&mut conn, &path, true).unwrap();
        let enabled: bool = conn.query_row("SELECT json_extract(data,'$.summary_enabled') FROM sources WHERE json_extract(data,'$.kind')='mail'", [], |r|r.get(0)).unwrap();
        assert!(!enabled);
    }

    #[test]
    fn version_two_manual_blocks_remain_muted_until_explicit_resume() {
        for flag in ["paused", "quiet"] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("v2.sqlite");
            let mut conn = Connection::open(&path).unwrap();
            conn.execute_batch("CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT NOT NULL); CREATE TABLE jobs(id TEXT PRIMARY KEY,data TEXT); CREATE TABLE sources(data TEXT); CREATE TABLE events(data TEXT); INSERT INTO meta VALUES('schema_version','2');").unwrap();
            let settings = json!({"muted":false, flag:true, "presence_enabled":true, "quiet_schedule_enabled":true});
            conn.execute(
                "INSERT INTO meta VALUES('settings',?1)",
                [settings.to_string()],
            )
            .unwrap();
            migrate(&mut conn, &path, true).unwrap();
            let raw: String = conn
                .query_row("SELECT value FROM meta WHERE key='settings'", [], |r| {
                    r.get(0)
                })
                .unwrap();
            let mut migrated: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(migrated["muted"], true);
            assert_eq!(migrated["paused"], false);
            assert_eq!(migrated["quiet"], false);
            assert_eq!(migrated["quiet_schedule_enabled"], true);
            migrated["muted"] = json!(false);
            conn.execute(
                "UPDATE meta SET value=?1 WHERE key='settings'",
                [migrated.to_string()],
            )
            .unwrap();
            migrate(&mut conn, &path, true).unwrap();
            let raw: String = conn
                .query_row("SELECT value FROM meta WHERE key='settings'", [], |r| {
                    r.get(0)
                })
                .unwrap();
            assert_eq!(serde_json::from_str::<Value>(&raw).unwrap()["muted"], false);
        }
    }

    #[test]
    fn legacy_settings_are_backed_up_and_migrated_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.sqlite");
        let mut conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE meta(key TEXT PRIMARY KEY,value TEXT NOT NULL);CREATE TABLE jobs(id TEXT PRIMARY KEY,data TEXT);CREATE TABLE sources(data TEXT);CREATE TABLE events(data TEXT);INSERT INTO meta VALUES('schema_version','1');INSERT INTO meta VALUES('settings','{\"presence_enabled\":false,\"paused\":true,\"quiet_schedule_enabled\":true}');INSERT INTO sources VALUES('{\"sensitivity\":\"private\"}');").unwrap();
        migrate(&mut conn, &path, true).unwrap();
        let raw: String = conn
            .query_row("SELECT value FROM meta WHERE key='settings'", [], |row| {
                row.get(0)
            })
            .unwrap();
        let settings: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(settings["presence_enabled"], false);
        assert_eq!(settings["muted"], true);
        assert_eq!(settings["paused"], false);
        assert_eq!(settings["quiet_schedule_enabled"], true);
        let count_backups = || {
            std::fs::read_dir(dir.path())
                .unwrap()
                .filter(|entry| {
                    entry
                        .as_ref()
                        .unwrap()
                        .file_name()
                        .to_string_lossy()
                        .contains("before-v6")
                })
                .count()
        };
        assert_eq!(count_backups(), 1);
        migrate(&mut conn, &path, true).unwrap();
        assert_eq!(count_backups(), 1);
    }
}
