import { MessageText } from "./message-text"
import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { useCallback, useEffect, useRef, useState } from "react"
import { addDays, differenceInCalendarDays, parseISO } from "date-fns"
import { History, X, ArrowLeft, ArrowRight, RotateCw } from "lucide-react"
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import { ReviewDateField } from "./review-date-field"
import {
  visibleReviewTask,
  reviewTaskLabel,
  hasStartedReview,
} from "@/lib/review-task"
import {
  api,
  type Source,
  type MailReviewRun,
  type MailReviewItem,
} from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { errorText, fullTime } from "@/lib/presentation"
import { Button } from "@/components/ui/button"
import { Badge } from "@/components/ui/badge"
import {
  Dialog,
  DialogTrigger,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogDescription,
  DialogFooter,
  DialogClose,
} from "@/components/ui/dialog"
import {
  Sheet,
  SheetContent,
  SheetHeader,
  SheetTitle,
  SheetDescription,
} from "@/components/ui/sheet"
import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "@/components/ui/tooltip"
import { Tabs, TabsList, TabsTrigger, TabsContent } from "@/components/ui/tabs"
import { AnalysisConfigPopover } from "./analysis-config-popover"
import {
  calendarDate,
  mailLocalTime,
  visibleDeadline,
} from "@/lib/mail-presentation"
import { mailBodyDisplay } from "@/lib/mail-body-display"
import { summaryReadiness } from "@/lib/summary-readiness"
import { BusyButton, ChoiceField } from "./form-controls"

const dateValue = (date: Date) =>
  `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`
const startDate = (days: number) => {
  const date = new Date()
  date.setDate(date.getDate() - days + 1)
  return dateValue(date)
}
const categories: Record<string, string> = {
  get action() {
    return t("需处理")
  },
  get important() {
    return t("重要状态")
  },
  get low() {
    return t("其他信息")
  },
}

