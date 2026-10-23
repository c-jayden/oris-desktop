import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Keep the current audition visible even when it is waiting for identity or quiet time.
import { api } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { reasonLabel, statusLabel } from "@/lib/presentation"
import { Button } from "@/components/ui/button"
import { Badge } from "@/components/ui/badge"
export function SampleStatus() {
  useLanguage()

  const { snapshot, perform, pending } = useWorkspace()
  const id = snapshot.onboarding?.sample_job_id
  const job = snapshot.jobs.find((item) => item.id === id)
  if (!job)
    return snapshot.onboarding?.sample_completed ? (
      <p className="form-hint mt-4">{t("已完成试听。")}</p>
    ) : null
  const busy = pending.has(`sample:${job.id}`)
  const play = () => {
    void perform(`sample:${job.id}`, () => api.job(job.id, "play"))
  }
  const ended = ["completed", "cancelled", "skipped", "expired"].includes(
    job.status
  )
  return (
    <div className="sample-status" aria-label={t("当前试听状态")}>
      <div className="flex flex-wrap items-center gap-2">
        <strong className="text-sm">{t("这次试听")}</strong>
        <Badge variant={job.error ? "destructive" : "secondary"}>
          {statusLabel(job.status)}
        </Badge>
      </div>
      <p className="form-hint" role="status">
        {systemText(job.error) ||
          (job.wait_reason
            ? reasonLabel(job.wait_reason)
            : (
                {
                  completed: t("试听已结束。"),
                  skipped: t("试听已跳过。"),
                  cancelled: t("试听已取消。"),
                  expired: t("试听已过期。"),
                  playing: t("正在播放试听。"),
                  synthesizing: t("正在准备试听。"),
                  interrupted: t("试听已中断。"),
                } as Record<string, string>
              )[job.status] || t("已加入队列，等待播放。"))}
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
              {t("重试试听")}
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
              {t("现在播放")}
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
            {t("结束试听")}
          </Button>
        </div>
      )}
    </div>
  )
}
