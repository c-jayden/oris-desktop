import { summaryFeedback } from "@/lib/summary-state"
import { ExpandableBody } from "@/components/oris/expandable-body"
import { MailReader } from "@/components/oris/mail-reader"
import { ReadingPoints } from "@/components/oris/reading-points"
import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Show queued messages, their original text, and actions for one selected job.
import { useEffect, useMemo, useRef, useState } from "react"
import {
  Archive,
  ArrowRight,
  Check,
  CheckCheck,
  CircleAlert,
  Clock3,
  Inbox,
  LoaderCircle,
  Mail,
  MessageSquareText,
  Play,
  Radio,
  RotateCcw,
  Search,
  SkipForward,
  Webhook,
  Trash2,
} from "lucide-react"
import { Checkbox } from "@/components/ui/checkbox"
import { canBatch, executeBatch, type BatchAction } from "@/lib/batch-jobs"
import {
  api,
  type Job,
  type JobAction,
  type EventRecord,
  type MessageDetail,
} from "@/lib/api"
import { useMessagePages } from "@/lib/message-pages"
import { useWorkspace } from "@/lib/workspace"
import {
  fullTime,
  jobTitle,
  reasonLabel,
  relativeTime,
  statusLabel,
  errorText,
  isUnspoken,
} from "@/lib/presentation"
import { Button } from "@/components/ui/button"
import { Badge } from "@/components/ui/badge"
import { Input } from "@/components/ui/input"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import {
  Sheet,
  SheetContent,
  SheetHeader,
  SheetTitle,
  SheetDescription,
} from "@/components/ui/sheet"
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select"
import { setupSteps } from "@/lib/onboarding"
import { cn } from "@/lib/utils"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { PixelCore } from "@/components/oris/pixel-core"
import {
  Dialog,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogDescription,
  DialogFooter,
} from "@/components/ui/dialog"
import { BusyButton } from "@/components/oris/form-controls"

const historyStates = new Set([
  "completed",
  "failed",
  "interrupted",
  "skipped",
  "expired",
  "cancelled",
])

// Guide the speaking mode, voice, and sources without requiring a camera.
export function Welcome({
  navigate,
  onSetupStart,
}: {
  navigate: (page: string, section?: string) => void
  onSetupStart?: (index: number) => void
}) {
  useLanguage()

  const { snapshot, pending, saveSettings } = useWorkspace()
  const steps = setupSteps(snapshot)
  const nextIndex = steps.findIndex((step) => !step.completed)
  const nextStep = steps[nextIndex]
  const openStep = (index: number) =>
    onSetupStart
      ? onSetupStart(index)
      : navigate(steps[index].page, steps[index].section)
  return (
    <div className="welcome-panel">
      <div className="welcome-intro">
        <PixelCore large />
        <div className="welcome-copy">
          <h2>{t("在你需要时，轻声提醒。")}</h2>
          <p>
            {t(
              "把消息交给 ORIS。离开时替你留好，回来后，把值得关注的事情说给你听。"
            )}
          </p>
        </div>
      </div>
      <div className="welcome-steps">
        {steps.map((step, index) => (
          <button
            className="welcome-step"
            key={step.title}
            onClick={() => openStep(index)}
          >
            <span className={cn("step-number", step.completed && "complete")}>
              {step.completed ? <Check /> : index + 1}
            </span>
            <span className="step-copy">
              <strong>{step.title}</strong>
              <small>{step.description}</small>
            </span>
            <ArrowRight />
          </button>
        ))}
      </div>
      <div className="flex items-center gap-3">
        {nextStep && (
          <Button onClick={() => openStep(nextIndex)}>
            {t("继续配置")}
            <ArrowRight data-icon="inline-end" />
          </Button>
        )}
        <BusyButton
          variant={nextStep ? "ghost" : "default"}
          busy={pending.has("settings")}
          onClick={() => {
            void saveSettings({ onboarding_completed: true })
          }}
        >
          {nextStep ? t("先查看待播消息") : t("完成设置，查看待播消息")}
        </BusyButton>
      </div>
    </div>
  )
}

function SourceIcon({ sourceId }: { sourceId: string }) {
  useLanguage()

  const { snapshot } = useWorkspace()
  const kind = snapshot.sources.find((source) => source.id === sourceId)?.kind
  return kind === "sms" ? (
    <MessageSquareText />
  ) : kind === "mail" ? (
    <Mail />
  ) : kind === "notification" ? (
    <Radio />
  ) : (
    <Webhook />
  )
}

