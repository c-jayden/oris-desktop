// Keep the current audition visible even when it is waiting for identity or quiet time.
import { api } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { reasonLabel, statusLabel } from "@/lib/presentation"
import { Button } from "@/components/ui/button"
import { Badge } from "@/components/ui/badge"
export function SampleStatus() {
  const { snapshot, perform, pending } = useWorkspace()
  const id = snapshot.onboarding?.sample_job_id
  const job = snapshot.jobs.find((item) => item.id === id)
  if (!job)
    return snapshot.onboarding?.sample_completed ? (
      <p className="form-hint mt-4">已完成试听。</p>
    ) : null
  const busy = pending.has(`sample:${job.id}`)
  const play = () => {
    void perform(`sample:${job.id}`, () => api.job(job.id, "play"))
  }
  const ended = ["completed", "cancelled", "skipped", "expired"].includes(
    job.status
  )
  return (
    <div className="sample-status" aria-label="当前试听状态">
      <div className="flex flex-wrap items-center gap-2">
        <strong className="text-sm">这次试听</strong>
        <Badge variant={job.error ? "destructive" : "secondary"}>
          {statusLabel(job.status)}
        </Badge>
      </div>
      <p className="form-hint" role="status">
        {job.error ||
          (job.wait_reason
            ? reasonLabel(job.wait_reason)
            : ({completed:"试听已结束。",skipped:"试听已跳过。",cancelled:"试听已取消。",expired:"试听已过期。",playing:"正在播放试听。",synthesizing:"正在准备试听。",interrupted:"试听已中断。"} as Record<string,string>)[job.status] || "已加入队列，等待播放。")}
      </p>
      {!ended && (
        <div className="flex flex-wrap gap-2">
          {job.status === "failed" ? (
            <Button
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={() =>
                void perform(`sample:${job.id}`, () => api.job(job.id, "retry"))
              }
            >
              重试试听
            </Button>
          ) : (
            <Button
              size="sm"
              variant="outline"
              disabled={
                busy ||
                snapshot.presence.locked ||
                ["playing", "synthesizing", "pending_summary"].includes(
                  job.status
                )
              }
              onClick={play}
            >
              现在播放
            </Button>
          )}
          <Button
            size="sm"
            variant="outline"
            disabled={busy}
            onClick={() =>
              void perform(`sample:${job.id}`, () => api.job(job.id, "skip"))
            }
          >
            结束试听
          </Button>
        </div>
      )}
    </div>
  )
}