function ReviewResults({ run }: { run: MailReviewRun }) {
  useLanguage()

  const panelRef = useRef<HTMLElement>(null),
    backRef = useRef<HTMLButtonElement>(null),
    listScroll = useRef(0),
    entryKey = useRef("")
  const inspect = (item: MailReviewItem, section: string) => {
    listScroll.current =
      panelRef.current?.closest(".info-sheet-body")?.scrollTop ?? 0
    entryKey.current = `${item.key}:${section}`
    setOpened(item.key)
    setSection(section)
    if (
      section === "original" &&
      (!item.message ||
        ["expired", "failed", "not_loaded"].includes(
          item.body_state || "not_loaded"
        ))
    )
      void readBody(item)
    requestAnimationFrame(() => {
      backRef.current?.focus()
      const body = panelRef.current?.closest(".info-sheet-body")
      if (body) body.scrollTop = 0
    })
  }
  const back = () => {
    setOpened(null)
    requestAnimationFrame(() => {
      const body = panelRef.current?.closest(".info-sheet-body")
      if (body) body.scrollTop = listScroll.current
      Array.from(
        panelRef.current?.querySelectorAll<HTMLButtonElement>(
          "[data-mail-inspect]"
        ) ?? []
      )
        .find((button) => button.dataset.mailInspect === entryKey.current)
        ?.focus({ preventScroll: true })
    })
  }
  const [category, setCategory] = useState("all")
  const [items, setItems] = useState<MailReviewItem[]>([])
  const [next, setNext] = useState<number | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [opened, setOpened] = useState<string | null>(null)
  const [section, setSection] = useState("evidence")
  const [bodyBusy, setBodyBusy] = useState<string | null>(null)
  const [bodyError, setBodyError] = useState<Record<string, string>>({})
  const alive = useRef(true)
  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
    }
  }, [])
  const readBody = async (item: MailReviewItem) => {
    if (bodyBusy) return
    setOpened(item.key)
    setBodyBusy(item.key)
    setBodyError((old) => ({ ...old, [item.key]: "" }))
    try {
      const next = await api.mailReviewBody(run.id, item.uid)
      if (alive.current)
        setItems((old) => old.map((row) => (row.key === item.key ? next : row)))
    } catch (e) {
      if (alive.current)
        setBodyError((old) => ({ ...old, [item.key]: errorText(e) }))
    } finally {
      if (alive.current) setBodyBusy(null)
    }
  }
  const request = useRef({ sequence: 0 })
  const load = useCallback(
    async (cursor: number | null, selected = category) => {
      const sequence = ++request.current.sequence
      setBusy(true)
      setError("")
      try {
        const result = await api.mailReviewItems(
          run.id,
          cursor,
          selected === "all" ? null : selected
        )
        if (sequence === request.current.sequence) {
          setItems((old) => {
            const fresh = result.items.map((row) =>
              row.body_state === "loaded"
                ? {
                    ...row,
                    message:
                      old.find((item) => item.key === row.key)?.message ??
                      row.message,
                  }
                : row
            )
            return cursor === null ? fresh : [...old, ...fresh]
          })
          setNext(result.next)
        }
      } catch (e) {
        if (sequence === request.current.sequence) setError(errorText(e))
      } finally {
        if (sequence === request.current.sequence) setBusy(false)
      }
    },
    [category, run.id]
  )
  useEffect(() => {
    let active = true
    const tracker = request.current
    queueMicrotask(() => {
      if (active) void load(null)
    })
    return () => {
      active = false
      tracker.sequence++
    }
  }, [load, run.completed, run.failed, run.state])
  const item = items.find((row) => row.key === opened)
  if (item)
    return (
      <section ref={panelRef} className="mail-inspection">
        <Button ref={backRef} variant="outline" size="sm" onClick={back}>
          <ArrowLeft data-icon="inline-start" />
          {t("返回结果列表")}
        </Button>
        <h3 className="mt-5 text-base font-medium break-words">
          {item.analysis?.presentation?.title ||
            (item.header || item.message)?.subject ||
            t("无主题")}
        </h3>
        <p className="form-hint mt-2">
          {item.analysis?.presentation?.sender ||
            (item.header || item.message)?.from}{" "}
          · {mailLocalTime((item.header || item.message)?.date)}
        </p>
        {item.analysis?.presentation?.body.trim() && (
          <section className="mt-5">
            <p className="detail-label">{t("邮件译文")}</p>
            <p className="detail-original">
              <MessageText text={item.analysis.presentation.body} />
            </p>
            <p className="form-hint mt-2">
              {t("译文基于可读取的正文片段，原文保留供核对。")}
            </p>
          </section>
        )}
        <Tabs
          className="mt-5"
          value={section}
          onValueChange={(value) => {
            setSection(value)
            if (
              value === "original" &&
              (!item.message ||
                ["expired", "failed", "not_loaded"].includes(
                  item.body_state || "not_loaded"
                ))
            )
              void readBody(item)
          }}
        >
          <TabsList aria-label={t("邮件详情内容")}>
            <TabsTrigger value="evidence">{t("判断依据")}</TabsTrigger>
            <TabsTrigger value="original">{t("邮件原文")}</TabsTrigger>
            <TabsTrigger value="reference">{t("来源信息")}</TabsTrigger>
          </TabsList>
          <TabsContent value="evidence">
            <div className="review-evidence-content">
              {item.analysis ? (
                <>
                  <p>{item.analysis.reason}</p>
                  <blockquote>{item.analysis.evidence}</blockquote>
                </>
              ) : (
                <p>{t("暂无分析依据。")}</p>
              )}
            </div>
          </TabsContent>
          <TabsContent value="original">
            {" "}
            {bodyBusy === item.key ? (
              <p role="status">
                {item.body_state === "expired"
                  ? t("本地正文已清理，正在从邮箱重新读取…")
                  : t("正在只读加载正文…")}
              </p>
            ) : bodyError[item.key] || item.body_state === "failed" ? (
              <div>
                <p role="alert" className="text-destructive">
                  {t("原文加载失败：")}
                  {systemText(bodyError[item.key] || item.body_error)}
                </p>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => void readBody(item)}
                >
                  {t("重试加载正文")}
                </Button>
              </div>
            ) : item.body_state === "missing" ? (
              <p role="status">{t("邮件已从服务器移除，无法加载正文。")}</p>
            ) : item.body_state === "no_text" ? (
              <p>
                {t("此邮件没有可读取的文本正文，可能仅包含附件；未读取附件。")}
              </p>
            ) : item.body_state === "unreadable" ? (
              <p>{t("正文编码暂不受支持，请在邮箱客户端查看原邮件。")}</p>
            ) : item.message ? (
              <pre className="code-block mail-original">
                <MessageText
                  text={
                    mailBodyDisplay(item.message.body) || t("此邮件正文为空。")
                  }
                />
              </pre>
            ) : (
              <p>
                {t("正文尚未加载。")}
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => void readBody(item)}
                >
                  {t("加载正文")}
                </Button>
              </p>
            )}
            <p className="form-hint mt-2">
              {t(
                "只读显示受限文本片段，不加载附件或远程图片；此操作不调用 AI。"
              )}
            </p>
          </TabsContent>
          <TabsContent value="reference">
            <p className="form-hint break-all">
              {run.account_label || run.source_name} · {run.mailbox} ·
              UIDVALIDITY {run.uid_validity} · UID {item.uid}
              <br />
              {t("原始时间：")}
              {(item.header || item.message)?.date || t("未提供")}
            </p>
          </TabsContent>
        </Tabs>
      </section>
    )
  return (
    <section ref={panelRef} className="mail-results">
      <div className="mail-results-toolbar">
        <ChoiceField
          label={t("分类")}
          value={category}
          onChange={setCategory}
          options={[
            { value: "all", label: t("全部") },
            ...Object.entries(categories).map(([value, label]) => ({
              value,
              label,
            })),
          ]}
        />
        <BusyButton
          size="sm"
          variant="outline"
          busy={busy}
          onClick={() => void load(null)}
        >
          <RotateCw data-icon="inline-start" />
          {t("刷新结果")}
        </BusyButton>
      </div>
      {error && (
        <p role="alert" className="review-action-error mt-3">
          {systemText(error)}
        </p>
      )}
      {!busy && !error && !items.length && (
        <p className="form-hint mt-4">
          {run.total === 0
            ? t("这个范围内没有邮件。")
            : t(
                "暂无可展示的该分类结果。营销邮件已隐藏；未分析邮件会在分析后显示。"
              )}
        </p>
      )}
      {items.map((item) => (
        <article className="mail-result" key={item.key}>
          <div className="mail-result-heading">
            <h3>
              {item.header || item.message
                ? item.analysis?.presentation?.title ||
                  (item.header || item.message)!.subject.trim() ||
                  t("无主题")
                : item.body_state === "missing"
                  ? t("邮件已从服务器移除")
                  : item.body_state === "expired"
                    ? t("标题已按保留规则清理")
                    : t("标题暂不可读")}
            </h3>
            <Badge variant="outline">
              {item.state === "working"
                ? t("分析中")
                : item.analysis
                  ? item.analysis.purpose?.kind === "verification_code"
                    ? t("历史验证码")
                    : categories[item.analysis.category]
                  : item.state === "expired"
                    ? t("内容已清理")
                    : item.state === "failed"
                      ? t("待重试")
                      : t("待分析")}
            </Badge>
          </div>
          <div className="mail-result-meta">
            <span>
              {item.analysis?.presentation?.sender ||
                (item.header || item.message)?.from ||
                t("发件人未提供")}
            </span>
            <time>{mailLocalTime((item.header || item.message)?.date)}</time>
          </div>
          {item.analysis && (
            <div className="mail-result-analysis">
              {item.analysis.basis === "headers" && (
                <p className="form-hint">
                  {t("正文不可用 · 仅标题与发件人分析")}
                </p>
              )}
              <p className="mail-result-summary">{item.analysis.summary}</p>
              {item.analysis.basis !== "headers" &&
                visibleDeadline(item.analysis.deadline) && (
                  <p className="mail-result-deadline">
                    {t("截止：")}
                    {visibleDeadline(item.analysis.deadline)}
                  </p>
                )}
            </div>
          )}
          {item.error && (
            <p role="alert" className="review-action-error">
              {systemText(item.error)}
            </p>
          )}
          {(item.reminded_at || item.notification_job) && (
            <p className="form-hint">
              {item.reminded_at
                ? t("已播报：{0}", [fullTime(item.reminded_at)])
                : t("已有实时提醒记录")}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            {item.analysis && (
              <Button
                size="sm"
                variant="ghost"
                data-mail-inspect={`${item.key}:evidence`}
                onClick={() => inspect(item, "evidence")}
              >
                {t("判断依据")}
              </Button>
            )}
            <Button
              size="sm"
              variant="ghost"
              data-mail-inspect={`${item.key}:original`}
              onClick={() => inspect(item, "original")}
            >
              {t("查看原文")}
              <ArrowRight data-icon="inline-end" />
            </Button>
          </div>
        </article>
      ))}
      {next !== null && (
        <BusyButton
          className="mt-4"
          variant="outline"
          busy={busy}
          onClick={() => void load(next)}
        >
          {t("加载更多")}
        </BusyButton>
      )}
    </section>
  )
}

export interface ReviewDraft {
  planned?: MailReviewRun | null
  source: string
  preset: string
  from: string
  through: string
  selected: string
}
function ReviewContent({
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

function ReviewDetails({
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

export function MailReview({
  sources,
  onOpenChange,
  resume,
  openOnMount = false,
  onConfigure,
  onDraftChange,
  onViewSummary,
}: {
  sources: Source[]
  onOpenChange?: (open: boolean) => void
  resume?: ReviewDraft | null
  openOnMount?: boolean
  onConfigure?: (draft: ReviewDraft) => void
  onDraftChange?: (draft: ReviewDraft) => void
  onViewSummary?: (id: string) => void
}) {
  useLanguage()

  const historyTrigger = useRef<HTMLButtonElement>(null),
    detailOrigin = useRef<HTMLElement | null>(null)
  const [open, setOpenState] = useState(openOnMount),
    [detailsOpen, setDetailsOpen] = useState(false)
  const [mounted, setMounted] = useState(openOnMount)
  const openRef = useRef(openOnMount)
  const setOpen = (value: boolean) => {
    openRef.current = value
    if (value) setMounted(true)
    setOpenState(value)
  }
  const [detailRun, setDetailRun] = useState<MailReviewRun | null>(null)
  const [draft, setDraft] = useState<ReviewDraft | undefined>(
    resume ?? undefined
  )
  const [runs, setRuns] = useState<MailReviewRun[]>([]),
    [error, setError] = useState("")
  const [cancelling, setCancelling] = useState(false)
  const alive = useRef(false),
    sequence = useRef(0)
  const capture = useCallback(
    (value: ReviewDraft) => {
      setDraft(value)
      onDraftChange?.(value)
    },
    [onDraftChange]
  )
  const refresh = useCallback(async () => {
    const current = ++sequence.current
    try {
      const rows = await api.mailReviews()
      if (alive.current && current === sequence.current) {
        setRuns(rows)
        setError("")
      }
    } catch (e) {
      if (alive.current && current === sequence.current) setError(errorText(e))
    }
  }, [])
  useEffect(() => {
    alive.current = true
    queueMicrotask(() => {
      if (alive.current) void refresh()
    })
    const timer = setInterval(() => void refresh(), 2500)
    return () => {
      alive.current = false
      clearInterval(timer)
    }
  }, [refresh])
  useEffect(() => {
    onOpenChange?.(open || detailsOpen)
  }, [open, detailsOpen, onOpenChange])
  const pending = useRef<{
    configure?: ReviewDraft
    details?: MailReviewRun
  } | null>(null)
  const current = visibleReviewTask(runs)
  const active = current && ["running", "queued"].includes(current.state)
  const showDetails = (run: MailReviewRun) => {
    if (hasStartedReview(run)) {
      detailOrigin.current =
        document.activeElement instanceof HTMLButtonElement
          ? document.activeElement
          : historyTrigger.current
      setDetailRun(run)
      setDetailsOpen(true)
    }
  }
  return (
    <>
      {current && (
        <div
          role="status"
          aria-label={t("分析状态")}
          className="flex min-w-0 items-center gap-1 text-xs text-muted-foreground"
        >
          <span>{reviewTaskLabel(current)}</span>
          <Button
            variant="ghost"
            size="sm"
            aria-label={t("查看详情")}
            tooltip={`${current.source_name} · ${calendarDate(current.from)}—${calendarDate(current.through)}`}
            onClick={() => showDetails(current)}
          >
            {t("详情")}
          </Button>
          {active && (
            <Button
              variant="ghost"
              size="icon-xs"
              aria-label={t("取消分析")}
              disabled={cancelling}
              onClick={async () => {
                setCancelling(true)
                try {
                  await api.cancelMailReview(current.id)
                  await refresh()
                } catch (e) {
                  setError(errorText(e))
                } finally {
                  setCancelling(false)
                }
              }}
            >
              <X />
            </Button>
          )}
        </div>
      )}
      {error && (
        <TooltipProvider>
          <Tooltip>
            <TooltipTrigger asChild>
              <span
                role="alert"
                className="text-xs text-destructive"
                tabIndex={0}
              >
                {t("状态暂不可用")}
              </span>
            </TooltipTrigger>
            <TooltipContent>{systemText(error)}</TooltipContent>
          </Tooltip>
        </TooltipProvider>
      )}
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogTrigger asChild>
          <Button ref={historyTrigger} variant="ghost" size="sm">
            <History data-icon="inline-start" />
            {t("历史邮件")}
          </Button>
        </DialogTrigger>
        {mounted && (
          <ReviewContent
            sources={sources}
            resume={draft}
            runs={runs}
            onDraftChange={capture}
            onChecked={(run) => {
              if (hasStartedReview(run))
                setRuns((old) => [
                  run,
                  ...old.filter((row) => row.id !== run.id),
                ])
              void refresh()
            }}
            onStarted={() => {
              setOpen(false)
              void refresh()
            }}
            onConfigure={(value) => {
              pending.current = { configure: value }
              setOpen(false)
            }}
            onDetails={(run) => {
              pending.current = { details: run }
              setOpen(false)
            }}
            onCloseAutoFocus={(event) => {
              if (openRef.current) {
                event.preventDefault()
                return
              }
              setMounted(false)
              const next = pending.current
              if (next) {
                event.preventDefault()
                pending.current = null
                if (next.configure) onConfigure?.(next.configure)
                if (next.details) showDetails(next.details)
              }
            }}
          />
        )}
      </Dialog>
      <Sheet open={detailsOpen} onOpenChange={setDetailsOpen}>
        {detailsOpen && detailRun && (
          <ReviewDetails
            key={detailRun.id}
            initial={detailRun}
            runs={runs}
            onViewSummary={onViewSummary}
            onRefresh={refresh}
            onCloseAutoFocus={(event) => {
              event.preventDefault()
              ;(detailOrigin.current?.isConnected
                ? detailOrigin.current
                : historyTrigger.current
              )?.focus()
            }}
          />
        )}
      </Sheet>
    </>
  )
}
