// Turn reviewed mail into durable speech deliveries while preventing duplicate reminders.
use super::*;
use crate::domain::mail_review::{Analysis, ReviewRun};
use crate::integrations::mail::MailMessage;

pub(super) fn initialize(conn: &Connection) -> Result<(), String> {
    conn.execute_batch("CREATE TABLE IF NOT EXISTS mail_review_delivery(run_id TEXT PRIMARY KEY,job_id TEXT NOT NULL UNIQUE,revision INTEGER NOT NULL DEFAULT 1,FOREIGN KEY(run_id) REFERENCES mail_reviews(id) ON DELETE CASCADE);
    CREATE TABLE IF NOT EXISTS mail_review_delivery_alias(run_id TEXT PRIMARY KEY,job_id TEXT NOT NULL,FOREIGN KEY(run_id) REFERENCES mail_reviews(id) ON DELETE CASCADE);
    CREATE TABLE IF NOT EXISTS mail_review_scope_delivery(scope_key TEXT PRIMARY KEY,job_id TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS mail_review_result_pending(run_id TEXT PRIMARY KEY,FOREIGN KEY(run_id) REFERENCES mail_reviews(id) ON DELETE CASCADE);
    CREATE TABLE IF NOT EXISTS mail_review_replays(run_id TEXT NOT NULL,request_id TEXT NOT NULL,job_id TEXT NOT NULL,PRIMARY KEY(run_id,request_id),FOREIGN KEY(run_id) REFERENCES mail_reviews(id) ON DELETE CASCADE);").map_err(error)?;
    let mut q = conn
        .prepare("PRAGMA table_info(mail_review_scope_delivery)")
        .map_err(error)?;
    let names = q
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(error)?
        .collect::<Result<std::collections::HashSet<_>, _>>()
        .map_err(error)?;
    drop(q);
    for name in [
        "result_version",
        "summary_text",
        "detail_text",
        "last_replay_job",
    ] {
        if !names.contains(name) {
            conn.execute_batch(&format!(
                "ALTER TABLE mail_review_scope_delivery ADD COLUMN {name} TEXT"
            ))
            .map_err(error)?;
        }
    }
    // Old safe notices and review renderers were explicitly Chinese. Never tag raw event text.
    conn.execute("UPDATE jobs SET data=json_set(data,'$.output_language','zh') WHERE json_extract(data,'$.kind') IN ('mail_notice','mail_review') AND COALESCE(json_extract(data,'$.output_language'),'')=''",[]).map_err(error)?;
    // Preserve receipts created before language became part of the scope key.
    let runs: Vec<ReviewRun> = list_json(conn, "SELECT data FROM mail_reviews")?;
    for run in runs.into_iter().filter(|run| run.output_language == "zh") {
        let mut uids = review_reuse::members(conn, &run.id)?;
        uids.sort_unstable();
        uids.dedup();
        let folder = if run.mailbox.eq_ignore_ascii_case("INBOX") {
            "INBOX"
        } else {
            &run.mailbox
        };
        let legacy = token_hash(&encode(&(
            &run.account,
            folder,
            run.uid_validity,
            &run.from,
            &run.through,
            &uids,
        ))?);
        let scope = review_reuse::scope_key(&run, &uids);
        conn.execute("INSERT OR IGNORE INTO mail_review_scope_delivery(scope_key,job_id,result_version,summary_text,detail_text,last_replay_job) SELECT ?1,job_id,result_version,summary_text,detail_text,last_replay_job FROM mail_review_scope_delivery WHERE scope_key=?2",params![scope,legacy]).map_err(error)?;
    }
    Ok(())
}
fn excerpt(value: &str, limit: usize) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(limit)
        .collect()
}
pub(super) fn summary(
    run: &ReviewRun,
    items: &[(u32, MailMessage, Analysis)],
    failed: usize,
) -> (String, String) {
    let actions = items
        .iter()
        .filter(|(_, _, a)| a.category == "action")
        .count();
    let important = items
        .iter()
        .filter(|(_, _, a)| a.category == "important")
        .count();
    let limited = items
        .iter()
        .filter(|(_, _, a)| a.basis == "headers")
        .count();
    let intro=format!("本次邮件回顾：{}，{}至{}。已分析{}封，失败{}封。其中{}封包含行动相关内容，{}封重要通知，{}封仅依据标题和发件人。以下是历史邮件记录，不表示事项目前仍未处理，旧验证码不应继续使用。",excerpt(&run.source_name,80),run.from,run.through,items.len(),failed,actions,important,limited);
    let mut details = Vec::new();
    for (uid, mail, analysis) in items
        .iter()
        .filter(|(_, _, a)| a.category != "low")
        .take(20)
    {
        let basis = if analysis.basis == "headers" {
            "仅依据标题和发件人，需核对原邮件"
        } else {
            "依据邮件片段"
        };
        let deadline = if analysis.basis == "headers" {
            String::new()
        } else {
            analysis
                .deadline
                .as_ref()
                .map(|d| format!("；原邮件截止提示：{}", excerpt(d, 120)))
                .unwrap_or_default()
        };
        details.push(format!(
            "历史记录《{}》，发件人 {}：{}。{}{}。依据：{}。来源 UID {}。",
            excerpt(&mail.subject, 100),
            excerpt(&mail.from, 80),
            excerpt(&analysis.summary, 220),
            basis,
            deadline,
            excerpt(&analysis.evidence, 180),
            uid
        ));
    }
    let full = format!("{}\n\n{}", intro, details.join("\n\n"));
    // Audit detail stays verbatim; only newly generated speech uses conversational wording.
    let useful: Vec<_> = items
        .iter()
        .filter(|(_, mail, analysis)| {
            !crate::domain::mail_policy::is_promotion(analysis, Some(mail))
                && !crate::domain::mail_policy::is_verification_mail(analysis, Some(mail))
        })
        .collect();
    let english = run.output_language == "en";
    let mut spoken = if english {
        format!(
            "Reviewed {} historical emails from {} to {}.",
            useful.len(),
            run.from,
            run.through
        )
    } else {
        format!(
            "回顾了{}至{}的{}封邮件。",
            run.from,
            run.through,
            useful.len()
        )
    };
    if failed > 0 {
        spoken.push_str(&if english {
            format!(" Another {failed} could not be analyzed.")
        } else {
            format!("其中另有{failed}封暂未能分析。")
        });
    }
    if actions > 0 {
        spoken.push_str(if english {
            " These historical requests may already have been handled."
        } else {
            "以下请求来自历史邮件，不代表现在仍待处理。"
        });
    }
    let candidates: Vec<_> = useful
        .into_iter()
        .filter(|(_, _, a)| a.category != "low")
        .collect();
    let mut omitted = candidates.len() > 3;
    for (_, mail, analysis) in candidates.into_iter().take(3) {
        let line = crate::domain::spoken::historical_review_line_in(
            &run.output_language,
            &excerpt(
                analysis
                    .presentation
                    .as_ref()
                    .map(|p| p.sender.as_str())
                    .unwrap_or(&mail.from),
                80,
            ),
            &analysis.summary,
            analysis.basis == "headers",
            &mail.date,
        );
        if spoken.chars().count() + line.chars().count() + 100 > if english { 1200 } else { 540 } {
            omitted = true;
            break;
        }
        spoken.push('\n');
        spoken.push_str(&line);
    }
    if omitted || items.len() > 20 {
        spoken.push_str(if english {
            " See the review for the remaining items."
        } else {
            "其余事项请查看本次回顾结果。"
        });
    }
    (spoken, full)
}
impl Database {
    // The terminal run state and one stable queue receipt commit together.
    // Retries update the same message's detail, never replace speech that may already have played.
    pub async fn finalize_review(
        &self,
        mut run: ReviewRun,
        sensitivity: String,
    ) -> Result<(), String> {
        self.call(move|c|{
            let tx=c.transaction().map_err(error)?;
            let raw:String=tx.query_row("SELECT data FROM mail_reviews WHERE id=?1",[&run.id],|r|r.get(0)).map_err(error)?;
            let current:ReviewRun=decode(raw)?;
            if current.attempt!=run.attempt{return Ok(());}
            if current.state=="cancelled"{run.state="cancelled".into();}
            let mut q=tx.prepare("SELECT l.uid,l.analysis_state,l.analysis_json,COALESCE(l.header_json,l.message_json) FROM mail_review_members m JOIN mail_review_localized l ON l.key=m.key AND l.run_id=m.run_id WHERE m.run_id=?1 ORDER BY l.uid DESC").map_err(error)?;
            let rows=q.query_map([&run.id],|r|Ok((r.get::<_,u32>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?,r.get::<_,Option<String>>(3)?))).map_err(error)?.collect::<Result<Vec<_>,_>>().map_err(error)?;drop(q);
            let completed=rows.iter().filter(|(_,s,_,_)|matches!(s.as_str(),"done"|"expired")).count();
            let failed=rows.iter().filter(|(_,s,_,_)|s=="failed").count();
            run.total=rows.len();run.completed=completed;run.failed=failed;run.updated_at=now_ms();
            if run.state!="cancelled" {
                if completed+failed<run.total{run.state="interrupted".into();run.error.get_or_insert("仍有未完成邮件，请稍后重试；已完成结果保留".into());}
                else if completed==0{run.state="failed".into();run.error.get_or_insert("没有成功的邮件分析，未生成汇总".into());}
                else{run.state=if failed>0{"partial"}else{"completed"}.into();if failed==0{run.error=None;}}
            }
            if matches!(run.state.as_str(),"completed"|"partial"){
                let mut items=Vec::new();
                for (uid,state,analysis,mail) in rows {if state=="done" {if let (Some(a),Some(m))=(analysis,mail){items.push((uid,decode::<MailMessage>(m)?,decode::<Analysis>(a)?));}}}
                if items.iter().any(|(_,mail,analysis)|!crate::domain::mail_policy::is_promotion(analysis,Some(mail)) && !crate::domain::mail_policy::is_verification_mail(analysis,Some(mail))){
                    let (spoken,full)=summary(&run,&items,failed);
                    let result_version=token_hash(&encode(&(items.iter().map(|(uid,m,a)|(uid,&m.subject,&m.from,a)).collect::<Vec<_>>(),failed))?);
                    let latest_spoken=spoken.clone();let latest_detail=full.clone();
                    let uids=review_reuse::members(&tx,&run.id)?;
                    let scope=review_reuse::scope_key(&run,&uids);
                    let own=review_reuse::delivery(&tx,&run.id)?;
                    let mut existing=own.clone().or(tx.query_row("SELECT job_id FROM mail_review_scope_delivery WHERE scope_key=?1",[&scope],|r|r.get(0)).optional().map_err(error)?);
                    if existing.is_none(){for candidate in review_reuse::matching(&tx,&run,&uids)?{if let Some(id)=review_reuse::delivery(&tx,&candidate.id)?{existing=Some(id);break;}}}
                    if let Some(id)=&existing{
                        tx.execute("INSERT OR IGNORE INTO mail_review_scope_delivery(scope_key,job_id) VALUES(?1,?2)",params![scope,id]).map_err(error)?;
                        if own.is_none(){tx.execute("INSERT OR IGNORE INTO mail_review_delivery_alias(run_id,job_id) VALUES(?1,?2)",params![run.id,id]).map_err(error)?;}
                    }
                    if let Some(id)=existing {
                        if let Ok(mut job)=job_from(&tx,&id){
                            if matches!(job.status.as_str(),"queued"|"pending_summary") && (job.text.is_empty() || crate::domain::spoken::validate_length(&job.text,&run.output_language,3).is_err()) {
                                job.text=spoken.clone();job.output_language=run.output_language.clone();job.status="queued".into();job.error=None;job.wait_reason=None;job.updated_at=now_ms();write_job(&tx,&job)?;
                            }
                            let detail=format!("本条语音保留首次汇总版本，不会自动重复播报。以下为最新回顾结果：\n\n{full}");
                            if job.original_text!=full && job.original_text!=detail{job.original_text=detail;job.updated_at=now_ms();write_job(&tx,&job)?;tx.execute("UPDATE mail_review_delivery SET revision=revision+1 WHERE run_id=?1",[&run.id]).map_err(error)?;}
                        }
                        // A cleared/expired queue entry is never recreated by a late completion.
                    }else{
                        let now=now_ms();let id=uuid::Uuid::new_v4().to_string();
                        let job=Job { replay_of:None,playback_run_id:String::new(),playback_history:Default::default(), content:Default::default(), speech:Default::default(), summary_retry: Default::default(), mail_presentations:Vec::new(), output_language: run.output_language.clone(),summary_event_ids:Vec::new(),summary_mode:Some("ai".into()),delivery_mode:None,archived:false,deleted:false,id:id.clone(),source_id:"local-ui".into(),source_name:run.source_name.clone(),kind:"mail_review".into(),title:"本次邮件回顾".into(),text:spoken,original_text:full,event_ids:Vec::new(),status:"queued".into(),wait_reason:None,error:None,priority:"normal".into(),sensitivity,created_at:now,updated_at:now,ready_at:now,merge_until:now,expires_at:None,handled:false};
                        write_job(&tx,&job)?;tx.execute("INSERT INTO mail_review_delivery(run_id,job_id) VALUES(?1,?2)",params![run.id,id]).map_err(error)?;
                        tx.execute("INSERT OR IGNORE INTO mail_review_scope_delivery(scope_key,job_id) VALUES(?1,?2)",params![scope,id]).map_err(error)?;
                    }
                    tx.execute("UPDATE mail_review_scope_delivery SET result_version=?2,summary_text=?3,detail_text=?4 WHERE scope_key=?1",params![scope,result_version,latest_spoken,latest_detail]).map_err(error)?;
                    if let Some(job)=review_reuse::delivery(&tx,&run.id)?{operations::review_delivery_links(&tx,&run.id,&job)?;}
                }else{run.state="failed".into();run.error=Some("分析结果已清理，未生成空汇总；请重新检查范围".into());}
            }
            if run.state!="interrupted"{tx.execute("DELETE FROM mail_review_result_pending WHERE run_id=?1",[&run.id]).map_err(error)?;}
            tx.execute("UPDATE mail_reviews SET data=?2 WHERE id=?1",params![run.id,encode(&run)?]).map_err(error)?;tx.commit().map_err(error)
        }).await
    }
    pub async fn review_delivery(&self, id: &str) -> Result<Option<String>, String> {
        let id = id.to_owned();
        self.call(move |c| review_reuse::delivery(c, &id)).await
    }
    pub async fn review_limited_count(&self, id: &str) -> Result<usize, String> {
        let id = id.to_owned();
        self.call(move|c|c.query_row("SELECT COUNT(*) FROM mail_review_members m JOIN mail_review_localized l ON l.key=m.key AND l.run_id=m.run_id WHERE m.run_id=?1 AND l.analysis_state='done' AND json_extract(l.analysis_json,'$.basis')='headers'",[id],|r|r.get(0)).map_err(error)).await
    }
}

impl Database {
    pub async fn request_review_delivery(&self, id: &str) -> Result<(), String> {
        let id = id.to_owned();
        self.call(move |c| {
            c.execute(
                "INSERT OR IGNORE INTO mail_review_result_pending(run_id) VALUES(?1)",
                [id],
            )
            .map(|_| ())
            .map_err(error)
        })
        .await
    }
    pub async fn recover_review_deliveries(&self) -> Result<(), String> {
        let ids: Vec<String> = self
            .call(|c| {
                let mut q = c
                    .prepare("SELECT run_id FROM mail_review_result_pending")
                    .map_err(error)?;
                let rows = q.query_map([], |r| r.get(0)).map_err(error)?;
                rows.collect::<Result<_, _>>().map_err(error)
            })
            .await?;
        for id in ids {
            if self.review_can_summarize(&id).await? {
                let run = self.review(&id).await?;
                if let Ok(source) = self.source(&run.source_id).await {
                    self.finalize_review(run, source.sensitivity).await?;
                }
            }
        }
        Ok(())
    }
    pub async fn review_delivery_view(&self, id: &str) -> Result<Option<(String, String)>, String> {
        let id = id.to_owned();
        self.call(move|c|{
        let raw:String=c.query_row("SELECT data FROM mail_reviews WHERE id=?1",[&id],|r|r.get(0)).map_err(error)?;let run:ReviewRun=decode(raw)?;let scope=review_reuse::scope_key(&run,&review_reuse::members(c,&id)?);
        let original:Option<String>=c.query_row("SELECT job_id FROM mail_review_scope_delivery WHERE scope_key=?1",[&scope],|r|r.get(0)).optional().map_err(error)?;
        let latest:Option<String>=c.query_row("SELECT COALESCE(last_replay_job,job_id) FROM mail_review_scope_delivery WHERE scope_key=?1",[scope],|r|r.get(0)).optional().map_err(error)?;
        let job=latest.or(review_reuse::delivery(c,&id)?);
        if let Some(id)=job {let status=match job_from(c,&id){Ok(job)=>match mail_visibility::project(c,job)?{Some(job)=>job.status,None=>"filtered".into()},Err(_)=>"cleared".into()};Ok(Some((original.unwrap_or(id),status)))}else{Ok(None)}
    }).await
    }
    // Review replay uses the same canonical history and hidden executor as other replays.
    pub async fn replay_review_summary(
        &self,
        id: &str,
        request_id: &str,
    ) -> Result<String, String> {
        uuid::Uuid::parse_str(request_id).map_err(|_| "重播请求标识无效")?;
        let run_id = id.to_owned();
        let request = request_id.to_owned();
        let existing = self
            .call({
                let id = run_id.clone();
                let request = request.clone();
                move |c| {
                    c.query_row(
                        "SELECT job_id FROM mail_review_replays WHERE run_id=?1 AND request_id=?2",
                        params![id, request],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()
                    .map_err(error)
                }
            })
            .await?;
        if let Some(id) = existing {
            let job = self.job(&id).await?;
            if job.deleted {
                return Err("该次重播已删除".into());
            }
            if let Some(operation) = crate::app::context::operation_id() {
                self.link_operation(&operation, "job", &id, "result")
                    .await?;
                if !job.playback_run_id.is_empty() {
                    self.link_operation(&operation, "playback_run", &job.playback_run_id, "result")
                        .await?;
                }
            }
            return Ok(id);
        }
        let (origin, scope) = self
            .call({
                let id = run_id.clone();
                move |c| {
                    let run: ReviewRun = decode(
                        c.query_row("SELECT data FROM mail_reviews WHERE id=?1", [&id], |r| {
                            r.get(0)
                        })
                        .map_err(error)?,
                    )?;
                    let scope = review_reuse::scope_key(&run, &review_reuse::members(c, &id)?);
                    let original: String = c
                        .query_row(
                            "SELECT job_id FROM mail_review_scope_delivery WHERE scope_key=?1",
                            [&scope],
                            |r| r.get(0),
                        )
                        .map_err(|_| "汇总尚未就绪")?;
                    Ok((original, scope))
                }
            })
            .await?;
        let job = self.enqueue_replay(&origin).await?;
        let result = job.id.clone();
        self.call(move |c| {
            c.execute(
                "INSERT OR IGNORE INTO mail_review_replays VALUES(?1,?2,?3)",
                params![run_id, request, job.id],
            )
            .map_err(error)?;
            c.execute(
                "UPDATE mail_review_scope_delivery SET last_replay_job=?2 WHERE scope_key=?1",
                params![scope, job.id],
            )
            .map_err(error)?;
            Ok(())
        })
        .await?;
        Ok(result)
    }
}

#[cfg(test)]
#[path = "db_review_delivery/tests.rs"]
mod tests;