// Show the selected job and explicit playback controls.
function Detail({
  job,
  history = false,
  loadedEvents,
  paging,
}: {
  job: Job
  history?: boolean
  loadedEvents?: EventRecord[]
  paging?: {
    sources: boolean
    original: boolean
    busy: boolean
    error: string
    loadSources: () => void
    loadOriginal: () => void
  }
}) {
  useLanguage()

  const detailRoot = useRef<HTMLElement>(null)
  const [readerTabs, setReaderTabs] = useState<Record<string, string>>({})
  const [extraEvidence, setExtraEvidence] = useState<EventRecord[]>([])
  const [evidenceTexts, setEvidenceTexts] = useState<Record<string, string>>({})
  const [readErrors, setReadErrors] = useState<Record<string, string>>({})
  const [readNotes, setReadNotes] = useState<Record<string, string>>({})
  const [confirmDelete, setConfirmDelete] = useState(false)
  const [originals, setOriginals] = useState<
    Record<string, Awaited<ReturnType<typeof api.mailOriginal>>>
  >({})
  const { snapshot, perform, pending } = useWorkspace()
  const [activeAction, setActiveAction] = useState<{
    id: string
    action: JobAction
  } | null>(null)
  const jobBusy =
    pending.has(`job:${job.id}`) ||
    pending.has("job-batch") ||
    pending.has(`mail-recover:${job.id}`)
  const isBusy = (action: JobAction) =>
    jobBusy && activeAction?.id === job.id && activeAction.action === action
  const doAction = (action: JobAction) => {
    if (jobBusy) return
    setActiveAction({ id: job.id, action })
    void perform(`job:${job.id}`, () => api.job(job.id, action)).finally(() => {
      // Switching to another message must not clear its newer action state.
      setActiveAction((current) =>
        current?.id === job.id && current.action === action ? null : current
      )
    })
  }
  const events = loadedEvents
    ? [
        ...loadedEvents,
        ...extraEvidence.filter(
          (event) => !loadedEvents.some((item) => item.id === event.id)
        ),
      ]
    : snapshot.events.filter((event) => job.event_ids.includes(event.id))
  const summary = summaryFeedback(job)
  const isDone = historyStates.has(job.status) || job.handled
  const playbackActive =
    snapshot.playback.job_id === job.id &&
    ["playing", "synthesizing", "paused"].includes(snapshot.playback.status)
  const replayActive = isDone && playbackActive
  const replayResume = [
    "failed",
    "interrupted",
    "cancelled",
    "queued",
  ].includes(job.playback_history?.active_state ?? "")

  const sourceBody = (event: EventRecord) =>
    evidenceTexts[event.id] ||
    (originals[event.id]
      ? `${t("发件人：")}${originals[event.id].from}\n${originals[event.id].body}`
      : event.body)
  const missingBody = (event: EventRecord) =>
    !sourceBody(event).trim() ||
    /\[(?:No readable|Text body could not)/.test(sourceBody(event)) ||
    Boolean(readErrors[event.id])
  const sourceActions = (event: EventRecord) =>
    event.source_kind === "mail" && event.mail_identity ? (
      <div className="mt-2 flex flex-wrap gap-2">
        <BusyButton
          size="sm"
          variant="ghost"
          disabled={jobBusy}
          busy={pending.has(`mail-original:${event.id}`)}
          onClick={() => {
            setReadErrors((current) => ({ ...current, [event.id]: "" }))
            setReadNotes((current) => ({ ...current, [event.id]: "" }))
            void perform(`mail-original:${event.id}`, async () => {
              try {
                const message = await api.mailOriginal(job.id, event.id)
                setOriginals((current) => ({ ...current, [event.id]: message }))
                setReadNotes((current) => ({
                  ...current,
                  [event.id]: t("原文已重新读取；本操作不会重新整理或播报。"),
                }))
              } catch (error) {
                setReadErrors((current) => ({
                  ...current,
                  [event.id]: errorText(error),
                }))
                throw error
              }
            })
          }}
        >
          {readErrors[event.id]
            ? t("重试读取原文")
            : missingBody(event)
              ? t("重新读取")
              : t("重新读取邮件原文")}
        </BusyButton>
        {!history &&
          !job.handled &&
          !job.speech?.parts
            .slice(0, job.speech.next)
            .some((part) => !part.welcome) &&
          ["event", "briefing"].includes(job.kind) &&
          ["pending_summary", "failed", "queued"].includes(job.status) && (
            <BusyButton
              size="sm"
              variant="outline"
              disabled={
                jobBusy ||
                summary?.running ||
                pending.has(`mail-original:${event.id}`)
              }
              busy={pending.has(`mail-recover:${job.id}`)}
              onClick={() => {
                setReadErrors((current) => ({ ...current, [event.id]: "" }))
                setReadNotes((current) => ({ ...current, [event.id]: "" }))
                void perform(`mail-recover:${job.id}`, async () => {
                  try {
                    const message = await api.recoverMailSummary(
                      job.id,
                      event.id
                    )
                    setOriginals((current) => ({
                      ...current,
                      [event.id]: message,
                    }))
                    setReadNotes((current) => ({
                      ...current,
                      [event.id]: t("原文已更新，已在当前记录上安排重新整理。"),
                    }))
                  } catch (error) {
                    setReadErrors((current) => ({
                      ...current,
                      [event.id]: errorText(error),
                    }))
                    throw error
                  }
                })
              }}
            >
              {t("重新读取并重试整理")}
            </BusyButton>
          )}
      </div>
    ) : null
  return (
    <article ref={detailRoot} className="message-detail">
      <div className="flex flex-wrap items-center gap-2">
        <Badge variant="secondary">
          {summary?.label || statusLabel(job.status)}
        </Badge>
        {job.event_ids.length > 1 && (
          <Badge variant="outline">
            {t("已合并 · {0} 条", [job.event_ids.length])}
          </Badge>
        )}
        {job.archived && <Badge variant="outline">{t("已归档")}</Badge>}
        {job.priority === "urgent" && (
          <Badge variant="destructive">{t("优先")}</Badge>
        )}
        {job.handled && (
          <Badge variant="outline">
            <CheckCheck data-icon="inline-start" />
            {t("已处理")}
          </Badge>
        )}
      </div>
      <div>
        <h2 className="detail-heading">
          {jobTitle(
            (job.presentation_count ?? job.mail_presentations?.length) === 1 &&
              job.output_language === snapshot.settings.output_language
              ? job.mail_presentations?.[0]?.title || job.title
              : job.title,
            job.kind
          )}
        </h2>
        <p className="page-subtitle">
          {job.source_name} · {fullTime(job.created_at)}
        </p>
      </div>
      {job.playback_history &&
        (job.playback_history.successes > 0 ||
          job.playback_history.earlier_unknown ||
          job.playback_history.active_state) && (
          <div className="reading-play-history">
            {(job.playback_history.successes > 0 ||
              job.playback_history.earlier_unknown) && (
              <p>
                {job.playback_history.earlier_unknown &&
                job.playback_history.successes === 0
                  ? t("早期播报次数未记录")
                  : t(
                      job.playback_history.earlier_unknown
                        ? "已记录 {0} 次成功播报，更早次数未知。"
                        : "已播报 {0} 次",
                      [job.playback_history.successes]
                    )}
                {job.playback_history.last_success &&
                  ` · ${t("最近播报：")}${fullTime(job.playback_history.last_success)}`}
              </p>
            )}
            {replayResume && (
              <p>
                {systemText(
                  job.playback_history.active_error ||
                    t("上次重播尚未完成，可继续重播；已完成片段会保留。")
                )}
              </p>
            )}
            {!!job.playback_history.completed_times.length && (
              <details>
                <summary>{t("播放时间记录")}</summary>
                <ul>
                  {job.playback_history.completed_times.map((time, index) => (
                    <li key={index}>{fullTime(time)}</li>
                  ))}
                </ul>
              </details>
            )}
          </div>
        )}
      {(summary || job.wait_reason || job.error) && (
        <Alert
          variant={
            (summary ? summary.stopped : job.error) ? "destructive" : "default"
          }
        >
          <CircleAlert />
          <AlertDescription>
            {summary ? (
              <>
                <p>{summary.description}</p>
                {summary.error && <p>{t("上次失败：{0}", [summary.error])}</p>}
              </>
            ) : (
              systemText(job.error || reasonLabel(job.wait_reason))
            )}
          </AlertDescription>
        </Alert>
      )}
      <div>
        <p className="detail-label">
          {job.kind === "speak"
            ? t("播报文本")
            : job.summary_mode === "ai"
              ? t("消息摘要 · AI 整理{0}", [
                  job.output_language === "en"
                    ? " · English"
                    : job.output_language === "zh"
                      ? t(" · 中文")
                      : "",
                ])
              : job.summary_mode === "original"
                ? t("原文播报 · 未启用 AI 整理")
                : job.summary_mode === "fallback"
                  ? t("原文播报 · 整理未完成，已回退")
                  : job.summary_mode === "filtered"
                    ? t("已过滤的播报内容")
                    : t("播报内容")}
        </p>
        <p className="detail-content">
          {job.text ||
            (summary?.running
              ? t("正在整理消息，请稍候。")
              : summary?.canRetry
                ? t("尚未生成摘要，原始消息已保留。")
                : job.status === "pending_summary"
                  ? t("消息正在等待合并与整理。")
                  : t("尚未生成摘要。"))}
        </p>
      </div>
      <div className="detail-actions">
        {job.status === "failed" ||
        (job.status === "interrupted" && !!job.speech?.parts.length) ||
        summary?.canRetry ? (
          <Button
            disabled={jobBusy || summary?.running}
            aria-busy={isBusy("retry")}
            onClick={() => doAction("retry")}
          >
            {isBusy("retry") ? (
              <LoaderCircle className="animate-spin" data-icon="inline-start" />
            ) : (
              <RotateCcw data-icon="inline-start" />
            )}
            {summary?.running
              ? summary.label
              : job.speech?.parts.length
                ? t("继续未完成片段")
                : summary
                  ? t("重试整理")
                  : t("重试")}
          </Button>
        ) : summary?.running ? (
          <Button disabled aria-busy="true">
            <LoaderCircle className="animate-spin" data-icon="inline-start" />
            {t("正在整理")}
          </Button>
        ) : (
          <Button
            disabled={
              jobBusy ||
              playbackActive ||
              snapshot.presence.locked ||
              !job.text.trim() ||
              job.status === "playing" ||
              job.status === "pending_summary" ||
              job.status === "synthesizing"
            }
            aria-busy={isBusy(isDone ? "replay" : "play")}
            onClick={() => doAction(isDone ? "replay" : "play")}
          >
            {isBusy(isDone ? "replay" : "play") ? (
              <LoaderCircle className="animate-spin" data-icon="inline-start" />
            ) : (
              <Play data-icon="inline-start" />
            )}
            {playbackActive
              ? t(
                  snapshot.playback.status === "synthesizing"
                    ? replayActive
                      ? "正在准备重播"
                      : "正在准备语音"
                    : snapshot.playback.status === "paused"
                      ? replayActive
                        ? "重播已暂停"
                        : "播放已暂停"
                      : replayActive
                        ? "正在重播"
                        : "正在播放"
                )
              : isDone
                ? t(replayResume ? "继续重播" : "重新播放")
                : t("现在播放")}
          </Button>
        )}
        {job.kind === "event" && (
          <Button
            variant="outline"
            disabled={
              jobBusy ||
              snapshot.presence.locked ||
              !(job.original_available ?? Boolean(job.original_text.trim())) ||
              job.status === "playing" ||
              job.status === "synthesizing"
            }
            aria-busy={isBusy("play_original")}
            onClick={() => doAction("play_original")}
          >
            {isBusy("play_original") ? (
              <LoaderCircle className="animate-spin" data-icon="inline-start" />
            ) : (
              <Play data-icon="inline-start" />
            )}
            {t("播放原文")}
          </Button>
        )}
        <Button
          variant="outline"
          disabled={jobBusy}
          aria-busy={isBusy("handled") || isBusy("unhandled")}
          onClick={() => doAction(job.handled ? "unhandled" : "handled")}
        >
          {isBusy("handled") || isBusy("unhandled") ? (
            <LoaderCircle className="animate-spin" data-icon="inline-start" />
          ) : (
            <CheckCheck data-icon="inline-start" />
          )}
          {job.handled ? t("标记未处理") : t("标记已处理")}
        </Button>
        {!isDone && (
          <Button
            variant="ghost"
            disabled={jobBusy}
            aria-busy={isBusy("skip")}
            onClick={() => doAction("skip")}
          >
            {isBusy("skip") ? (
              <LoaderCircle className="animate-spin" data-icon="inline-start" />
            ) : (
              <SkipForward data-icon="inline-start" />
            )}
            {t("跳过")}
          </Button>
        )}
      </div>
      {job.content?.stage === "ready" &&
        job.output_language === snapshot.settings.output_language && (
          <ReadingPoints
            job={job}
            events={events}
            language={snapshot.settings.output_language}
            busy={pending.has(`reading:${job.id}`)}
            onPrepare={(retry) =>
              void perform(`reading:${job.id}`, () =>
                api.prepareReading(job.id, retry)
              )
            }
            onEvidence={(eventId) => {
              void perform(`evidence:${eventId}`, async () => {
                const event = await api.summaryEvidence(job.id, eventId)
                setEvidenceTexts((current) => ({
                  ...current,
                  [eventId]: event.body,
                }))
                if (
                  loadedEvents &&
                  !loadedEvents.some((item) => item.id === event.id)
                ) {
                  setExtraEvidence((current) => [
                    ...current.filter((item) => item.id !== event.id),
                    event,
                  ])
                }
                setReaderTabs((current) => ({
                  ...current,
                  [eventId]: "original",
                }))
                Array.from(
                  detailRoot.current?.querySelectorAll<HTMLElement>(
                    "[data-original-event]"
                  ) ?? []
                )
                  .find((element) => element.dataset.originalEvent === eventId)
                  ?.scrollIntoView?.({ block: "start", behavior: "auto" })
              })
            }}
          />
        )}
      <Dialog open={confirmDelete} onOpenChange={setConfirmDelete}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t("删除这条播报记录？")}</DialogTitle>
            <DialogDescription>
              {t("删除“")}
              {jobTitle(
                (job.presentation_count ?? job.mail_presentations?.length) ===
                  1 && job.output_language === snapshot.settings.output_language
                  ? job.mail_presentations?.[0]?.title || job.title
                  : job.title,
                job.kind
              )}
              {t(
                "”及其关联播放记录，无法在界面恢复；进行中的重播会停止。其他消息不受影响，原邮件不会因此重新入队。"
              )}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => setConfirmDelete(false)}>
              {t("保留记录")}
            </Button>
            <Button
              variant="destructive"
              onClick={() => {
                setConfirmDelete(false)
                doAction("delete")
              }}
            >
              {t("删除这条记录")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      {job.kind !== "speak" &&
        (events.length ? (
          <div className="reading-sources">
            {events.map((event) => (
              <div
                key={event.id + ":" + (job.content?.input_key ?? "")}
                data-original-event={event.id}
              >
                <MailReader
                  tabValue={readerTabs[event.id] ?? "translation"}
                  onTabChange={(value) =>
                    setReaderTabs((current) => ({
                      ...current,
                      [event.id]: value,
                    }))
                  }
                  job={job}
                  event={event}
                  originalText={sourceBody(event)}
                  title={originals[event.id]?.subject || event.title}
                  sender={
                    originals[event.id]?.from ||
                    event.body.match(/^发件人：([^\n]*)/)?.[1] ||
                    ""
                  }
                  date={originals[event.id]?.date || event.mail_date}
                  presentation={
                    job.output_language === snapshot.settings.output_language
                      ? job.mail_presentations?.find(
                          (mail) =>
                            mail.event_id === event.id ||
                            (!mail.event_id && events.length === 1)
                        )
                      : undefined
                  }
                  language={snapshot.settings.output_language}
                  multiple={events.length > 1}
                  actions={sourceActions(event)}
                  missing={missingBody(event)}
                  readError={readErrors[event.id]}
                  readNote={readNotes[event.id]}
                  retrying={pending.has(`translation:${job.id}`)}
                  retryTranslation={() =>
                    void perform(`translation:${job.id}`, () =>
                      api.retryTranslation(job.id)
                    )
                  }
                />
              </div>
            ))}
          </div>
        ) : (
          <ExpandableBody
            text={job.original_text || t("原始消息已按保留期限清理。")}
            label={t("原始消息")}
          />
        ))}
      {paging?.sources && (
        <BusyButton
          variant="outline"
          busy={paging.busy}
          onClick={paging.loadSources}
        >
          {t("加载更多原始消息")}
        </BusyButton>
      )}
      {paging?.original && (
        <BusyButton
          variant="outline"
          busy={paging.busy}
          onClick={paging.loadOriginal}
        >
          {t("加载更多原文")}
        </BusyButton>
      )}
      {paging?.error && (
        <p role="alert" className="form-hint text-destructive">
          {paging.error}
        </p>
      )}
      {!!job.content &&
        (job.content.extended ||
          job.content.coverage.some((c) => !c.complete || c.notes.length > 0) ||
          (job.speech?.parts.length ?? 0) > 1) && (
          <div className="reading-processing" aria-label={t("处理信息")}>
            {job.content.extended && (
              <p>{t("简报按完整句子分段播报，超过默认时长目标。")}</p>
            )}
            {job.content.coverage
              .filter(
                (coverage) => !coverage.complete || coverage.notes.length > 0
              )
              .map((coverage, index) => (
                <p key={index}>
                  {!coverage.complete &&
                    t("部分正文未覆盖，请核对原文；未声称完整处理。")}
                  {coverage.notes.map((note) => systemText(note)).join("；")}
                </p>
              ))}
            {job.speech && job.speech.parts.length > 1 && (
              <p>
                {t("语音片段：已完成 {0}/{1}；恢复时继续未完成片段。", [
                  job.speech.next,
                  job.speech.parts.length,
                ])}
              </p>
            )}
          </div>
        )}
      {history && (
        <div className="detail-record-actions" aria-label={t("记录管理")}>
          <BusyButton
            variant="outline"
            busy={isBusy("archive") || isBusy("restore")}
            disabled={jobBusy}
            onClick={() => doAction(job.archived ? "restore" : "archive")}
          >
            <Archive />
            {job.archived ? t("恢复") : t("归档")}
          </BusyButton>
          <Button
            variant="ghost"
            className="text-destructive"
            disabled={jobBusy}
            onClick={() => setConfirmDelete(true)}
          >
            <Trash2 />
            {t("删除")}
          </Button>
        </div>
      )}
      <p className="detail-footnote">
        {t(
          "播报完成只代表声音播放完毕。确认事情处理完后，请单独标记“已处理”。"
        )}
        {job.expires_at && (
          <>
            <br />
            {fullTime(job.expires_at)} {t("后不再自动播报。")}
          </>
        )}
      </p>
    </article>
  )
}

