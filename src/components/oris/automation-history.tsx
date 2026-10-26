// Page through script runs and load full output only when a run is expanded.
import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { useCallback, useEffect, useRef, useState } from "react"
import { api, type AutomationRun } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { runStatus, sortRuns } from "@/lib/automation-runs"
import { fullTime } from "@/lib/presentation"
import { Button } from "@/components/ui/button"
import { Badge } from "@/components/ui/badge"
import { BusyButton } from "./form-controls"
import {
  Sheet,
  SheetTrigger,
  SheetContent,
  SheetHeader,
  SheetTitle,
  SheetDescription,
  SheetFooter,
} from "@/components/ui/sheet"
import { InfoSheet } from "./info-sheet"

function RunOutput({ run }: { run: AutomationRun }) {
  const { snapshot, contentVersion } = useWorkspace()
  const remote = snapshot.query_contract === "paged-v1"
  const [detail, setDetail] = useState<AutomationRun | null>(null)
  const [error, setError] = useState("")
  const [attempt, setAttempt] = useState(0)
  useEffect(() => {
    let active = true
    if (remote)
      void api
        .automationRun(run.id)
        .then((value) => {
          if (active) {
            setDetail(value)
            setError("")
          }
        })
        .catch(() => {
          if (active) {
            setDetail(null)
            setError(t("无法读取执行历史，请重试。"))
          }
        })
    return () => {
      active = false
    }
  }, [remote, run.id, contentVersion, attempt])
  const current = remote ? detail : run
  if (error)
    return (
      <div role="alert">
        {error}
        <Button
          variant="outline"
          onClick={() => setAttempt((value) => value + 1)}
        >
          {t("重试")}
        </Button>
      </div>
    )
  if (!current) return <p role="status">{t("正在读取执行记录…")}</p>
  const status = runStatus(current)
  return (
    <pre className="code-block break-words whitespace-pre-wrap">
      {[
        status.description ? t(status.description) : systemText(current.error),
        current.output,
      ]
        .filter(Boolean)
        .join("\n\n") ||
        (current.finished_at === null
          ? t("执行中，尚无输出。")
          : t("程序没有输出文本。"))}
    </pre>
  )
}

export function AutomationRunRow({
  run,
  onInspect,
}: {
  run: AutomationRun
  onInspect?: () => void
}) {
  useLanguage()
  const status = runStatus(run)

  return (
    <div className="border-b border-border py-4">
      <div className="flex items-center gap-3">
        <div className="min-w-0 flex-1">
          <p className="text-sm break-words">{run.rule_name}</p>
          <p className="form-hint">{fullTime(run.started_at)}</p>
        </div>
        <Badge variant={status.variant}>{t(status.label)}</Badge>
        {onInspect ? (
          <Button
            data-run-detail={run.id}
            variant="ghost"
            size="sm"
            onClick={onInspect}
          >
            {t("详情")}
          </Button>
        ) : (
          <InfoSheet
            title={run.rule_name}
            description={fullTime(run.started_at)}
            trigger={
              <Button variant="ghost" size="sm">
                {t("详情")}
              </Button>
            }
          >
            <RunOutput run={run} />
          </InfoSheet>
        )}
      </div>
    </div>
  )
}

function HistoryContent() {
  useLanguage()

  const { snapshot } = useWorkspace()
  const [inspected, setInspected] = useState<string | null>(null)
  const listScroll = useRef(0)
  const bodyRef = useRef<HTMLDivElement>(null)
  const backRef = useRef<HTMLButtonElement>(null)
  const [items, setItems] = useState<AutomationRun[]>([])
  const [cursor, setCursor] = useState<[number, string] | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const mounted = useRef(false)
  const inFlight = useRef(false)
  const load = useCallback(async (next: [number, string] | null) => {
    if (inFlight.current) return
    inFlight.current = true
    setBusy(true)
    setError("")
    try {
      const page = await api.automationRuns(next)
      if (mounted.current) {
        setItems((old) =>
          Array.from(
            new Map(
              [...(next ? old : []), ...page.items].map((item) => [
                item.id,
                item,
              ])
            ).values()
          )
        )
        setCursor(page.next_cursor)
      }
    } catch {
      if (mounted.current) setError(t("无法读取执行历史，请重试。"))
    } finally {
      inFlight.current = false
      if (mounted.current) setBusy(false)
    }
  }, [])
  useEffect(() => {
    mounted.current = true
    let active = true
    queueMicrotask(() => {
      if (active) void load(null)
    })
    return () => {
      active = false
      mounted.current = false
    }
  }, [load])
  const live = new Map(snapshot.automation_runs.map((run) => [run.id, run]))
  const selected = items
    .map((run) => live.get(run.id) ?? run)
    .find((run) => run.id === inspected)
  return (
    <SheetContent className="info-sheet">
      <SheetHeader>
        <SheetTitle>{t("全部执行历史")}</SheetTitle>
        <SheetDescription>
          {t("按开始执行时间倒序排列；仅显示保留期限内的记录。")}
        </SheetDescription>
      </SheetHeader>
      <div ref={bodyRef} className="info-sheet-body" aria-busy={busy}>
        {selected ? (
          <>
            <Button
              ref={backRef}
              variant="outline"
              size="sm"
              onClick={() => {
                setInspected(null)
                requestAnimationFrame(() => {
                  if (bodyRef.current) {
                    bodyRef.current.scrollTop = listScroll.current
                    Array.from(
                      bodyRef.current.querySelectorAll<HTMLButtonElement>(
                        "[data-run-detail]"
                      )
                    )
                      .find(
                        (button) => button.dataset.runDetail === selected.id
                      )
                      ?.focus({ preventScroll: true })
                  }
                })
              }}
            >
              {t("返回执行历史")}
            </Button>
            <h3 className="section-heading">{selected.rule_name}</h3>
            <Badge variant={runStatus(selected).variant}>
              {t(runStatus(selected).label)}
            </Badge>
            <RunOutput run={selected} />
          </>
        ) : (
          <>
            {sortRuns(items.map((run) => live.get(run.id) ?? run)).map(
              (run) => (
                <AutomationRunRow
                  key={run.id}
                  run={run}
                  onInspect={() => {
                    listScroll.current = bodyRef.current?.scrollTop ?? 0
                    setInspected(run.id)
                    requestAnimationFrame(() => {
                      backRef.current?.focus()
                      if (bodyRef.current) bodyRef.current.scrollTop = 0
                    })
                  }}
                />
              )
            )}
            {!items.length && !busy && !error && (
              <p className="form-hint py-6">{t("暂无执行记录。")}</p>
            )}
            {(cursor || error) && (
              <BusyButton
                className="mt-4"
                variant="outline"
                busy={busy}
                onClick={() => void load(cursor)}
              >
                {error ? t("重试") : t("加载更多")}
              </BusyButton>
            )}
          </>
        )}
        {error && (
          <p role="alert" className="form-hint py-3">
            {systemText(error)}
          </p>
        )}
      </div>
      <SheetFooter className="shrink-0">
        <BusyButton
          variant="outline"
          busy={busy}
          onClick={() => void load(null)}
        >
          {t("刷新")}
        </BusyButton>
      </SheetFooter>
    </SheetContent>
  )
}

export function AutomationHistory() {
  useLanguage()

  const [open, setOpen] = useState(false)
  return (
    <Sheet open={open} onOpenChange={setOpen}>
      <SheetTrigger asChild>
        <Button variant="ghost" size="sm">
          {t("查看全部")}
        </Button>
      </SheetTrigger>
      {open && <HistoryContent />}
    </Sheet>
  )
}
