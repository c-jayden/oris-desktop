// Show queued messages, their original text, and actions for one selected job.
import { useEffect, useMemo, useState } from "react"
import {
  Archive,
  ArrowRight,
  Check,
  CheckCheck,
  CircleAlert,
  Clock3,
  Inbox,
  LockKeyhole,
  LoaderCircle,
  Mail,
  Play,
  Radio,
  RotateCcw,
  Search,
  SkipForward,
  Webhook,
} from "lucide-react"
import { api, type Job, type JobAction } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import {
  fullTime,
  jobTitle,
  reasonLabel,
  relativeTime,
  statusLabel,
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
import { BusyButton } from "@/components/oris/form-controls"

const queuedStates = new Set([
  "pending_summary",
  "queued",
  "synthesizing",
  "playing",
  "paused",
])
const historyStates = new Set([
  "completed",
  "failed",
  "interrupted",
  "skipped",
  "expired",
  "cancelled",
])

// Guide voice and source setup after the separate required permission screen.
export function Welcome({
  navigate,
  onSetupStart,
}: {
  navigate: (page: string, section?: string) => void
  onSetupStart?: (index: number) => void
}) {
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
          <h2>在你需要时，轻声提醒。</h2>
          <p>
            把消息交给 ORIS。离开时替你留好，回来后，把值得关注的事情说给你听。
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
            继续配置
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
          {nextStep ? "先进入收件箱" : "完成设置，进入收件箱"}
        </BusyButton>
      </div>
    </div>
  )
}

function SourceIcon({ sourceId }: { sourceId: string }) {
  const { snapshot } = useWorkspace()
  const kind = snapshot.sources.find((source) => source.id === sourceId)?.kind
  return kind === "mail" ? (
    <Mail />
  ) : kind === "notification" ? (
    <Radio />
  ) : (
    <Webhook />
  )
}

