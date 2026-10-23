use super::*;
use crate::domain::{mail_policy, mail_review::Analysis};

pub(super) fn initialize(c: &Connection) -> Result<(), String> {
    c.execute_batch("CREATE TABLE IF NOT EXISTS live_mail_decisions(key TEXT PRIMARY KEY,state TEXT NOT NULL,created_at INTEGER NOT NULL,updated_at INTEGER NOT NULL);").map_err(error)
}
impl Database {
    // The durable decision contains no code, evidence text or clipboard contents.
    pub async fn claim_live_mail(&self, key: &str) -> Result<(bool, String), String> {
        let key = key.to_owned();
        self.call(move|c|{
            let tx=c.transaction().map_err(error)?;
            if let Some(state)=tx.query_row("SELECT state FROM live_mail_decisions WHERE key=?1",[&key],|r|r.get::<_,String>(0)).optional().map_err(error)?{return Ok((false,state));}
            let (owner,notification,raw,state):(Option<String>,Option<String>,Option<String>,String)=tx.query_row("SELECT COALESCE(summary_owner,claimed_run),notification_job,analysis_json,analysis_state FROM mail_ledger WHERE key=?1",[&key],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(error)?;
            let historic=owner.is_some() || notification.is_some() || raw.is_some() || state=="working";
            let decision=if historic {
                if let Some(raw)=raw {match decode::<Analysis>(raw) {Ok(analysis)=>{if mail_policy::is_verification(&analysis){"verification"}else if mail_policy::is_promotion(&analysis,None){"promotion"}else{"ordinary"}},Err(_)=>"uncertain"}}
                else if state=="working" {"uncertain"} else {"ordinary"}
            } else {"processing"};
            tx.execute("INSERT INTO live_mail_decisions VALUES(?1,?2,?3,?3)",params![key,decision,now_ms()]).map_err(error)?;tx.commit().map_err(error)?;
            Ok((!historic,decision.into()))
        }).await
    }
    pub async fn finish_live_mail(
        &self,
        key: &str,
        state: &str,
        analysis: Option<Analysis>,
    ) -> Result<(), String> {
        let key = key.to_owned();
        let state = state.to_owned();
        self.call(move|c|{
            let tx=c.transaction().map_err(error)?;
            tx.execute("UPDATE live_mail_decisions SET state=?2,updated_at=?3 WHERE key=?1 AND state='processing'",params![key,state,now_ms()]).map_err(error)?;
            if let Some(analysis)=analysis {
                let raw:Option<String>=tx.query_row("SELECT COALESCE(message_json,header_json) FROM mail_ledger WHERE key=?1",[&key],|r|r.get(0)).map_err(error)?;
                let mail=raw.map(decode).transpose()?;
                let updated=tx.execute("UPDATE mail_ledger SET analysis_state='done',analysis_json=?2,error=NULL,summary_owner=COALESCE(summary_owner,'live') WHERE key=?1 AND analysis_state IN ('pending','failed')",params![key,encode(&analysis)?]).map_err(error)?;
                if updated>0 {mail_visibility::remember(&tx,&key,&analysis,mail.as_ref())?;}
            }
            tx.commit().map_err(error)
        }).await
    }
}
