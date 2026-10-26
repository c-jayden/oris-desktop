// Show one review attempt and its available playback actions in the detail sheet.
import { Button } from "@/components/ui/button"
import {
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet"
import { api, type MailReviewRun } from "@/lib/api"
import { systemText, t } from "@/lib/i18n"
import { calendarDate } from "@/lib/mail-presentation"
import { errorText, fullTime } from "@/lib/presentation"
import { hasStartedReview, reviewTaskLabel } from "@/lib/review-task"
import { useLanguage } from "@/lib/use-language"
import { useRef, useState } from "react"
import { BusyButton, ChoiceField } from "./form-controls"

import { ReviewResults } from "./mail-review-results"

export function ReviewDetails({
  initial,
  runs,
  onViewSummary,
  onRefresh,
  onCloseAutoFocus,
}: {
  onCloseAutoFocus: (event: Event) => void
  initial: MailReviewRun
  runs: MailReviewRun[]
  onViewSummary?: (id: string) => void
  onRefresh: () => Promise<void>
}) {
  useLanguage()

  const [selected, setSelected] = useState(initial.id),
    [busy, setBusy] = useState(false),
    [error, setError] = useState("")
  const request = useRef<string | null>(null),
    sending = useRef(false)
  const visible = runs.filter(hasStartedReview)
  const choices = visible.some(
    (run) =>
      run.id === initial.id ||
      Boolean(run.scope_id && run.scope_id === initial.scope_id)
  )
    ? visible
    : hasStartedReview(initial)
      ? [initial, ...visible]
      : visible
  const active =
    choices.find((run) => run.id === selected) ?? choices[0] ?? initial
  return (
    <SheetContent
      className="info-sheet info-sheet-wide"
      onCloseAutoFocus={onCloseAutoFocus}
    >
      <SheetHeader>
        <SheetTitle>{t("历史邮件")}</SheetTitle>
        <SheetDescription>
          {t("查看已保存的回顾结果，不会重新分析。")}
        </SheetDescription>
      </SheetHeader>
      <div className="info-sheet-body">
        <ChoiceField
          wrapOptions
          label={t("回顾记录")}
          value={active.id}
          onChange={(value) => {
            setSelected(value)
            setError("")
            request.current = null
          }}
          options={choices.map((run) => ({
            value: run.id,
            label: t("{0} · {1}—{2} · {3} 封 · {4}", [
              run.source_name,
              calendarDate(run.from),
              calendarDate(run.through),
              run.total,
              fullTime(run.created_at),
            ]),
          }))}
        />
        <div className="mt-4 flex flex-wrap items-center justify-between gap-2">
          <p className="text-sm">
            {reviewTaskLabel(active)}{" "}
            {t("· 已处理 {0}/{1} 封", [active.completed, active.total])}
            {active.failed ? t(" · {0} 封失败", [active.failed]) : ""}
          </p>
          <div className="flex gap-2">
            {active.summary_job &&
              !["cleared", "filtered"].includes(active.summary_status ?? "") &&
              onViewSummary && (
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => onViewSummary(active.summary_job!)}
                >
                  {t("查看汇总消息")}
                </Button>
              )}
            {active.summary_status === "completed" && (
              <BusyButton
                size="sm"
                variant="outline"
                busy={busy}
                onClick={async () => {
                  if (sending.current) return
                  sending.current = true
                  setBusy(true)
                  setError("")
                  request.current ??= crypto.randomUUID()
                  try {
                    await api.replayMailReviewSummary(
                      active.id,
                      request.current
                    )
                    request.current = null
                    await onRefresh()
                  } catch (e) {
                    setError(errorText(e))
                  } finally {
                    sending.current = false
                    setBusy(false)
                  }
                }}
              >
                {t("再次播报")}
              </BusyButton>
            )}
          </div>
        </div>
        {Boolean(active.header_only) && (
          <p className="form-hint mt-2">
            {t("{0} 封仅依据标题和发件人。", [active.header_only])}
          </p>
        )}
        {["running", "queued"].includes(active.state) && (
          <progress
            className="mail-review-progress mt-3 w-full"
            aria-label={t("详情分析进度")}
            max={Math.max(1, active.total)}
            value={active.completed + active.failed}
          />
        )}
        {active.summary_status === "completed" && (
          <p className="form-hint mt-2">
            {t("再次播报会使用已有结果，加入队列并遵守当前播报规则。")}
          </p>
        )}
        {!active.summary_job && active.can_summarize && (
          <p className="form-hint mt-2">
            {t("尚无汇总；在“历史邮件”中检查相同范围即可复用结果并补齐。")}
          </p>
        )}
        {(error || active.error) && (
          <p role="alert" className="review-action-error mt-3">
            {systemText(error || active.error)}
          </p>
        )}
        <ReviewResults key={active.id} run={active} />
      </div>
    </SheetContent>
  )
}
