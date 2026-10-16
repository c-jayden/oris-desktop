import type { MailReviewRun } from "./api"
export function hasStartedReview(run: MailReviewRun) {
  if (run.analysis_started !== undefined) return run.analysis_started
  if (run.attempt || run.summary_job || ["queued", "running", "interrupted"].includes(run.state)) return true
  return ["completed", "partial", "failed", "cancelled"].includes(run.state) && Boolean(run.model || run.completed || run.failed)
}
export function visibleReviewTask(runs:MailReviewRun[]) {
  return [...runs].filter(hasStartedReview).sort((a,b)=>{
    const active=(run:MailReviewRun)=>Number(["queued","running"].includes(run.state))
    return active(b)-active(a) || (b.updated_at??b.created_at)-(a.updated_at??a.created_at) || b.id.localeCompare(a.id)
  })[0]
}
export function reviewTaskLabel(run:MailReviewRun) {
  if(run.state==="ready" && hasStartedReview(run))return run.failed>0?"待重试":"已有分析记录"
  if(["queued","running"].includes(run.state))return `${run.state==="queued"?"排队中":"分析中"} ${run.completed+run.failed}/${run.total}`
  const partial=run.failed>0?"部分完成 · ":""
  if(run.summary_status==="completed")return `${partial}已播报`
  if(run.summary_status==="playing")return `${partial}播报中`
  if(["queued","synthesizing","paused","pending_summary"].includes(run.summary_status??""))return `${partial}已加入待播`
  if(run.summary_status)return ({failed:"播报失败",cancelled:"汇总已取消",skipped:"汇总已跳过",expired:"汇总已过期",cleared:"汇总已清理",filtered:"无需播报"}[run.summary_status]??"已有汇总")
  return ({completed:"结果就绪",partial:"部分失败",failed:"分析失败",cancelled:"已取消",interrupted:"已中断",ready:"待分析"}[run.state]??run.state)
}
