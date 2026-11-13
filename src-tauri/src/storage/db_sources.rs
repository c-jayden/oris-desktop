//! Source storage and token authentication.
use super::*;
impl Database {
    pub async fn sources(&self) -> Result<Vec<Source>, String> {
        self.call(|c| list_json(c, "SELECT data FROM sources ORDER BY id"))
            .await
    }
    pub async fn source(&self, id: &str) -> Result<Source, String> {
        let id = id.to_string();
        self.call(move |c| {
            let v: Option<String> = c
                .query_row("SELECT data FROM sources WHERE id=?1", [id], |r| r.get(0))
                .optional()
                .map_err(error)?;
            decode(v.ok_or("来源不存在")?)
        })
        .await
    }
    pub async fn save_source(&self, s: &Source, token: Option<&str>) -> Result<Source, String> {
        crate::domain::notification_policy::validate_config(s)?;
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        if self.files.is_some() {
            return self.save_file_source(s, token).await;
        }
        let mut s = s.clone();
        // Keep the legacy wire field readable, without retaining a second playback policy.
        s.sensitivity = "normal".into();
        let hash = token.map(token_hash);
        let expected = crate::app::context::expected_configuration("source", &s.id);
        let operation = crate::app::context::operation_id();
        self.call(move|c|{
            let tx=c.transaction().map_err(error)?;
            let old:Option<String>=tx.query_row("SELECT data FROM sources WHERE id=?1",[&s.id],|r|r.get(0)).optional().map_err(error)?;
            let old=old.map(decode::<Source>).transpose()?;
            revisions::source(&tx,&mut s,hash.as_deref(),expected)?;
            notification_policy::reconcile(&tx,old.as_ref(),&s)?;
            tx.execute("INSERT INTO sources(id,token_hash,data) VALUES(?1,?2,?3) ON CONFLICT(id) DO UPDATE SET token_hash=COALESCE(excluded.token_hash,sources.token_hash),data=excluded.data",params![s.id,hash,encode(&s)?]).map_err(error)?;
            if !s.enabled { briefings::invalidate_source(&tx, &s.id)?;automation::cancel_pending(&tx,None,Some(&s.id))?; }
            operations::link(&tx,operation.as_deref(),"source",&s.id,"result")?;
            tx.commit().map_err(error)?;Ok(s)
        }).await
    }
    pub async fn authenticate(&self, token: &str) -> Result<Option<Source>, String> {
        if token.trim().is_empty() {
            return Ok(None);
        }
        let hash = token_hash(token);
        self.call(move |c| {
            let raw: Option<String> = c
                .query_row(
                    "SELECT data FROM sources WHERE token_hash=?1",
                    [hash],
                    |r| r.get(0),
                )
                .optional()
                .map_err(error)?;
            raw.map(decode).transpose()
        })
        .await
    }
    pub async fn delete_source(&self, id: &str) -> Result<(), String> {
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            feature = "isolated-release"
        ))]
        if self.files.is_some() {
            return self.delete_file_source(id).await;
        }
        let expected = crate::app::context::expected_configuration("source", id);
        let id = id.to_string();
        self.call(move|c|{
            let tx=c.transaction().map_err(error)?;
            revisions::deleted(&tx,"source",&id,expected)?;mail_drafts::remove_draft(&tx,&id)?;
            automation::cancel_pending(&tx,None,Some(&id))?;
            reminders::cancel_source(&tx,&id)?;
            tx.execute("DELETE FROM sources WHERE id=?1",[&id]).map_err(error)?;
            let mut st=tx.prepare("SELECT data FROM jobs WHERE source_id=?1 AND status NOT IN ('completed','cancelled','skipped','expired')").map_err(error)?;
            let rows=st.query_map([&id],|r|r.get::<_,String>(0)).map_err(error)?.collect::<Result<Vec<_>,_>>().map_err(error)?;drop(st);
            for raw in rows {let mut j:Job=decode(raw)?;j.status="cancelled".into();j.wait_reason=Some("来源已删除".into());j.updated_at=now_ms();write_job(&tx,&j)?;}
            briefings::invalidate_source(&tx, &id)?;
            tx.commit().map_err(error)
        }).await
    }
}
