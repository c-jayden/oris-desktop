// Present the shared refresh operation as a transient notice without replacing page content.
import { useEffect, useState } from "react"
import { createPortal } from "react-dom"
import { Check, CircleAlert, X } from "lucide-react"
import { Button } from "@/components/ui/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import type { Snapshot } from "@/lib/api"
import { systemText, t } from "@/lib/i18n"

// The provider owns this across navigation. Polling never renews a completed check.
export function RefreshNotice({
  check,
  sources,
  locked,
  busy,
  onRetry,
}: {
  check: Snapshot["refresh"]
  sources: Snapshot["sources"]
  locked: boolean
  busy: boolean
  onRetry: () => void
}) {
  const [clock, setClock] = useState(() => Date.now())
  const [dismissed, setDismissed] = useState(new Set<string>())
  const [detailsId, setDetailsId] = useState<string | null>(null)
  const id = check.id ?? ""
  const deadline = (check.completed_at ?? 0) + 6000
  const failed = Boolean(check.errors?.length)
  useEffect(() => {
    if (!id || check.running || !check.completed_at) return
    const timer = setTimeout(
      () => setClock(Date.now()),
      Math.max(0, deadline - Date.now())
    )
    return () => clearTimeout(timer)
  }, [id, check.running, check.completed_at, deadline])
  if (
    locked ||
    !id ||
    check.running ||
    !check.completed_at ||
    !Object.keys(check.results).length
  )
    return null
  const expanded = !dismissed.has(id) && clock < deadline
  if (!expanded && !failed && detailsId !== id) return null
  return createPortal(
    <>
      {(expanded || failed) && (
        <div className="refresh-notice" data-expanded={expanded}>
          <div
            role="status"
            aria-live="polite"
            className="flex min-w-0 items-center gap-2"
          >
            {failed ? (
              <CircleAlert className="size-4 shrink-0" />
            ) : (
              <Check className="size-4 shrink-0" />
            )}
            <span>{t(failed ? "部分检查未完成" : "消息检查完成")}</span>
          </div>
          <Button variant="ghost" size="sm" onClick={() => setDetailsId(id)}>
            {t("查看结果")}
          </Button>
          {expanded && (
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label={t("关闭检查提示")}
              onClick={() =>
                setDismissed((current) => new Set(current).add(id))
              }
            >
              <X />
            </Button>
          )}
        </div>
      )}
      <Dialog
        open={detailsId === id}
        onOpenChange={(open) => {
          if (!open) setDetailsId(null)
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t("最近检查结果")}</DialogTitle>
            <DialogDescription>
              {t("这里只显示消息来源的检查结果；AI 整理进度请查看对应消息。")}
            </DialogDescription>
          </DialogHeader>
          <ul className="space-y-3 break-words">
            {Object.entries(check.results).map(([source, result]) => (
              <li key={source}>
                <strong>
                  {sources.find((item) => item.id === source)?.name || source}
                </strong>
                <p>{systemText(result)}</p>
              </li>
            ))}
          </ul>
          {failed && (
            <Button disabled={busy || check.running} onClick={onRetry}>
              {t("重新检查并播报")}
            </Button>
          )}
        </DialogContent>
      </Dialog>
    </>,
    document.body
  )
}
