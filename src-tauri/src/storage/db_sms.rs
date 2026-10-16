use super::*;
use crate::platform::sms::Watermark;
use serde::{Deserialize,Serialize};
#[derive(Default,Clone,Serialize,Deserialize)]
pub struct SmsCounts { pub excluded:u64,pub classified:u64,pub unsupported:u64,pub failed:u64,pub skipped:u64 }
pub(super)fn initialize(c:&Connection)->Result<(),String>{c.execute_batch("CREATE TABLE IF NOT EXISTS sms_claims(key TEXT PRIMARY KEY,state TEXT NOT NULL,created_at INTEGER NOT NULL);").map_err(error)}
impl Database {
    pub async fn sms_watermark(&self,source:&str,epoch:&str)->Result<Option<Watermark>,String>{self.meta(&format!("sms-watermark:{source}:{epoch}")).await?.map(decode).transpose()}
    pub async fn sms_checkpoint(&self,source:&str,epoch:&str,watermark:&Watermark)->Result<(),String>{self.set_meta(&format!("sms-watermark:{source}:{epoch}"),&encode(watermark)?).await}
    pub async fn sms_claim(&self,guid:&str)->Result<bool,String>{let key=token_hash(guid);self.call(move|c|c.execute("INSERT OR IGNORE INTO sms_claims VALUES(?1,'claimed',?2)",params![key,now_ms()]).map(|n|n==1).map_err(error)).await}
    pub async fn sms_finish(&self,guid:&str,state:&str)->Result<(),String>{let key=token_hash(guid);let state=state.to_owned();self.call(move|c|c.execute("UPDATE sms_claims SET state=?2 WHERE key=?1",params![key,state]).map(|_|()).map_err(error)).await}
    pub async fn sms_counts(&self,source:&str)->Result<SmsCounts,String>{self.meta(&format!("sms-counts:{source}")).await?.map(decode).transpose().map(|v|v.unwrap_or_default())}
    pub async fn save_sms_counts(&self,source:&str,counts:&SmsCounts)->Result<(),String>{self.set_meta(&format!("sms-counts:{source}"),&encode(counts)?).await}
}
#[cfg(test)]mod tests {
    use super::*;
    #[tokio::test]async fn claims_survive_restart_without_storing_body_or_code(){let d=tempfile::tempdir().unwrap();let p=d.path().join("db");let db=Database::open(&p).unwrap();assert!(db.sms_claim("fixture-guid").await.unwrap());db.sms_finish("fixture-guid","code").await.unwrap();let other=Database::open(&p).unwrap();assert!(!other.sms_claim("fixture-guid").await.unwrap());let count=other.call(|c|c.query_row("SELECT COUNT(*) FROM events",[],|r|r.get::<_,u64>(0)).map_err(error)).await.unwrap();assert_eq!(count,0);let w=Watermark{identity:"fixture".into(),row:4,since_ms:1,observed_at:1};other.sms_checkpoint("source","epoch",&w).await.unwrap();assert_eq!(db.sms_watermark("source","epoch").await.unwrap().unwrap().row,4);assert!(db.sms_watermark("source","new-epoch").await.unwrap().is_none());}
}
