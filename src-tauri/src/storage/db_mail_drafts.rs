//! Setup ownership is durable; secret bytes remain only in the credential store.
use super::*;

pub(super) fn initialize(c: &Connection) -> Result<(), String> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS mail_setup_attempts(sequence INTEGER PRIMARY KEY AUTOINCREMENT,id TEXT NOT NULL UNIQUE,source_id TEXT NOT NULL,variable TEXT NOT NULL,state TEXT NOT NULL,operation_id TEXT,created_at INTEGER NOT NULL,published INTEGER NOT NULL DEFAULT 0,discarded INTEGER NOT NULL DEFAULT 0);
    CREATE INDEX IF NOT EXISTS mail_setup_source ON mail_setup_attempts(source_id,sequence);
    CREATE TABLE IF NOT EXISTS mail_owned_credentials(name TEXT PRIMARY KEY,variable TEXT NOT NULL UNIQUE,source_id TEXT NOT NULL,fingerprint TEXT NOT NULL,state TEXT NOT NULL,created_at INTEGER NOT NULL);").map_err(error)?;
    let exists:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('mail_setup_attempts') WHERE name='published')",[],|row|row.get(0)).map_err(error)?;
    if !exists {
        c.execute_batch(
            "ALTER TABLE mail_setup_attempts ADD COLUMN published INTEGER NOT NULL DEFAULT 0",
        )
        .map_err(error)?;
    }
    let discarded:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('mail_setup_attempts') WHERE name='discarded')",[],|row|row.get(0)).map_err(error)?;
    if !discarded {
        c.execute_batch(
            "ALTER TABLE mail_setup_attempts ADD COLUMN discarded INTEGER NOT NULL DEFAULT 0",
        )
        .map_err(error)?;
    }
    Ok(())
}

