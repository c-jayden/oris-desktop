import { Detail } from "@/components/oris/inbox-detail"
import { systemText, t } from "@/lib/i18n"
import { summaryFeedback } from "@/lib/summary-state"
import { useLanguage } from "@/lib/use-language"
// Show queued messages, their original text, and actions for one selected job.
import { BusyButton } from "@/components/oris/form-controls"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Checkbox } from "@/components/ui/checkbox"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty"
import { Input } from "@/components/ui/input"
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select"
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import { api, type Job } from "@/lib/api"
import { canBatch, executeBatch, type BatchAction } from "@/lib/batch-jobs"
import { useMessagePages } from "@/lib/message-pages"
import {
  isUnspoken,
  jobTitle,
  reasonLabel,
  relativeTime,
  statusLabel,
} from "@/lib/presentation"
import { cn } from "@/lib/utils"
import { useWorkspace } from "@/lib/workspace"
import {
  Archive,
  ArrowRight,
  CheckCheck,
  Clock3,
  Inbox,
  Search,
} from "lucide-react"
import { useEffect, useMemo, useRef, useState } from "react"

import { historyStates } from "@/lib/presentation"

import { RemoteDetail } from "@/components/oris/inbox-remote-detail"
import { Welcome } from "@/components/oris/inbox-welcome"
import { SourceIcon } from "@/components/oris/source-icon"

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
