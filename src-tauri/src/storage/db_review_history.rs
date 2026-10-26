// Expose started review attempts and reuse completed results without treating drafts as history.
use super::*;
use crate::domain::mail_review::ReviewRun;

fn started(c: &Connection, run: &ReviewRun) -> Result<bool, String> {
    let marker: bool = c
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM mail_review_started WHERE run_id=?1)",
            [&run.id],
            |r| r.get(0),
        )
        .map_err(error)?;
    if marker
        || !run.attempt.is_empty()
        || matches!(run.state.as_str(), "queued" | "running" | "interrupted")
    {
        return Ok(true);
    }
    let owned: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM mail_review_members m JOIN mail_review_localized l ON l.key=m.key AND l.run_id=m.run_id WHERE m.run_id=?1 AND (l.summary_owner=?1 OR l.claimed_run=?1))", [&run.id], |r|r.get(0)).map_err(error)?;
    if owned || review_reuse::delivery(c, &run.id)?.is_some() {
        return Ok(true);
    }
    // Older completed attempts predate explicit start markers. A ready draft,
    // even with reusable cached items, is not an analysis attempt.
    Ok(matches!(
        run.state.as_str(),
        "completed" | "partial" | "failed" | "cancelled"
    ) && (!run.model.is_empty() || run.completed > 0 || run.failed > 0))
}
impl Database {
    pub async fn review_started(&self, id: &str) -> Result<bool, String> {
        let id = id.to_owned();
        self.call(move |c| {
            let raw = c
                .query_row("SELECT data FROM mail_reviews WHERE id=?1", [id], |r| {
                    r.get(0)
                })
                .map_err(error)?;
            started(c, &decode(raw)?)
        })
        .await
    }
    pub async fn review_history(&self) -> Result<Vec<ReviewRun>, String> {
        self.call(|c| {
            let mut rows: Vec<ReviewRun> = list_json(c, "SELECT data FROM mail_reviews")?;
            rows.sort_by_key(|run| {
                (
                    std::cmp::Reverse(matches!(run.state.as_str(), "running" | "queued")),
                    std::cmp::Reverse(run.updated_at),
                    std::cmp::Reverse(run.created_at),
                    run.id.clone(),
                )
            });
            let mut scopes = std::collections::HashSet::new();
            let mut visible = Vec::new();
            for run in rows {
                if !started(c, &run)? {
                    continue;
                }
                let scope = review_reuse::scope_key(&run, &review_reuse::members(c, &run.id)?);
                if scopes.insert(scope) {
                    visible.push(run);
                }
                if visible.len() == 50 {
                    break;
                }
            }
            Ok(visible)
        })
        .await
    }
}

impl Database {
    pub async fn reuse_review_results(&self, id: &str) -> Result<ReviewRun, String> {
        let id = id.to_owned();
        self.call(move|c|{
            let tx=c.transaction().map_err(error)?;
            let raw:String=tx.query_row("SELECT data FROM mail_reviews WHERE id=?1",[&id],|r|r.get(0)).map_err(error)?;let mut run:ReviewRun=decode(raw)?;
            if matches!(run.state.as_str(),"running"|"queued"){return Err("分析仍在运行".into());}
            let (total,done):(usize,usize)=tx.query_row("SELECT COUNT(*),COALESCE(SUM(l.analysis_state='done' AND l.analysis_json IS NOT NULL),0) FROM mail_review_members m JOIN mail_review_localized l ON l.key=m.key AND l.run_id=m.run_id WHERE m.run_id=?1",[&id],|r|Ok((r.get(0)?,r.get(1)?))).map_err(error)?;
            if total==0||done!=total{return Err("仍有邮件未分析，请先开始 AI 分析".into());}
            run.state="completed".into();run.total=total;run.completed=done;run.failed=0;run.error=None;run.updated_at=now_ms();
            tx.execute("INSERT OR IGNORE INTO mail_review_started VALUES(?1,?2)",params![id,now_ms()]).map_err(error)?;
            tx.execute("UPDATE mail_reviews SET data=?2 WHERE id=?1",params![id,encode(&run)?]).map_err(error)?;
            tx.commit().map_err(error)?;Ok(run)
        }).await
    }
}
impl Database {
    pub async fn review_scope(&self, id: &str) -> Result<String, String> {
        let id = id.to_owned();
        self.call(move |c| {
            let raw = c
                .query_row("SELECT data FROM mail_reviews WHERE id=?1", [&id], |r| {
                    r.get(0)
                })
                .map_err(error)?;
            let run: ReviewRun = decode(raw)?;
            Ok(review_reuse::scope_key(
                &run,
                &review_reuse::members(c, &id)?,
            ))
        })
        .await
    }
}
