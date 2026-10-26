// Keep run ordering and status labels consistent between recent runs and history.
import type { AutomationRun } from "./api"
export const sortRuns = (runs: AutomationRun[]) =>
  [...runs].sort(
    (a, b) =>
      b.started_at - a.started_at || (a.id < b.id ? 1 : a.id > b.id ? -1 : 0)
  )

export function runStatus(run: AutomationRun): {
  label: string
  variant: "secondary" | "outline" | "destructive"
  description?: string
} {
  if (run.state === "accepted")
    return {
      label: "等待执行",
      variant: "secondary",
      description: "任务已保存，等待执行。",
    }
  if (run.state === "outcome_unknown")
    return {
      label: "结果未知",
      variant: "secondary",
      description: "执行已开始，但未能确认外部结果。请先核对结果，勿重复运行。",
    }
  if (run.state === "cancelled") return { label: "已取消", variant: "outline" }
  if (run.state === "running" || (!run.state && run.finished_at === null))
    return { label: "运行中", variant: "secondary" }
  return run.success
    ? { label: "完成", variant: "outline" }
    : { label: "失败", variant: "destructive" }
}