function RemoteDetail({ id, history }: { id: string; history: boolean }) {
  const { contentVersion, ready, snapshot } = useWorkspace()
  const [state, setState] = useState<{
    id: string
    value: MessageDetail
  } | null>(null)
  const [error, setError] = useState("")
  const [busy, setBusy] = useState(false)
  const [moreError, setMoreError] = useState("")
  const epoch = useRef({ value: 0 })
  const [attempt, setAttempt] = useState(0)
  const enabled = ready && !snapshot.history_lock.locked
  useEffect(() => {
    const tracker = epoch.current
    const token = ++tracker.value
    let active = true
    if (!enabled)
      queueMicrotask(() => {
        if (active) setState(null)
      })
    if (enabled)
      void api
        .messageDetail(id)
        .then((value) => {
          if (active && token === epoch.current.value) {
            setState({ id, value })
            setError("")
            setMoreError("")
            setBusy(false)
          }
        })
        .catch((failure) => {
          if (active && token === epoch.current.value) {
            setState(null)
            setError(errorText(failure))
          }
        })
    return () => {
      active = false
      tracker.value++
    }
  }, [id, contentVersion, enabled, attempt])
  const detail = enabled && state?.id === id ? state.value : null
  const more = async (original: boolean) => {
    if (!detail || busy) return
    const token = epoch.current.value
    setBusy(true)
    setMoreError("")
    try {
      if (original && detail.original_next !== null) {
        const page = await api.messageText(
          id,
          detail.original_next,
          detail.revision
        )
        if (token === epoch.current.value)
          setState({
            id,
            value: {
              ...detail,
              job: {
                ...detail.job,
                original_text: detail.job.original_text + page.text,
              },
              original_next: page.next,
            },
          })
      }
      if (!original && detail.events_next !== null) {
        const page = await api.messageEvents(
          id,
          detail.events_next,
          detail.revision
        )
        if (token === epoch.current.value)
          setState({
            id,
            value: {
              ...detail,
              events: Array.from(
                new Map(
                  [...detail.events, ...page.events].map((event) => [
                    event.id,
                    event,
                  ])
                ).values()
              ),
              job: {
                ...detail.job,
                mail_presentations: Array.from(
                  new Map(
                    [
                      ...(detail.job.mail_presentations ?? []),
                      ...page.presentations,
                    ].map((mail) => [mail.event_id ?? "single", mail])
                  ).values()
                ),
              },
              events_next: page.next,
            },
          })
      }
    } catch (failure) {
      if (token === epoch.current.value) setMoreError(errorText(failure))
    } finally {
      if (token === epoch.current.value) setBusy(false)
    }
  }
  if (!enabled) return null
  if (error)
    return (
      <Alert variant="destructive">
        <AlertDescription role="alert">
          {error}
          <Button
            variant="outline"
            onClick={() => setAttempt((value) => value + 1)}
          >
            {t("重试")}
          </Button>
        </AlertDescription>
      </Alert>
    )
  if (!detail)
    return (
      <p className="form-hint p-5" role="status">
        {t("正在读取消息详情…")}
      </p>
    )
  return (
    <Detail
      key={id}
      job={detail.job}
      history={history}
      loadedEvents={detail.events}
      paging={{
        sources: detail.events_next !== null,
        original: detail.original_next !== null,
        busy,
        error: moreError,
        loadSources: () => void more(false),
        loadOriginal: () => void more(true),
      }}
    />
  )
}

