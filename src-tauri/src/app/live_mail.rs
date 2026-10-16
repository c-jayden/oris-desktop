use super::core::Core;
use crate::{domain::{mail_policy,model::{Source,MailConfig,now_ms}}, integrations::{mail::MailMessage,services}};
use std::sync::Arc;

pub enum Delivery { Ordinary, Notice(String), Consumed }
// Only the live polling path calls this workflow. Historical review never does.
pub async fn classify(core:&Arc<Core>,source:&Source,config:&MailConfig,key:&str,message:&MailMessage)->Result<Delivery,String>{
    let haystack=format!("{} {}",message.subject,message.body).to_lowercase();
    let words=|name:&str|source.config.get(name).and_then(serde_json::Value::as_array).map(|items|items.iter().filter_map(serde_json::Value::as_str).filter(|word|!word.trim().is_empty()).map(str::to_lowercase).collect::<Vec<_>>()).unwrap_or_default();
    let include=words("include_keywords");
    if words("exclude_keywords").iter().any(|word|haystack.contains(word)) || (!include.is_empty()&&!include.iter().any(|word|haystack.contains(word))) {return Ok(Delivery::Ordinary);}
    let (fresh,state)=core.db.claim_live_mail(key).await?;
    if !fresh {return Ok(match state.as_str(){"verification"|"promotion"|"discarded"=>Delivery::Consumed,"processing"=>Delivery::Notice("新邮件分类尚未完成，请查看原文。".into()),"ordinary_code"=>Delivery::Notice("收到需要核对的账户或业务邮件，请查看原文。".into()),"uncertain" if mail_policy::potential_code(message)=>Delivery::Notice("收到一封可能包含验证码的新邮件，自动识别未完成，请查看原文或邮箱。".into()),_=>Delivery::Ordinary});}
    let settings=core.settings.read().await.summary.clone();
    let result=tokio::time::timeout(std::time::Duration::from_secs(20),services::analyze_mail(&settings,message)).await;
    let analysis=match result {Ok(Ok(analysis))=>Some(analysis),_=>None};
    let current=core.db.source(&source.id).await?;
    let current_config:MailConfig=serde_json::from_value(current.config.clone()).map_err(|_|"邮箱配置已改变")?;
    if !current.enabled || crate::storage::config::mail_fingerprint(config)!=crate::storage::config::mail_fingerprint(&current_config){core.db.finish_live_mail(key,"discarded",None).await?;return Ok(Delivery::Consumed);}
    if let Some(analysis)=analysis {
        if mail_policy::is_promotion(&analysis,Some(message)) {core.db.finish_live_mail(key,"promotion",Some(analysis)).await?;return Ok(Delivery::Consumed);}
        if mail_policy::is_verification(&analysis) || analysis.verification.is_some() {
            let pure_code=mail_policy::is_verification(&analysis);
            let notice=analysis.summary.clone();
            let code=analysis.verification.as_ref().and_then(|candidate|mail_policy::fresh_code(message,candidate,now_ms()));
            // Claim before any UI/clipboard side effect; a crash must not replay it.
            core.db.finish_live_mail(key,if pure_code{"verification"}else{"ordinary_code"},Some(analysis)).await?;
            if let Some(code)=code {
                #[cfg(target_os="macos")]
                {
                    let id=key.to_owned();let sender=message.from.chars().take(160).collect::<String>();let subject=message.subject.chars().take(160).collect::<String>();
                    let app=core.app.clone();let _=app.run_on_main_thread(move||{let _=crate::platform::native::show_code_alert(&id,&sender,&subject,&code.code,code.expires_at);});
                }
                #[cfg(not(target_os="macos"))]
                {let _=code;return Ok(Delivery::Notice("收到验证码邮件，请在邮箱中查看。".into()));}
            }
            return Ok(if pure_code{Delivery::Consumed}else{Delivery::Notice(notice)});
        }
        core.db.finish_live_mail(key,"ordinary",Some(analysis)).await?;Ok(Delivery::Ordinary)
    } else {
        core.db.finish_live_mail(key,"uncertain",None).await?;
        Ok(if mail_policy::potential_code(message){Delivery::Notice("收到一封可能包含验证码的新邮件，自动识别未完成，请查看原文或邮箱。".into())}else{Delivery::Ordinary})
    }
}
