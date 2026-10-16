use super::*;
impl Database {
    pub async fn activate_mail(
        &self,
        source: Source,
        expected: Option<Source>,
        signature: String,
    ) -> Result<(), String> {
        #[cfg(all(target_os = "macos", feature = "isolated-release"))]
        let files = self.files.clone();
        self.call(move |conn| {
            let tx=conn.transaction().map_err(error)?;
            let current:Option<String>=tx.query_row("SELECT data FROM sources WHERE id=?1",[&source.id],|r|r.get(0)).optional().map_err(error)?;
            let current=current.map(|s|decode::<Source>(s)).transpose()?;
            if serde_json::to_value(current).map_err(error)? != serde_json::to_value(expected).map_err(error)? {return Err("邮箱已被其他操作修改或删除；草稿保留，请重新打开后再保存".into());}
            tx.execute("INSERT INTO sources(id,token_hash,data) VALUES(?1,NULL,?2) ON CONFLICT(id) DO UPDATE SET data=excluded.data",params![source.id,encode(&source)?]).map_err(error)?;
            tx.execute("INSERT OR REPLACE INTO meta(key,value) VALUES(?1,?2)",params![format!("mail_test:{}",source.id),signature]).map_err(error)?;
            tx.execute("DELETE FROM meta WHERE key=?1",[format!("mail_draft:{}",source.id)]).map_err(error)?;
            #[cfg(all(target_os="macos",feature="isolated-release"))]
            let checkpoint=files.as_ref().map(|f|f.checkpoint()).transpose()?;
            #[cfg(all(target_os="macos",feature="isolated-release"))]
            if let Some(files)=&files { files.save_source(&source)?; }
            if let Err(e)=tx.commit().map_err(error) {
                #[cfg(all(target_os="macos",feature="isolated-release"))]
                if let (Some(files),Some(old))=(&files,checkpoint) {if files.restore(old).is_err(){files.block();}}
                return Err(e);
            }
            Ok(())
        }).await
    }
}