function searchSnippet(
  job: Job,
  events: { id: string; title: string; body: string }[],
  query: string
) {
  const term = query.trim().toLowerCase()
  const member = events.find(
    (event) =>
      job.event_ids.includes(event.id) &&
      `${event.title} ${event.body}`.toLowerCase().includes(term)
  )
  const text = member
    ? `${member.title} ${member.body}`
    : `${job.title} ${job.text} ${job.original_text} ${job.source_name}`
  const index = text.toLowerCase().indexOf(term)
  return `${member ? t("原始消息命中") : t("记录命中")}：${index > 30 ? "…" : ""}${text.slice(Math.max(0, index - 30), Math.max(0, index) + term.length + 60)}`
}

// Reuse the message view for the inbox and playback history with different filters.
export function InboxPage({
  history = false,
  navigate,
  onSetupStart,
  initialJobId,
}: {
  initialJobId?: string
  history?: boolean
  navigate: (page: string, section?: string) => void
  onSetupStart?: (index: number) => void
}) {
  useLanguage()

  const { snapshot, pending, perform, refresh, contentVersion, ready } =
    useWorkspace()
  const [filter, setFilter] = useState(initialJobId ? "all" : "pending")
  const [archiveFilter, setArchiveFilter] = useState("active")
  const [sourceFilter, setSourceFilter] = useState("all")
  const [query, setQuery] = useState("")
  const detailOrigin = useRef<HTMLButtonElement | null>(null)
  const [selectedId, setSelectedId] = useState<string | null>(
    initialJobId ?? null
  )
  const [detailOpen, setDetailOpen] = useState(Boolean(initialJobId))
  const [narrow, setNarrow] = useState(
    () => window.matchMedia("(max-width: 1000px)").matches
  )
  useEffect(() => {
    const media = window.matchMedia("(max-width: 1000px)")
    const update = () => setNarrow(media.matches)
    media.addEventListener("change", update)
    return () => media.removeEventListener("change", update)
  }, [])
  const remote = snapshot.query_contract === "paged-v1"
  const page = useMessagePages(
    {
      view: history ? "history" : (filter as "pending" | "unhandled" | "all"),
      archived: history ? archiveFilter === "archived" : false,
      source_id: sourceFilter === "all" ? undefined : sourceFilter,
      search: query.trim() || undefined,
    },
    remote && ready && !snapshot.history_lock.locked,
    contentVersion ?? 0
  )
  const jobs = useMemo(
    () =>
      remote
        ? page.items
        : snapshot.jobs
            .filter((job) => {
              if (
                job.deleted ||
                (history &&
                  Boolean(job.archived) !== (archiveFilter === "archived")) ||
                (!history && job.archived)
              )
                return false
              if (
                sourceFilter !== "all" &&
                job.source_id !== sourceFilter &&
                !snapshot.events.some(
                  (event) =>
                    job.event_ids.includes(event.id) &&
                    event.source_id === sourceFilter
                )
              )
                return false
              if (history && !historyStates.has(job.status)) return false
              if (!history && filter === "pending" && !isUnspoken(job))
                return false
              if (!history && filter === "unhandled" && job.handled)
                return false
              return `${job.title} ${job.text} ${job.original_text} ${job.source_name} ${snapshot.events
                .filter((event) => job.event_ids.includes(event.id))
                .map((event) => `${event.title} ${event.body}`)
                .join(" ")}`
                .toLowerCase()
                .includes(query.trim().toLowerCase())
            })
            .sort((a, b) => b.created_at - a.created_at),
    [
      remote,
      page.items,
      snapshot.jobs,
      snapshot.events,
      history,
      filter,
      query,
      sourceFilter,
      archiveFilter,
    ]
  )
  const scope = JSON.stringify([
    history,
    filter,
    archiveFilter,
    sourceFilter,
    query,
  ])
  const [selection, setSelection] = useState<{ scope: string; ids: string[] }>({
    scope,
    ids: [],
  })
  const [selecting, setSelecting] = useState(false)
  const [deleteIds, setDeleteIds] = useState<string[] | null>(null)
  const [batchReport, setBatchReport] = useState<{
    scope: string
    action: BatchAction
    succeeded: number
    errors: { title: string; error: string }[]
    failed: boolean
  } | null>(null)
  if (selection.scope !== scope) {
    setSelection({ scope, ids: [] })
    setDeleteIds(null)
    if (remote) {
      setSelectedId(null)
      setDetailOpen(false)
    }
  }
  const chosen = jobs.filter(
    (job) => selection.scope === scope && selection.ids.includes(job.id)
  )
  const batchBusy = pending.has("job-batch")
  const allChosen = jobs.length > 0 && chosen.length === jobs.length
  const choose = (id: string, checked: boolean) =>
    setSelection((current) => ({
      scope,
      ids: checked
        ? [...new Set([...current.ids, id])]
        : current.ids.filter((value) => value !== id),
    }))
  const runBatch = (action: BatchAction, ids = chosen.map((job) => job.id)) => {
    if (batchBusy || !ids.length) return
    setDeleteIds(null)
    void perform("job-batch", async () => {
      const result = await executeBatch(ids, action, api.job)
      setSelection({ scope, ids: result.failed.map((item) => item.id) })
      const labels = {
        handled: t("标记已处理"),
        skip: t("跳过"),
        archive: t("归档"),
        restore: t("恢复"),
        delete: t("删除"),
      }
      const message = t("{0}：{1} 条成功，{2} 条失败。{3}", [
        labels[action],
        result.succeeded.length,
        result.failed.length,
        result.failed.length ? t("失败记录仍被选中，可检查后重试。") : "",
      ])
      setBatchReport({
        scope,
        action,
        succeeded: result.succeeded.length,
        errors: result.failed.map((item) => ({
          title: jobs.find((job) => job.id === item.id)?.title ?? "",
          error: item.error,
        })),
        failed: result.failed.length > 0,
      })
      if (result.failed.length) {
        await refresh()
        throw new Error(message)
      }
    })
  }
  const batchButton = (action: BatchAction, label: string) => (
    <Button
      key={action}
      variant={action === "delete" ? "destructive" : "outline"}
      size="sm"
      disabled={
        batchBusy ||
        !chosen.length ||
        chosen.some(
          (job) => !canBatch(job, action) || pending.has(`job:${job.id}`)
        )
      }
      onClick={() =>
        action === "delete"
          ? setDeleteIds(chosen.map((job) => job.id))
          : runBatch(action)
      }
    >
      {label}
    </Button>
  )
  const selected =
    jobs.find((job) => job.id === selectedId) ??
    (initialJobId && selectedId === initialJobId
      ? undefined
      : narrow
        ? undefined
        : jobs[0])
  const detailId = remote
    ? (selectedId ?? (!narrow ? jobs[0]?.id : null) ?? null)
    : (selected?.id ?? null)
  if (!history && !initialJobId && !snapshot.settings.onboarding_completed)
    return <Welcome navigate={navigate} onSetupStart={onSetupStart} />
  return (
    <div className={cn("inbox-view", history && "history-view")}>
      <div className="inbox-tools">
        <Button
          variant="outline"
          size="sm"
          disabled={batchBusy}
          onClick={() => {
            setSelecting(!selecting)
            setSelection({ scope, ids: [] })
            setBatchReport(null)
          }}
        >
          {selecting ? t("退出选择") : t("批量选择")}
        </Button>
        {history ? (
          <ToggleGroup
            type="single"
            value={archiveFilter}
            onValueChange={(value) => {
              if (value && !batchBusy) setArchiveFilter(value)
            }}
            variant="default"
            className="reading-segment"
            spacing={0}
            size="sm"
            aria-label={t("记录范围")}
          >
            <ToggleGroupItem value="active">{t("播报记录")}</ToggleGroupItem>
            <ToggleGroupItem value="archived">{t("已归档")}</ToggleGroupItem>
          </ToggleGroup>
        ) : (
          <ToggleGroup
            type="single"
            value={filter}
            onValueChange={(value) => {
              if (value && !batchBusy) setFilter(value)
            }}
            variant="outline"
            size="sm"
            aria-label={t("消息筛选")}
          >
            <ToggleGroupItem value="pending">{t("待播")}</ToggleGroupItem>
            <ToggleGroupItem value="unhandled">{t("未处理")}</ToggleGroupItem>
            <ToggleGroupItem value="all">{t("全部")}</ToggleGroupItem>
          </ToggleGroup>
        )}
        <Select
          value={sourceFilter}
          onValueChange={setSourceFilter}
          disabled={batchBusy}
        >
          <SelectTrigger aria-label={t("按来源筛选")} className="max-w-40">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectGroup>
              <SelectItem value="all">{t("全部来源")}</SelectItem>
              {snapshot.sources.map((source) => (
                <SelectItem key={source.id} value={source.id}>
                  {source.name}
                </SelectItem>
              ))}
            </SelectGroup>
          </SelectContent>
        </Select>
        <div className="inbox-search">
          <label
            className="sr-only"
            htmlFor={`search-${history ? "history" : "inbox"}`}
          >
            {t("搜索消息")}
          </label>
          <Input
            id={`search-${history ? "history" : "inbox"}`}
            value={query}
            disabled={batchBusy}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={t("搜索消息或来源…")}
            type="search"
            maxLength={256}
          />
        </div>
      </div>
      {selecting && (
        <div className="batch-tools" aria-label={t("批量操作")}>
          <label className="inline-flex items-center gap-2 text-sm">
            <Checkbox
              aria-label={t("全选当前展示的 {0} 条记录", [jobs.length])}
              checked={
                allChosen ? true : chosen.length ? "indeterminate" : false
              }
              disabled={batchBusy || jobs.length === 0}
              onCheckedChange={(value) =>
                setSelection({
                  scope,
                  ids: value === true ? jobs.map((job) => job.id) : [],
                })
              }
            />
            {t("全选当前展示结果（{0} 条）", [jobs.length])}
          </label>
          <span className="text-sm" aria-live="polite">
            {t("已选 {0} 条", [chosen.length])}
          </span>
          <Button
            variant="ghost"
            size="sm"
            disabled={batchBusy || !chosen.length}
            onClick={() => setSelection({ scope, ids: [] })}
          >
            {t("取消选择")}
          </Button>
          {history ? (
            <>
              {archiveFilter === "archived"
                ? batchButton("restore", t("批量恢复"))
                : batchButton("archive", t("批量归档"))}
              {batchButton("delete", t("批量删除"))}
            </>
          ) : (
            <>
              {batchButton("handled", t("批量标记已处理"))}
              {batchButton("skip", t("批量跳过"))}
            </>
          )}
          {batchBusy && (
            <span role="status" className="text-sm">
              {t("正在逐条处理…")}
            </span>
          )}
        </div>
      )}
      {batchReport?.scope === scope && (
        <Alert variant={batchReport.failed ? "destructive" : "default"}>
          <AlertDescription>
            {t("{0}：{1} 条成功，{2} 条失败。{3}", [
              {
                handled: t("标记已处理"),
                skip: t("跳过"),
                archive: t("归档"),
                restore: t("恢复"),
                delete: t("删除"),
              }[batchReport.action],
              batchReport.succeeded,
              batchReport.errors.length,
              batchReport.failed ? t("失败记录仍被选中，可检查后重试。") : "",
            ])}
            {batchReport.errors.slice(0, 3).map((item, index) => (
              <p key={index}>
                {item.title || t("记录")}: {systemText(item.error)}
              </p>
            ))}
          </AlertDescription>
        </Alert>
      )}
      <Dialog
        open={deleteIds !== null}
        onOpenChange={(open) => {
          if (!open) setDeleteIds(null)
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>
              {t("删除选中的 {0} 条记录？", [deleteIds?.length ?? 0])}
            </DialogTitle>
            <DialogDescription>
              {t(
                "删除本次选中的记录及其关联播放记录，不包含筛选外记录。关联重播会停止；原始邮件不会重新入队，界面无法恢复。"
              )}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => setDeleteIds(null)}>
              {t("保留记录")}
            </Button>
            <Button
              variant="destructive"
              disabled={batchBusy}
              onClick={() => runBatch("delete", deleteIds ?? [])}
            >
              {t("删除选中的 {0} 条记录", [deleteIds?.length ?? 0])}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      {remote && !jobs.length && (page.busy || page.error || page.next) ? (
        <div className="p-5">
          {page.busy ? (
            <p role="status">{t("正在读取消息…")}</p>
          ) : page.error ? (
            <Alert variant="destructive">
              <AlertDescription role="alert">
                {page.error}
                <Button variant="outline" onClick={() => void page.reload()}>
                  {t("重试")}
                </Button>
              </AlertDescription>
            </Alert>
          ) : (
            <BusyButton variant="outline" onClick={() => void page.loadMore()}>
              {t("继续查找消息")}
            </BusyButton>
          )}
        </div>
      ) : jobs.length === 0 ? (
        <Empty className="empty-panel">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              {query ? <Search /> : history ? <Archive /> : <Inbox />}
            </EmptyMedia>
            <EmptyTitle>
              {query
                ? t("没有找到匹配的消息")
                : history
                  ? t("还没有播报记录")
                  : t("现在没有待播消息")}
            </EmptyTitle>
            <EmptyDescription>
              {query
                ? t("试试其他关键词，或清空搜索查看全部。")
                : history
                  ? t("每次播放、失败或中断，都会在这里留下记录。")
                  : t("连接通知、邮箱或外部应用后，新的消息会出现在这里。")}
            </EmptyDescription>
          </EmptyHeader>
          {query ? (
            <Button variant="outline" onClick={() => setQuery("")}>
              {t("清空搜索")}
            </Button>
          ) : (
            !history && (
              <Button variant="outline" onClick={() => navigate("connections")}>
                {t("管理消息接入")}
                <ArrowRight data-icon="inline-end" />
              </Button>
            )
          )}
        </Empty>
      ) : (
        <div className="inbox-split">
          <div className="message-list">
            <div className="message-list-caption">
              <span>{history ? t("播报记录") : t("消息")}</span>
              <span>{t("{0} 条", [jobs.length])}</span>
            </div>
            {jobs.map((job) => (
              <div
                key={job.id}
                className="message-row-wrapper"
                data-current={detailId === job.id}
                data-selected={
                  selecting && chosen.some((item) => item.id === job.id)
                }
              >
                <button
                  className={cn(
                    "message-row",
                    history && "message-row-history"
                  )}
                  aria-current={detailId === job.id ? "true" : undefined}
                  onClick={(event) => {
                    detailOrigin.current = event.currentTarget
                    setSelectedId(job.id)
                    setDetailOpen(true)
                  }}
                >
                  <span className="message-row-meta">
                    <SourceIcon sourceId={job.source_id} />
                    <span>{job.source_name}</span>
                    {history && (
                      <Badge
                        variant={
                          job.status === "failed" ? "destructive" : "outline"
                        }
                      >
                        {summaryFeedback(job)?.label || statusLabel(job.status)}
                      </Badge>
                    )}
                    <time dateTime={new Date(job.created_at).toISOString()}>
                      {relativeTime(job.created_at)}
                    </time>
                  </span>
                  <span className="message-row-title">
                    {jobTitle(
                      (job.presentation_count ??
                        job.mail_presentations?.length) === 1 &&
                        job.output_language ===
                          snapshot.settings.output_language
                        ? job.mail_presentations?.[0]?.title || job.title
                        : job.title,
                      job.kind
                    )}
                  </span>
                  {(job.member_count ?? job.event_ids.length) > 1 && (
                    <span className="text-xs text-muted-foreground">
                      {t("已合并 · {0} 条原始消息", [
                        job.member_count ?? job.event_ids.length,
                      ])}
                    </span>
                  )}
                  {query.trim() && (
                    <span className="message-row-preview">
                      {job.search_excerpt
                        ? `${t("记录命中")}：${job.search_excerpt}`
                        : searchSnippet(job, snapshot.events, query)}
                    </span>
                  )}
                  {history && job.handled && (
                    <span className="connection-state">
                      <CheckCheck />
                      {t("已处理")}
                    </span>
                  )}
                  {!history && (
                    <>
                      <span className="message-row-preview">
                        {job.text || job.original_text}
                      </span>
                      <span className="flex items-center gap-2">
                        <Badge
                          variant={
                            job.status === "failed" ? "destructive" : "outline"
                          }
                        >
                          {summaryFeedback(job)?.label ||
                            statusLabel(job.status)}
                        </Badge>
                        {job.handled ? (
                          <span className="connection-state">
                            <CheckCheck />
                            {t("已处理")}
                          </span>
                        ) : (
                          job.wait_reason && (
                            <span className="connection-state">
                              <Clock3 />
                              {summaryFeedback(job)?.waitingLabel ||
                                reasonLabel(job.wait_reason)}
                            </span>
                          )
                        )}
                      </span>
                    </>
                  )}
                </button>
                {selecting && (
                  <label
                    className="message-row-select"
                    htmlFor={`select-${job.id}`}
                  >
                    <Checkbox
                      id={`select-${job.id}`}
                      aria-label={t("选择记录：{0}", [
                        jobTitle(
                          (job.presentation_count ??
                            job.mail_presentations?.length) === 1 &&
                            job.output_language ===
                              snapshot.settings.output_language
                            ? job.mail_presentations?.[0]?.title || job.title
                            : job.title,
                          job.kind
                        ),
                      ])}
                      checked={chosen.some((item) => item.id === job.id)}
                      disabled={batchBusy}
                      onCheckedChange={(value) =>
                        choose(job.id, value === true)
                      }
                    />
                  </label>
                )}
              </div>
            ))}
            {remote && page.next && (
              <BusyButton
                className="m-4"
                variant="outline"
                busy={page.busy}
                onClick={() => void page.loadMore()}
              >
                {t("加载更多")}
              </BusyButton>
            )}
          </div>
          <div className="desktop-detail">
            {!narrow &&
              (remote
                ? detailId && (
                    <RemoteDetail
                      key={detailId}
                      id={detailId}
                      history={history}
                    />
                  )
                : selected && (
                    <Detail
                      key={selected.id}
                      job={selected}
                      history={history}
                    />
                  ))}
          </div>
        </div>
      )}
      {remote && jobs.length > 0 && page.error && (
        <Alert variant="destructive">
          <AlertDescription role="alert">
            {page.error}
            <Button variant="outline" onClick={() => void page.reload()}>
              {t("重试")}
            </Button>
          </AlertDescription>
        </Alert>
      )}
      {remote && !jobs.length && !narrow && detailId && (
        <RemoteDetail id={detailId} history={history} />
      )}
      {narrow && (
        <Sheet
          open={detailOpen && Boolean(detailId)}
          onOpenChange={setDetailOpen}
        >
          <SheetContent
            className="mobile-detail-sheet w-full overflow-auto sm:max-w-lg"
            onCloseAutoFocus={(event) => {
              if (detailOrigin.current?.isConnected) {
                event.preventDefault()
                detailOrigin.current.focus({ preventScroll: true })
              }
            }}
          >
            <SheetHeader>
              <SheetTitle>{t("消息详情")}</SheetTitle>
              <SheetDescription>
                {t("查看原文、播放或标记处理。")}
              </SheetDescription>
            </SheetHeader>
            {remote
              ? detailId && (
                  <RemoteDetail
                    key={detailId}
                    id={detailId}
                    history={history}
                  />
                )
              : selected && (
                  <Detail key={selected.id} job={selected} history={history} />
                )}
          </SheetContent>
        </Sheet>
      )}
    </div>
  )
}