#[cfg(all(
    test,
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
mod tests {
    use super::*;
    #[tokio::test]
    async fn bounded_collection_rotates_past_protected_entries_without_starving_later_values() {
        let root = tempfile::tempdir().unwrap();
        let env =
            crate::storage::env_file::EnvStore::open(root.path(), Default::default()).unwrap();
        let db = Database::open(&root.path().join("db"))
            .unwrap()
            .with_files(root.path(), env.clone())
            .await
            .unwrap();
        let files = db.files.clone().unwrap();
        env.set("ORIS_GC_064", "batch-fixture-value").unwrap();
        db.call(move|c|{
            for index in 0..65{let name=format!("mail:{index:03}");let variable=format!("ORIS_GC_{index:03}");let value=fingerprint(&files,&variable,"batch-fixture-value");c.execute("INSERT INTO mail_owned_credentials VALUES(?1,?2,'fixture',?3,'owned',1)",params![name,variable,value]).map_err(error)?;
                if index<64{c.execute("INSERT INTO mail_setup_attempts(id,source_id,variable,state,created_at) VALUES(?1,'fixture',?2,'testing',1)",params![format!("held-{index}"),variable]).map_err(error)?;}}
            assert_eq!(collect(c,&files)?,0);assert_eq!(collect(c,&files)?,1);Ok(())
        }).await.unwrap();
        assert!(env.get("ORIS_GC_064").is_none());
    }
}
fn selected(c: &Connection, source: &str, id: &str) -> Result<bool, String> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM meta WHERE key=?1 AND json_extract(value,'$.setup_id')=?2)",
        params![format!("mail_draft:{source}"), id],
        |row| row.get(0),
    )
    .map_err(error)
}
pub(super) fn finish(c: &Connection, id: &str, state: &str) -> Result<bool, String> {
    let source: Option<String> = c
        .query_row(
            "SELECT source_id FROM mail_setup_attempts WHERE id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()
        .map_err(error)?;
    let Some(source) = source else {
        return Ok(false);
    };
    let changed=c.execute("UPDATE mail_setup_attempts SET state=?2 WHERE id=?1 AND state IN ('staging','testing')",params![id,state]).map_err(error)?;
    let current = selected(c, &source, id)?;
    if current && changed > 0 {
        c.execute(
            "UPDATE meta SET value=json_set(value,'$.state',?2) WHERE key=?1",
            params![format!("mail_draft:{source}"), state],
        )
        .map_err(error)?;
    }
    Ok(current)
}
pub(super) fn remove_draft(c: &Connection, source: &str) -> Result<(), String> {
    c.execute(
        "DELETE FROM meta WHERE key=?1",
        [format!("mail_draft:{source}")],
    )
    .map_err(error)?;
    Ok(())
}
#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
fn fingerprint(
    files: &crate::storage::config_file::ConfigFiles,
    variable: &str,
    value: &str,
) -> String {
    operations::fingerprint(
        "owned.mail.credential.v1",
        &serde_json::json!([files.revision_key, variable, value]),
    )
}
#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
pub(super) fn remember_active(
    c: &Connection,
    files: &crate::storage::config_file::ConfigFiles,
    source: &Source,
) -> Result<(), String> {
    if source.kind != "mail" || source.config["credential_mode"] == "reference" {
        return Ok(());
    }
    let credential = source.config["credential_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .unwrap_or(&source.id);
    if credential != source.id
        && !credential
            .strip_prefix(&format!("{}-", source.id))
            .is_some_and(|suffix| uuid::Uuid::parse_str(suffix).is_ok())
    {
        return Ok(());
    }
    let name = format!("mail:{credential}");
    let Some(variable) = crate::storage::secrets::environment_name(&name) else {
        return Ok(());
    };
    if source.config["secret_env"] != variable || files.env.origin(&variable) != Some("env_file") {
        return Ok(());
    }
    let Some(value) = files.env.get(&variable) else {
        return Ok(());
    };
    c.execute("INSERT INTO mail_owned_credentials VALUES(?1,?2,?3,?4,'owned',?5) ON CONFLICT(name) DO UPDATE SET fingerprint=excluded.fingerprint,state='owned' WHERE mail_owned_credentials.variable=excluded.variable AND mail_owned_credentials.source_id=excluded.source_id",params![name,variable,source.id,fingerprint(files,&variable,&value),now_ms()]).map_err(error)?;
    Ok(())
}

#[cfg(all(
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
fn collect(
    c: &mut Connection,
    files: &crate::storage::config_file::ConfigFiles,
) -> Result<usize, String> {
    if !files.healthy() {
        return Err("Credential cleanup requires healthy configuration".into());
    }
    let leases = files
        .env
        .leases
        .lock()
        .map_err(|_| "Credential usage state unavailable")?;
    let mut after: String = c
        .query_row(
            "SELECT value FROM meta WHERE key='mail_cleanup_cursor'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(error)?
        .unwrap_or_default();
    let mut rows = Vec::new();
    for _ in 0..2 {
        let mut query=c.prepare("SELECT name,variable,fingerprint FROM mail_owned_credentials WHERE state='owned' AND name>?1 ORDER BY name LIMIT 64").map_err(error)?;
        rows = query
            .query_map([&after], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(error)?;
        if !rows.is_empty() {
            break;
        }
        after.clear();
    }
    let mut removed = 0;
    for (name, variable, expected) in rows {
        c.execute("INSERT INTO meta VALUES('mail_cleanup_cursor',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[&name]).map_err(error)?;
        if leases.get(&variable).copied().unwrap_or(0) > 0 {
            continue;
        }
        let used:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM sources WHERE json_extract(data,'$.config.secret_env')=?1 OR json_extract(data,'$.config.token_env')=?1) OR EXISTS(SELECT 1 FROM meta WHERE key GLOB 'mail_draft:*' AND json_extract(value,'$.source.config.secret_env')=?1) OR EXISTS(SELECT 1 FROM mail_setup_attempts WHERE variable=?1 AND state IN ('staging','testing'))",[&variable],|row|row.get(0)).map_err(error)?;
        if used {
            continue;
        }
        let (value, origin) = files.env.entry(&variable);
        if origin == Some("process_env")
            || value
                .as_deref()
                .is_some_and(|value| fingerprint(files, &variable, value) != expected)
        {
            c.execute(
                "UPDATE mail_owned_credentials SET state='external',fingerprint='' WHERE name=?1",
                [&name],
            )
            .map_err(error)?;
            continue;
        }
        let tx = c.transaction().map_err(error)?;
        tx.execute(
            "UPDATE mail_owned_credentials SET state='collected',fingerprint='' WHERE name=?1",
            [&name],
        )
        .map_err(error)?;
        if let Some(value) = value {
            let staged = files.env.stage_change(&variable, Some(&value), None)?;
            if let Err(error) = tx.commit().map_err(error) {
                if staged.rollback().is_err() {
                    files.block();
                }
                return Err(error);
            }
            staged.publish();
            removed += 1;
        } else {
            tx.commit().map_err(error)?;
        }
    }
    Ok(removed)
}

pub struct SetupGuard {
    db: Database,
    id: String,
}
impl Drop for SetupGuard {
    fn drop(&mut self) {
        self.db.abandon_mail_setup(self.id.clone());
    }
}
impl Database {
    pub async fn begin_mail_setup(
        &self,
        draft: &Source,
        owned: Option<(&str, &str)>,
    ) -> Result<(String, SetupGuard), String> {
        let draft = draft.clone();
        let id = uuid::Uuid::new_v4().to_string();
        let attempt = id.clone();
        let operation = crate::app::context::operation_id();
        let expected = crate::app::context::expected_configuration("source", &draft.id);
        let owned = owned.map(|(name, value)| (name.to_owned(), value.to_owned()));
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let files = self.files.clone();
        self.call(move|c|{let tx=c.transaction().map_err(error)?;revisions::check(&tx,"source",&draft.id,expected)?;let variable=draft.config["secret_env"].as_str().ok_or("Mail credential reference missing")?;
            #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
            if let Some(files)=&files{if let Some(raw)=tx.query_row("SELECT data FROM sources WHERE id=?1",[&draft.id],|row|row.get::<_,String>(0)).optional().map_err(error)?{remember_active(&tx,files,&decode::<Source>(raw)?)?;}}
            if let Some((name,value))=&owned{
                let credential=draft.config["credential_id"].as_str().ok_or("Managed credential identity missing")?;
                if name!=&format!("mail:{credential}")||!credential.strip_prefix(&format!("{}-",draft.id)).is_some_and(|suffix|uuid::Uuid::parse_str(suffix).is_ok())||crate::storage::secrets::environment_name(name).as_deref()!=Some(variable){return Err("Invalid setup credential ownership".into());}
                #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
                if let Some(files)=&files{
                    if files.env.origin(variable).is_some(){return Err("Setup credential already exists; not overwritten".into());}
                    tx.execute("INSERT INTO mail_owned_credentials VALUES(?1,?2,?3,?4,'owned',?5)",params![name,variable,draft.id,fingerprint(files,variable,value),now_ms()]).map_err(error)?;
                }
            }
            tx.execute("INSERT INTO mail_setup_attempts(id,source_id,variable,state,operation_id,created_at) VALUES(?1,?2,?3,'staging',?4,?5)",params![attempt,draft.id,variable,operation,now_ms()]).map_err(error)?;
            operations::link(&tx,operation.as_deref(),"mail_setup",&attempt,"result")?;tx.commit().map_err(error)
        }).await?;
        Ok((
            id.clone(),
            SetupGuard {
                db: self.clone(),
                id,
            },
        ))
    }
    pub async fn publish_mail_setup(&self, id: &str, draft: &Source) -> Result<bool, String> {
        let (id, draft) = (id.to_owned(), draft.clone());
        self.call(move|c|{let tx=c.transaction().map_err(error)?;
            let latest:bool=tx.query_row("SELECT NOT EXISTS(SELECT 1 FROM mail_setup_attempts WHERE source_id=?1 AND sequence>(SELECT sequence FROM mail_setup_attempts WHERE id=?2))",params![draft.id,id],|row|row.get(0)).map_err(error)?;
            if tx.execute("UPDATE mail_setup_attempts SET state='testing',published=1 WHERE id=?1 AND state='staging' AND discarded=0",[&id]).map_err(error)?==0{return Ok(false);}
            if latest{tx.execute("INSERT INTO meta VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![format!("mail_draft:{}",draft.id),encode(&serde_json::json!({"source":draft,"state":"testing","setup_id":id}))?]).map_err(error)?;}tx.commit().map_err(error)?;Ok(latest)
        }).await
    }
    pub async fn finish_mail_setup(&self, id: &str, state: &str) -> Result<bool, String> {
        let (id, state) = (id.to_owned(), state.to_owned());
        self.call(move |c| {
            let tx = c.transaction().map_err(error)?;
            let current = finish(&tx, &id, &state)?;
            tx.commit().map_err(error)?;
            Ok(current)
        })
        .await
    }
    pub async fn saved_mail_credential(
        &self,
        source: &str,
        credential: &str,
        variable: &str,
    ) -> Result<bool, String> {
        let (source, credential, variable) = (
            source.to_owned(),
            credential.to_owned(),
            variable.to_owned(),
        );
        self.call(move|c|c.query_row("SELECT EXISTS(SELECT 1 FROM meta WHERE key=?1 AND json_extract(value,'$.source.config.credential_id')=?2 AND json_extract(value,'$.source.config.secret_env')=?3)",params![format!("mail_draft:{source}"),credential,variable],|row|row.get(0)).map_err(error)).await
    }
    pub async fn mail_drafts(&self) -> Result<Vec<serde_json::Value>, String> {
        self.call(|c| {
            let mut query = c
                .prepare("SELECT value FROM meta WHERE key GLOB 'mail_draft:*' ORDER BY key")
                .map_err(error)?;
            let rows = query
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(error)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(error)?;
            rows.into_iter().map(decode).collect()
        })
        .await
    }
    pub async fn discard_mail_draft(&self, id: &str) -> Result<(), String> {
        uuid::Uuid::parse_str(id).map_err(|_| "Invalid mail setup identity")?;
        let id = id.to_owned();
        let operation = crate::app::context::operation_id();
        self.call(move|c|{let tx=c.transaction().map_err(error)?;operations::link(&tx,operation.as_deref(),"mail_setup",&id,"target")?;
            tx.execute("UPDATE mail_setup_attempts SET discarded=1 WHERE id=?1",[&id]).map_err(error)?;
            tx.execute("DELETE FROM meta WHERE key GLOB 'mail_draft:*' AND json_extract(value,'$.setup_id')=?1",[&id]).map_err(error)?;tx.commit().map_err(error)
        }).await
    }
    pub async fn cleanup_mail_credentials(&self) -> Result<usize, String> {
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        if let Some(files) = self.files.clone() {
            return self.call(move |c| collect(c, &files)).await;
        }
        Ok(0)
    }
    pub async fn recover_mail_setups(&self) -> Result<(), String> {
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let files = self.files.clone();
        self.call(move|c|{let tx=c.transaction().map_err(error)?;let mut query=tx.prepare("SELECT key,value FROM meta WHERE key GLOB 'mail_draft:*' AND json_extract(value,'$.setup_id') IS NULL").map_err(error)?;
            let rows=query.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?))).map_err(error)?.collect::<Result<Vec<_>,_>>().map_err(error)?;drop(query);
            for(key,raw)in rows{let mut value:serde_json::Value=decode(raw)?;let source:Source=serde_json::from_value(value["source"].clone()).map_err(|_|"Legacy mail draft requires repair")?;let id=uuid::Uuid::new_v4().to_string();let variable=source.config["secret_env"].as_str().unwrap_or("");
                #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
                if let Some(files)=&files{remember_active(&tx,files,&source)?;}
                tx.execute("INSERT INTO mail_setup_attempts(id,source_id,variable,state,created_at,published) VALUES(?1,?2,?3,'interrupted',?4,1)",params![id,source.id,variable,now_ms()]).map_err(error)?;value["setup_id"]=serde_json::json!(id);value["state"]=serde_json::json!("interrupted");tx.execute("UPDATE meta SET value=?2 WHERE key=?1",params![key,encode(&value)?]).map_err(error)?;
            }tx.commit().map_err(error)
        }).await?;
        self.call(|c| {
            let tx = c.transaction().map_err(error)?;
            let mut query = tx
                .prepare("SELECT id FROM mail_setup_attempts WHERE state IN ('staging','testing')")
                .map_err(error)?;
            let ids = query
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(error)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(error)?;
            drop(query);
            for id in ids {
                finish(&tx, &id, "interrupted")?;
            }
            tx.commit().map_err(error)
        })
        .await?;
        if self.cleanup_mail_credentials().await.is_err() {
            log::warn!("MAIL_CREDENTIAL_CLEANUP_PENDING; detail=redacted");
        }
        Ok(())
    }
    fn abandon_mail_setup(&self, id: String) {
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let (files, replay) = (self.files.clone(), self.replay.clone());
        let _ = self.sender.send(Box::new(move |c| {
            #[cfg(all(
                any(target_os = "macos", target_os = "windows"),
                feature = "isolated-release"
            ))]
            {
                if files.as_ref().is_some_and(|files| !files.healthy()) {
                    return;
                }
                match replay.lock() {
                    Ok(value) => {
                        if value.as_ref().is_some_and(|fence| {
                            fence.broken.load(std::sync::atomic::Ordering::SeqCst)
                        }) {
                            return;
                        }
                    }
                    Err(_) => return,
                }
            }
            if finish(c, &id, "interrupted").is_err() {
                log::warn!("MAIL_SETUP_RECOVERY_PENDING; detail=redacted");
                return;
            }
            #[cfg(all(
                any(target_os = "macos", target_os = "windows"),
                feature = "isolated-release"
            ))]
            {
                if let Some(files) = &files {
                    if collect(c, files).is_err() {
                        log::warn!("MAIL_CREDENTIAL_CLEANUP_PENDING; detail=redacted");
                    }
                }
                if let Some(fence) = replay.lock().ok().and_then(|value| value.clone()) {
                    let _ = fence.checkpoint(c);
                }
            }
        }));
    }
}