// Show the selected job and require confirmation for manual private playback.
function Detail({ job }: { job: Job }) {
  const { snapshot, perform, pending, confirm } = useWorkspace()
  const [activeAction, setActiveAction] = useState<{
    id: string
    action: JobAction
  } | null>(null)
  const jobBusy = pending.has(`job:${job.id}`)
  const isBusy = (action: JobAction) =>
    jobBusy && activeAction?.id === job.id && activeAction.action === action
  const doAction = (action: JobAction) => {
    if (
      (action === "play" || action === "replay") &&
      job.sensitivity === "private"
    ) {
      confirm({
        title: "播放这条私密消息？",
        description:
          "请确认周围适合外放。这次确认仅用于当前消息，不会持续跳过身份检查；锁屏后仍会停止。",
        label: "确认并播放",
        onConfirm: () => api.job(job.id, action, true),
      })
    } else {
      if (jobBusy) return
      setActiveAction({ id: job.id, action })
      void perform(`job:${job.id}`, () => api.job(job.id, action)).finally(
        () => {
          // Switching to another message must not clear its newer action state.
          setActiveAction((current) =>
            current?.id === job.id && current.action === action ? null : current
          )
        }
      )
    }
  }
  const events = snapshot.events.filter((event) =>
    job.event_ids.includes(event.id)
  )
  const isDone = historyStates.has(job.status) || job.handled
  return (
    <article className="message-detail">
      <div className="flex flex-wrap items-center gap-2">
        <Badge variant="secondary">{statusLabel(job.status)}</Badge>
        {job.sensitivity === "private" && (
          <Badge variant="outline">
            <LockKeyhole data-icon="inline-start" />
            私密
          </Badge>
        )}
        {job.priority === "urgent" && <Badge variant="destructive">优先</Badge>}
        {job.handled && (
          <Badge variant="outline">
            <CheckCheck data-icon="inline-start" />
            已处理
          </Badge>
        )}
      </div>
      <div>
        <h2 className="detail-heading">{jobTitle(job.title)}</h2>
        <p className="page-subtitle">
          {job.source_name} · {fullTime(job.created_at)}
        </p>
      </div>
      {(job.wait_reason || job.error) && (
        <Alert variant={job.error ? "destructive" : "default"}>
          <CircleAlert />
          <AlertDescription>
            {job.error || reasonLabel(job.wait_reason)}
          </AlertDescription>
        </Alert>
      )}
      <div>
        <p className="detail-label">
          {job.kind === "speak" ? "播报文本" : "消息摘要"}
        </p>
        <p className="detail-content">
          {job.text ||
            (job.status === "pending_summary"
              ? "消息正在等待合并与整理。"
              : "尚未生成摘要。")}
        </p>
      </div>
      <div className="detail-actions">
        {job.status === "failed" ? (
          <Button
            disabled={jobBusy}
            aria-busy={isBusy("retry")}
            onClick={() => doAction("retry")}
          >
            {isBusy("retry") ? (
              <LoaderCircle className="animate-spin" data-icon="inline-start" />
            ) : (
              <RotateCcw data-icon="inline-start" />
            )}
            重试
          </Button>
        ) : (
          <Button
            disabled={
              jobBusy ||
              snapshot.presence.locked ||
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
            {isDone ? "重新播放" : "现在播放"}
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
          {job.handled ? "标记未处理" : "标记已处理"}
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
            跳过
          </Button>
        )}
      </div>
      {job.kind !== "speak" && (
        <div>
          <p className="detail-label">
            原始消息{events.length > 1 ? ` · ${events.length} 条` : ""}
          </p>
          {events.length ? (
            events.map((event) => (
              <div key={event.id} className="mb-4">
                <p className="detail-original">
                  {event.title && `${event.title}\n`}
                  {event.body}
                </p>
                <p className="form-hint mt-2">{fullTime(event.created_at)}</p>
              </div>
            ))
          ) : (
            <p className="detail-original">
              {job.original_text || "原始消息已按保留期限清理。"}
            </p>
          )}
        </div>
      )}
      <p className="detail-footnote">
        播报完成只代表声音播放完毕。确认事情处理完后，请单独标记“已处理”。
        {job.expires_at && (
          <>
            <br />
            {fullTime(job.expires_at)} 后不再自动播报。
          </>
        )}
      </p>
    </article>
  )
}

// Reuse the message view for the inbox and playback history with different filters.
export function InboxPage({
  history = false,
  navigate,
  onSetupStart,
}: {
  history?: boolean
  navigate: (page: string, section?: string) => void
  onSetupStart?: (index: number) => void
}) {
  const { snapshot } = useWorkspace()
  const [filter, setFilter] = useState("pending")
  const [sourceFilter, setSourceFilter] = useState("all")
  const [query, setQuery] = useState("")
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [detailOpen, setDetailOpen] = useState(false)
  const [narrow, setNarrow] = useState(
    () => window.matchMedia("(max-width: 1000px)").matches
  )
  useEffect(() => {
    const media = window.matchMedia("(max-width: 1000px)")
    const update = () => setNarrow(media.matches)
    media.addEventListener("change", update)
    return () => media.removeEventListener("change", update)
  }, [])
  const jobs = useMemo(
    () =>
      snapshot.jobs
        .filter((job) => {
          if (sourceFilter !== "all" && job.source_id !== sourceFilter)
            return false
          if (history && !historyStates.has(job.status)) return false
          if (!history && filter === "pending" && job.handled) return false
          if (!history && filter === "queued" && !queuedStates.has(job.status))
            return false
          return `${job.title} ${job.text} ${job.source_name}`
            .toLowerCase()
            .includes(query.trim().toLowerCase())
        })
        .sort((a, b) => b.created_at - a.created_at),
    [snapshot.jobs, history, filter, query, sourceFilter]
  )
  const selected =
    jobs.find((job) => job.id === selectedId) ?? (narrow ? undefined : jobs[0])
  if (!history && !snapshot.settings.onboarding_completed)
    return <Welcome navigate={navigate} onSetupStart={onSetupStart} />
  return (
    <div className="inbox-view">
      <div className="inbox-tools">
        {history ? (
          <span className="text-xs text-muted-foreground">
            保留最近 {snapshot.settings.retention_days} 天的播报记录
          </span>
        ) : (
          <ToggleGroup
            type="single"
            value={filter}
            onValueChange={(value) => {
              if (value) setFilter(value)
            }}
            variant="outline"
            size="sm"
            aria-label="消息筛选"
          >
            <ToggleGroupItem value="pending">待处理</ToggleGroupItem>
            <ToggleGroupItem value="queued">待播</ToggleGroupItem>
            <ToggleGroupItem value="all">全部</ToggleGroupItem>
          </ToggleGroup>
        )}
        <Select value={sourceFilter} onValueChange={setSourceFilter}>
          <SelectTrigger aria-label="按来源筛选" className="max-w-40">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectGroup>
              <SelectItem value="all">全部来源</SelectItem>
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
            搜索消息
          </label>
          <Input
            id={`search-${history ? "history" : "inbox"}`}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="搜索消息或来源…"
            type="search"
          />
        </div>
      </div>
      {jobs.length === 0 ? (
        <Empty className="empty-panel">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              {query ? <Search /> : history ? <Archive /> : <Inbox />}
            </EmptyMedia>
            <EmptyTitle>
              {query
                ? "没有找到匹配的消息"
                : history
                  ? "还没有播报记录"
                  : "现在没有待处理消息"}
            </EmptyTitle>
            <EmptyDescription>
              {query
                ? "试试其他关键词，或清空搜索查看全部。"
                : history
                  ? "每次播放、失败或中断，都会在这里留下记录。"
                  : "连接通知、邮箱或外部应用后，新的消息会出现在这里。"}
            </EmptyDescription>
          </EmptyHeader>
          {query ? (
            <Button variant="outline" onClick={() => setQuery("")}>
              清空搜索
            </Button>
          ) : (
            !history && (
              <Button variant="outline" onClick={() => navigate("connections")}>
                管理消息接入
                <ArrowRight data-icon="inline-end" />
              </Button>
            )
          )}
        </Empty>
      ) : (
        <div className="inbox-split">
          <div className="message-list">
            <div className="message-list-caption">
              <span>{history ? "播报记录" : "消息"}</span>
              <span>{jobs.length} 条</span>
            </div>
            {jobs.map((job) => (
              <button
                key={job.id}
                className={cn("message-row", history && "message-row-history")}
                aria-pressed={selected?.id === job.id}
                onClick={() => {
                  setSelectedId(job.id)
                  setDetailOpen(true)
                }}
              >
                <span className="message-row-meta">
                  <SourceIcon sourceId={job.source_id} />
                  <span>{job.source_name}</span>
                  {job.sensitivity === "private" && (
                    <LockKeyhole aria-label="私密" />
                  )}
                  {history && (
                    <Badge
                      variant={
                        job.status === "failed" ? "destructive" : "outline"
                      }
                    >
                      {statusLabel(job.status)}
                    </Badge>
                  )}
                  <time dateTime={new Date(job.created_at).toISOString()}>
                    {relativeTime(job.created_at)}
                  </time>
                </span>
                <span className="message-row-title">{jobTitle(job.title)}</span>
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
                        {statusLabel(job.status)}
                      </Badge>
                      {job.handled ? (
                        <span className="connection-state">
                          <CheckCheck />
                          已处理
                        </span>
                      ) : (
                        job.wait_reason && (
                          <span className="connection-state">
                            <Clock3 />
                            {reasonLabel(job.wait_reason)}
                          </span>
                        )
                      )}
                    </span>
                  </>
                )}
              </button>
            ))}
          </div>
          <div className="desktop-detail">
            {selected && <Detail job={selected} />}
          </div>
        </div>
      )}
      {narrow && (
        <Sheet
          open={detailOpen && Boolean(selected)}
          onOpenChange={setDetailOpen}
        >
          <SheetContent className="mobile-detail-sheet w-full overflow-auto sm:max-w-lg">
            <SheetHeader>
              <SheetTitle>消息详情</SheetTitle>
              <SheetDescription>查看原文、播放或标记处理。</SheetDescription>
            </SheetHeader>
            {selected && <Detail job={selected} />}
          </SheetContent>
        </Sheet>
      )}
    </div>
  )
}
