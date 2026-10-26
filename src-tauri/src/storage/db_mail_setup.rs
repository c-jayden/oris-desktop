// Activate a tested mail draft only if its source revision and setup attempt are still current.
use super::*;
impl Database {
    #[cfg(test)]
    pub async fn activate_mail(
        &self,
        source: Source,
        expected: Option<Source>,
        signature: String,
    ) -> Result<(), String> {
        self.activate_mail_attempt(source, expected, signature, None)
            .await
    }
    pub async fn activate_mail_attempt(
        &self,
        mut source: Source,
        expected: Option<Source>,
        signature: String,
        attempt: Option<String>,
    ) -> Result<(), String> {
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        let files = self.files.clone();
        let revision = crate::app::context::expected_configuration("source", &source.id);
        let operation = crate::app::context::operation_id();
        self.call(move |conn| {
            let tx=conn.transaction().map_err(error)?;
            if let Some(id)=&attempt{
                let latest:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM meta WHERE key=?1 AND json_extract(value,'$.setup_id')=?2) AND NOT EXISTS(SELECT 1 FROM mail_setup_attempts WHERE source_id=?3 AND sequence>(SELECT sequence FROM mail_setup_attempts WHERE id=?2))",params![format!("mail_draft:{}",source.id),id,source.id],|row|row.get(0)).map_err(error)?;
                if !latest{return Err("此草稿已被较新的保存取代；原连接保持不变".into());}
            }
            #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
            if let Some(files)=&files{mail_credentials::refresh(&tx,files,Some(&source.id),None)?;}
            let current:Option<String>=tx.query_row("SELECT data FROM sources WHERE id=?1",[&source.id],|r|r.get(0)).optional().map_err(error)?;
            let current=current.map(decode::<Source>).transpose()?;
            if serde_json::to_value(current).map_err(error)? != serde_json::to_value(expected).map_err(error)? {tx.commit().map_err(error)?;return Err("邮箱已被其他操作修改或删除；草稿保留，请重新打开后再保存".into());}
            revisions::source(&tx,&mut source,None,revision)?;
            #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
            if let Some(files)=&files{mail_credentials::record(&tx,files,&source)?;}
            if !source.enabled{automation::cancel_pending(&tx,None,Some(&source.id))?;}
            operations::link(&tx,operation.as_deref(),"source",&source.id,"result")?;
            tx.execute("INSERT INTO sources(id,token_hash,data) VALUES(?1,NULL,?2) ON CONFLICT(id) DO UPDATE SET data=excluded.data",params![source.id,encode(&source)?]).map_err(error)?;
            tx.execute("INSERT OR REPLACE INTO meta(key,value) VALUES(?1,?2)",params![format!("mail_test:{}",source.id),signature]).map_err(error)?;
            tx.execute("DELETE FROM meta WHERE key=?1",[format!("mail_draft:{}",source.id)]).map_err(error)?;
            if let Some(id)=attempt{tx.execute("UPDATE mail_setup_attempts SET state='activated' WHERE id=?1",[id]).map_err(error)?;}
            #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
            let checkpoint=files.as_ref().map(|f|f.checkpoint()).transpose()?;
            #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
            if let Some(files)=&files { files.save_source(&source)?; }
            if let Err(e)=tx.commit().map_err(error) {
                #[cfg(all(any(target_os="macos",target_os="windows"),feature="isolated-release"))]
                if let (Some(files),Some(old))=(&files,checkpoint) {if files.restore(old).is_err(){files.block();}}
                return Err(e);
            }
            Ok(())
        }).await
    }
}
