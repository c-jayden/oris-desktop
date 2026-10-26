import { ExpandableBody } from "@/components/oris/expandable-body"
import { NotificationOriginals } from "@/components/oris/notification-originals"
import { MailReader } from "@/components/oris/mail-reader"
import { ReadingPoints } from "@/components/oris/reading-points"
import { systemText, t } from "@/lib/i18n"
import { summaryFeedback } from "@/lib/summary-state"
import { useLanguage } from "@/lib/use-language"
// Render one job with its preparation state, playback actions and inspectable original evidence.
import { BusyButton } from "@/components/oris/form-controls"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import { api, type EventRecord, type Job, type JobAction } from "@/lib/api"
import {
  errorText,
  fullTime,
  messageTitle,
  reasonLabel,
  statusLabel,
} from "@/lib/presentation"
import { useWorkspace } from "@/lib/workspace"
import {
  Archive,
  CheckCheck,
  CircleAlert,
  LoaderCircle,
  Play,
  RotateCcw,
  SkipForward,
  Trash2,
} from "lucide-react"
import { useRef, useState } from "react"

import { historyStates } from "@/lib/presentation"

export function Detail({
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
  const events = (
    loadedEvents
      ? [
          ...loadedEvents,
          ...extraEvidence.filter(
            (event) => !loadedEvents.some((item) => item.id === event.id)
          ),
        ]
      : snapshot.events.filter((event) => job.event_ids.includes(event.id))
  )
    .slice()
    .sort((a, b) => a.created_at - b.created_at)
  const senderOnly = snapshot.sources.some(
    (source) =>
      source.kind === "notification" &&
      source.config.sender_only === true &&
      (source.id === job.source_id ||
        events.some((event) => event.source_id === source.id))
  )
  const isNotification =
    job.kind === "event" &&
    (snapshot.sources.some(
      (source) => source.id === job.source_id && source.kind === "notification"
    ) ||
      job.summary_mode === "notification_sender" ||
      (events.length > 0 &&
        events.every((event) => event.source_kind === "notification")))
  const notificationOriginals =
    isNotification ||
    (job.kind === "briefing" &&
      events.length > 0 &&
      events.every((event) => event.source_kind === "notification"))
  const title = messageTitle(
    job,
    snapshot.sources,
    snapshot.settings.output_language
  )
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
        <h2 className="detail-heading">{title}</h2>
        <p className="page-subtitle">
          {!isNotification && `${job.source_name} · `}
          {fullTime(job.created_at)}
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
          {job.summary_mode === "timeline"
            ? t("返回简报 · 按时间播报")
            : job.summary_mode === "notification_sender"
              ? t("仅播报发件人")
              : job.kind === "speak"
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
              (senderOnly &&
                !["notification_sender", "timeline"].includes(
                  job.summary_mode ?? ""
                )) ||
              playbackActive ||
              snapshot.presence.locked ||
              !job.text.trim() ||
              job.status === "playing" ||
              job.status === "pending_summary" ||
              job.status === "synthesizing"
            }
            title={
              senderOnly &&
              !["notification_sender", "timeline"].includes(
                job.summary_mode ?? ""
              )
                ? t("此应用仅播报发件人，不朗读正文。")
                : undefined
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
              senderOnly ||
              jobBusy ||
              snapshot.presence.locked ||
              !(job.original_available ?? Boolean(job.original_text.trim())) ||
              job.status === "playing" ||
              job.status === "synthesizing"
            }
            aria-busy={isBusy("play_original")}
            title={
              senderOnly ? t("此应用仅播报发件人，不朗读正文。") : undefined
            }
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
      {!senderOnly &&
        job.content?.stage === "ready" &&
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
              {title}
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
        (notificationOriginals ? (
          <NotificationOriginals
            showIdentity={!isNotification}
            events={events.map((event) => ({
              ...event,
              body: sourceBody(event),
            }))}
            fallbackText={job.original_text}
            paging={paging}
          />
        ) : events.length ? (
          <div className="reading-sources">
            {events.map((event) => (
              <div
                key={event.id + ":" + (job.content?.input_key ?? "")}
                data-original-event={
                  event.source_kind === "notification" ? undefined : event.id
                }
              >
                {event.source_kind === "notification" ? (
                  <NotificationOriginals
                    events={[{ ...event, body: sourceBody(event) }]}
                    fallbackText=""
                    showIdentity
                  />
                ) : (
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
                    date={
                      originals[event.id]?.date ||
                      event.mail_date ||
                      (event.source_kind === "notification"
                        ? new Date(event.created_at).toISOString()
                        : undefined)
                    }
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
                )}
              </div>
            ))}
          </div>
        ) : (
          <ExpandableBody
            text={job.original_text || t("原始消息已按保留期限清理。")}
            label={t("原始消息")}
          />
        ))}
      {!notificationOriginals && paging?.sources && (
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
