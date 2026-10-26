// Manage the review draft and actions for planning, starting and reusing a historical mail review.
import { Button } from "@/components/ui/button"
import {
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import { api, type MailReviewRun, type Source } from "@/lib/api"
import { systemText, t } from "@/lib/i18n"
import { errorText } from "@/lib/presentation"
import { hasStartedReview, reviewTaskLabel } from "@/lib/review-task"
import { summaryReadiness } from "@/lib/summary-readiness"
import { useLanguage } from "@/lib/use-language"
import { useWorkspace } from "@/lib/workspace"
import { addDays, differenceInCalendarDays, parseISO } from "date-fns"
import { ArrowRight, RotateCw } from "lucide-react"
import { useEffect, useRef, useState } from "react"
import { AnalysisConfigPopover } from "./analysis-config-popover"
import { BusyButton, ChoiceField } from "./form-controls"
import { ReviewDateField } from "./review-date-field"

const dateValue = (date: Date) =>
  `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`
const startDate = (days: number) => {
  const date = new Date()
  date.setDate(date.getDate() - days + 1)
  return dateValue(date)
}
export interface ReviewDraft {
  planned?: MailReviewRun | null
  source: string
  preset: string
  from: string
  through: string
  selected: string
}
export function ReviewContent({
  sources,
  resume,
  runs,
  onConfigure,
  onDraftChange,
  onStarted,
  onChecked,
  onDetails,
  onCloseAutoFocus,
}: {
  sources: Source[]
  resume?: ReviewDraft
  runs: MailReviewRun[]
  onConfigure: (draft: ReviewDraft) => void
  onDraftChange: (draft: ReviewDraft) => void
  onStarted: () => void
  onChecked: (run: MailReviewRun) => void
  onDetails: (run: MailReviewRun) => void
  onCloseAutoFocus: (event: Event) => void
}) {
  useLanguage()

  const { snapshot } = useWorkspace(),
    readiness = summaryReadiness(snapshot)
  const closeRef = useRef<HTMLButtonElement>(null)
  const [source, setSource] = useState(resume?.source ?? sources[0]?.id ?? "")
  const [preset, setPreset] = useState(resume?.preset ?? "7")
  const [from, setFrom] = useState(resume?.from ?? startDate(7)),
    [through, setThrough] = useState(resume?.through ?? dateValue(new Date()))
  const [selected, setSelected] = useState(resume?.selected ?? "")
  const [planned, setPlanned] = useState<MailReviewRun | null>(
      resume?.planned ?? null
    ),
    [reused, setReused] = useState(false)
  const [busy, setBusy] = useState(false),
    [error, setError] = useState("")
  const alive = useRef(false)
  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
    }
  }, [])
  useEffect(
    () => onDraftChange({ source, preset, from, through, selected, planned }),
    [source, preset, from, through, selected, planned, onDraftChange]
  )
  const candidate = runs.find((run) => run.id === selected) ?? planned
  const active =
    candidate?.source_id === source &&
    candidate.from === from &&
    candidate.through === through
      ? candidate
      : undefined
  const complete = Boolean(
    active && active.failed === 0 && active.completed === active.total
  )
  const running = Boolean(
    active && ["running", "queued"].includes(active.state)
  )
  const invalidate = () => {
    setSelected("")
    setPlanned(null)
    setReused(false)
    setError("")
  }
  const act = async (task: () => Promise<void>) => {
    if (busy) return
    setBusy(true)
    setError("")
    try {
      await task()
    } catch (e) {
      if (alive.current) setError(errorText(e))
    } finally {
      if (alive.current) setBusy(false)
    }
  }
  const check = () =>
    act(async () => {
      const result = await api.planMailReview(source, from, through)
      if (alive.current) {
        setSelected(result.id)
        setPlanned(result)
        setReused(Boolean(result.reused))
        onChecked(result)
      }
    })
  const today = parseISO(dateValue(new Date())),
    endLimit = addDays(parseISO(from), 365)
  return (
    <DialogContent
      onCloseAutoFocus={onCloseAutoFocus}
      className="flex max-h-[calc(100dvh-32px)] flex-col sm:max-w-lg"
    >
      <DialogHeader>
        <DialogTitle>{t("历史邮件")}</DialogTitle>
        <DialogDescription>
          {t("选择范围，检查新邮件或复用已有结果。")}
        </DialogDescription>
      </DialogHeader>
      <div className="min-h-0 overflow-y-auto px-1">
        <FieldGroup>
          <ChoiceField
            wrapOptions
            label={t("邮箱")}
            value={source}
            onChange={(value) => {
              invalidate()
              setSource(value)
            }}
            options={sources.map((s) => ({ value: s.id, label: s.name }))}
          />
          <Field>
            <FieldLabel>{t("日期范围")}</FieldLabel>
            <ToggleGroup
              type="single"
              variant="outline"
              value={preset}
              onValueChange={(value) => {
                if (!value) return
                invalidate()
                setPreset(value)
                if (value !== "custom") {
                  setFrom(startDate(Number(value)))
                  setThrough(dateValue(new Date()))
                }
              }}
              aria-label={t("日期范围")}
            >
              <ToggleGroupItem value="7">{t("近7天")}</ToggleGroupItem>
              <ToggleGroupItem value="30">{t("近30天")}</ToggleGroupItem>
              <ToggleGroupItem value="custom">{t("自定义")}</ToggleGroupItem>
            </ToggleGroup>
          </Field>
          <FieldGroup className="grid grid-cols-2 gap-3">
            <ReviewDateField
              label={t("开始日期")}
              value={from}
              max={today}
              onChange={(value) => {
                invalidate()
                setPreset("custom")
                setFrom(value)
                if (
                  through < value ||
                  differenceInCalendarDays(parseISO(through), parseISO(value)) >
                    365
                )
                  setThrough(value)
              }}
            />
            <ReviewDateField
              label={t("结束日期")}
              value={through}
              min={parseISO(from)}
              max={endLimit < today ? endLimit : today}
              onChange={(value) => {
                invalidate()
                setPreset("custom")
                setThrough(value)
              }}
            />
          </FieldGroup>
        </FieldGroup>
        <p className="form-hint mt-3">
          {t(
            "包含结束当天，最多366天。检查不调用 AI；已有结果会复用并补齐汇总。"
          )}
        </p>
        {active && (
          <div className="mt-5 flex flex-col gap-2" aria-live="polite">
            <p role="status" className="text-sm">
              {reused && complete
                ? t("没有新增邮件，已复用上次结果")
                : active.total === 0
                  ? t("这个范围内没有邮件。")
                  : t("{0} 封邮件 · {1} 封已有结果{2}", [
                      active.total,
                      active.completed,
                      active.failed
                        ? t(" · {0} 封待重试", [active.failed])
                        : "",
                    ])}
            </p>
            <div className="flex flex-wrap items-center gap-2">
              {!complete && hasStartedReview(active) && (
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => onDetails(active)}
                >
                  {t("查看结果")}
                  <ArrowRight data-icon="inline-end" />
                </Button>
              )}
              <Button
                size="sm"
                variant="outline"
                disabled={busy}
                onClick={() => void check()}
              >
                <RotateCw data-icon="inline-start" />
                {t("重新检查")}
              </Button>
            </div>
            {active.summary_job && (
              <p className="form-hint">
                {reviewTaskLabel(active)}
                {t("，不会自动重复播报。")}
              </p>
            )}
            {!complete && !running && (
              <p className="form-hint">
                {t(
                  "待分析邮件的片段会发送给已配置的 AI 服务，成功结果汇总加入待播。"
                )}
              </p>
            )}
          </div>
        )}
        {!sources.length && (
          <p className="form-hint mt-3">{t("请先添加并验证邮箱。")}</p>
        )}
        {(error || active?.error) && (
          <p role="alert" className="review-action-error mt-3">
            {systemText(error || active?.error)}
          </p>
        )}
      </div>
      <DialogFooter className="shrink-0">
        <DialogClose asChild>
          <Button ref={closeRef} variant="outline">
            {t("关闭")}
          </Button>
        </DialogClose>
        {!active ? (
          <BusyButton
            busy={busy}
            disabled={!source}
            onClick={() => void check()}
          >
            {t("检查范围")}
          </BusyButton>
        ) : running ? (
          <Button onClick={() => onDetails(active)}>{t("查看进度")}</Button>
        ) : active.can_summarize && !active.summary_job ? (
          <BusyButton
            busy={busy}
            onClick={() =>
              void act(async () => {
                await api.enqueueMailReviewSummary(active.id)
                onStarted()
              })
            }
          >
            {t("复用结果并加入待播")}
          </BusyButton>
        ) : complete && active.total > 0 && !hasStartedReview(active) ? (
          <BusyButton
            busy={busy}
            onClick={() =>
              void act(async () => {
                const run = await api.reuseMailReviewResults(active.id)
                setPlanned(run)
                onChecked(run)
                onDetails(run)
              })
            }
          >
            {t("复用已有结果")}
          </BusyButton>
        ) : complete ? (
          <Button
            onClick={() => onDetails(active)}
            disabled={active.total === 0 || !hasStartedReview(active)}
          >
            {reused ? t("查看已有结果") : t("查看结果")}
          </Button>
        ) : !readiness.ready ? (
          <AnalysisConfigPopover
            missing={readiness.missing}
            label={t("开始 AI 分析")}
            afterRef={closeRef}
            onConfigure={() =>
              onConfigure({ source, preset, from, through, selected, planned })
            }
          />
        ) : (
          <BusyButton
            busy={busy}
            onClick={() =>
              void act(async () => {
                await api.startMailReview(active.id)
                onStarted()
              })
            }
          >
            {active.failed ? t("重试未完成项") : t("开始 AI 分析")}
          </BusyButton>
        )}
      </DialogFooter>
    </DialogContent>
  )
}
