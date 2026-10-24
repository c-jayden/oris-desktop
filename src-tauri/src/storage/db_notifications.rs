//! A system-app selection is one configuration commit. Rechecking duplicates
//! inside the transaction makes concurrent additions idempotent.
use super::*;
impl Database {
    pub async fn save_notification_sources(&self, sources: Vec<Source>) -> Result<(), String> {
        for source in &sources {
            crate::domain::notification_policy::validate_config(source)?;
        }
        let sources = sources
            .into_iter()
            .map(|source| {
                let expected = crate::app::context::expected_configuration("source", &source.id);
                (source, expected)
            })
            .collect::<Vec<_>>();
        let operation = crate::app::context::operation_id();
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let files = self.files.clone();
        self.call(move|conn|{
            for(source,_)in &sources{operations::link(conn,operation.as_deref(),"source",&source.id,"intent")?;}
            let tx=conn.transaction().map_err(error)?;let mut saved=Vec::new();
            for (mut source,expected) in sources {
                source.sensitivity="normal".into();
                let bundle=source.config["bundle_id"].as_str().filter(|id|!id.is_empty()).ok_or("Notification application required")?;
                if source.kind!="notification"{return Err("Invalid notification source".into());}
                let exists:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sources WHERE id=?1)",[&source.id],|row|row.get(0)).map_err(error)?;
                let duplicate:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM sources WHERE id<>?1 AND json_extract(data,'$.kind')='notification' AND json_extract(data,'$.config.bundle_id')=?2)",params![source.id,bundle],|row|row.get(0)).map_err(error)?;
                if duplicate {if exists{return Err("Notification application is already configured".into());}continue;}
                let old:Option<String>=tx.query_row("SELECT data FROM sources WHERE id=?1",[&source.id],|r|r.get(0)).optional().map_err(error)?;
                let old=old.map(decode::<Source>).transpose()?;
                revisions::source(&tx,&mut source,None,expected)?;
                notification_policy::reconcile(&tx,old.as_ref(),&source)?;
                tx.execute("INSERT INTO sources(id,token_hash,data) VALUES(?1,NULL,?2) ON CONFLICT(id) DO UPDATE SET data=excluded.data",params![source.id,encode(&source)?]).map_err(error)?;
                if !source.enabled{briefings::invalidate_source(&tx,&source.id)?;automation::cancel_pending(&tx,None,Some(&source.id))?;}
                operations::link(&tx,operation.as_deref(),"source",&source.id,"result")?;saved.push(source);
            }
            #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
            let checkpoint=files.as_ref().map(|files|files.checkpoint()).transpose()?;
            #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
            if let Some(files)=&files{if !saved.is_empty(){files.save_notification_sources(&saved)?;}}
            if let Err(error)=tx.commit().map_err(error){
                #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
                if let (Some(files),Some(checkpoint))=(files,checkpoint){if files.restore(checkpoint).is_err(){files.block();}}
                return Err(error);
            }Ok(())
        }).await
    }
}

#[cfg(all(
    test,
    any(target_os = "macos", target_os = "windows"),
    feature = "isolated-release"
))]
mod tests {
    use super::*;
    #[tokio::test]
    async fn notification_selection_is_atomic_and_concurrent_duplicates_do_not_replace_policy() {
        let root = tempfile::tempdir().unwrap();
        let env =
            crate::storage::env_file::EnvStore::open(root.path(), Default::default()).unwrap();
        let db = Database::open(&root.path().join("fixture.sqlite"))
            .unwrap()
            .with_files(root.path(), env)
            .await
            .unwrap();
        let source = |id: &str, bundle: &str| Source {
            revision: 0,
            id: id.into(),
            name: "Fixture".into(),
            kind: "notification".into(),
            enabled: false,
            summary_enabled: false,
            sensitivity: "normal".into(),
            token_hint: None,
            config: serde_json::json!({"bundle_id":bundle}),
            created_at: 1,
        };
        let first = source("first", "fixture.app.first");
        let mut invalid = source("invalid", "fixture.app.invalid");
        invalid.kind = "webhook".into();
        let before = std::fs::read(root.path().join("config.toml")).unwrap();
        assert!(db
            .save_notification_sources(vec![first.clone(), invalid])
            .await
            .is_err());
        assert!(db.sources().await.unwrap().is_empty());
        assert_eq!(
            db.configuration_revision("source", "first").await.unwrap(),
            0
        );
        assert_eq!(
            std::fs::read(root.path().join("config.toml")).unwrap(),
            before
        );
        db.save_notification_sources(vec![first, source("second", "fixture.app.second")])
            .await
            .unwrap();
        db.save_notification_sources(vec![source("duplicate", "fixture.app.first")])
            .await
            .unwrap();
        assert_eq!(db.sources().await.unwrap().len(), 2);
        assert!(!db.source("first").await.unwrap().enabled);
        assert_eq!(
            db.configuration_revision("source", "duplicate")
                .await
                .unwrap(),
            0
        );
    }
}
