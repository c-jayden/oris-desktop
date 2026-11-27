// Keep the review dialog, resumable draft and history sheet coordinated with Service updates.
import { Button } from "@/components/ui/button"
import { Dialog, DialogTrigger } from "@/components/ui/dialog"
import { Sheet } from "@/components/ui/sheet"
import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "@/components/ui/tooltip"
import { api, type MailReviewRun, type Source } from "@/lib/api"
import { systemText, t } from "@/lib/i18n"
import { calendarDate } from "@/lib/mail-presentation"
import { errorText } from "@/lib/presentation"
import {
  hasStartedReview,
  reviewTaskLabel,
  visibleReviewTask,
} from "@/lib/review-task"
import { useLanguage } from "@/lib/use-language"
import { History, X } from "lucide-react"
import { useCallback, useEffect, useRef, useState } from "react"

import { ReviewContent, type ReviewDraft } from "./mail-review-content"
import { ReviewDetails } from "./mail-review-details"
export type { ReviewDraft } from "./mail-review-content"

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
  const pending = useRef<{
    configure?: ReviewDraft
    details?: MailReviewRun
  } | null>(null)
  const current = visibleReviewTask(runs)
  const active = Boolean(
    current && ["running", "queued"].includes(current.state)
  )
  useEffect(() => {
    alive.current = true
    queueMicrotask(() => {
      if (alive.current) void refresh()
    })
    return () => {
      alive.current = false
    }
  }, [refresh])
  useEffect(() => {
    if (!active) return
    const timer = setInterval(() => {
      if (document.visibilityState === "visible") void refresh()
    }, 2500)
    return () => clearInterval(timer)
  }, [active, refresh])
  useEffect(() => {
    onOpenChange?.(open || detailsOpen)
  }, [open, detailsOpen, onOpenChange])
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
