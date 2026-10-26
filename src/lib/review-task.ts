// Choose the review task shown by the UI and distinguish a draft from a started attempt.
import { t } from "@/lib/i18n"
import type { MailReviewRun } from "./api"
export function hasStartedReview(run: MailReviewRun) {
  if (run.analysis_started !== undefined) return run.analysis_started
  if (
    run.attempt ||
    run.summary_job ||
    ["queued", "running", "interrupted"].includes(run.state)
  )
    return true
  return (
    ["completed", "partial", "failed", "cancelled"].includes(run.state) &&
    Boolean(run.model || run.completed || run.failed)
  )
}
export function visibleReviewTask(runs: MailReviewRun[]) {
  return [...runs].filter(hasStartedReview).sort((a, b) => {
    const active = (run: MailReviewRun) =>
      Number(["queued", "running"].includes(run.state))
    return (
      active(b) - active(a) ||
      (b.updated_at ?? b.created_at) - (a.updated_at ?? a.created_at) ||
      b.id.localeCompare(a.id)
    )
  })[0]
}
export function reviewTaskLabel(run: MailReviewRun) {
  if (run.state === "ready" && hasStartedReview(run))
    return run.failed > 0 ? t("待重试") : t("已有分析记录")
  if (["queued", "running"].includes(run.state))
    return `${run.state === "queued" ? t("排队中") : t("分析中")} ${run.completed + run.failed}/${run.total}`
  const partial = run.failed > 0 ? t("部分完成 · ") : ""
  if (run.summary_status === "completed") return t("{0}已播报", [partial])
  if (run.summary_status === "playing") return t("{0}播报中", [partial])
  if (
    ["queued", "synthesizing", "paused", "pending_summary"].includes(
      run.summary_status ?? ""
    )
  )
    return t("{0}已加入待播", [partial])
  if (run.summary_status)
    return (
      {
        failed: t("播报失败"),
        cancelled: t("汇总已取消"),
        skipped: t("汇总已跳过"),
        expired: t("汇总已过期"),
        cleared: t("汇总已清理"),
        filtered: t("无需播报"),
      }[run.summary_status] ?? t("已有汇总")
    )
  return (
    {
      completed: t("结果就绪"),
      partial: t("部分失败"),
      failed: t("分析失败"),
      cancelled: t("已取消"),
      interrupted: t("已中断"),
      ready: t("待分析"),
    }[run.state] ?? run.state
  )
}
