import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { useEffect, useId, useRef, useState, type RefObject } from "react"
import { Popover } from "radix-ui"
import { Button } from "@/components/ui/button"
import { summaryMissingLabel } from "@/lib/summary-readiness"

// Interactive help for an unavailable action: hover, keyboard focus and click share one popover.
export function AnalysisConfigPopover({
  missing,
  label,
  onConfigure,
  afterRef,
}: {
  missing: string[]
  label: string
  onConfigure: () => void
  afterRef: RefObject<HTMLButtonElement | null>
}) {
  useLanguage()

  const [open, setOpen] = useState(false)
  const trigger = useRef<HTMLSpanElement>(null),
    content = useRef<HTMLDivElement>(null),
    action = useRef<HTMLButtonElement>(null)
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const hover = useRef(false),
    returnFocus = useRef(false),
    suppressFocus = useRef(false)
  const reason = useId()
  const clear = () => {
    if (timer.current) clearTimeout(timer.current)
    timer.current = null
  }
  const show = () => {
    clear()
    setOpen(true)
  }
  const leave = () => {
    hover.current = false
    clear()
    timer.current = setTimeout(() => {
      if (
        !hover.current &&
        !trigger.current?.contains(document.activeElement) &&
        !content.current?.contains(document.activeElement)
      )
        setOpen(false)
    }, 180)
  }
  useEffect(
    () => () => {
      if (timer.current) clearTimeout(timer.current)
    },
    []
  )
  return (
    <Popover.Root open={open} onOpenChange={setOpen}>
      <Popover.Trigger asChild>
        <span
          ref={trigger}
          tabIndex={0}
          role="button"
          aria-label={t("{0}不可用，查看配置说明", [label])}
          aria-describedby={reason}
          className="inline-flex rounded-md outline-none focus-visible:ring-2 focus-visible:ring-ring"
          onPointerEnter={() => {
            hover.current = true
            show()
          }}
          onPointerLeave={leave}
          onFocus={() => {
            if (!suppressFocus.current) show()
          }}
          onBlur={(event) => {
            if (!content.current?.contains(event.relatedTarget as Node)) leave()
          }}
          onKeyDown={(event) => {
            if (event.key === "Enter" || event.key === " ") {
              event.preventDefault()
              show()
            }
            if (event.key === "Tab" && open && !event.shiftKey) {
              event.preventDefault()
              action.current?.focus()
            }
            if (event.key === "Tab" && event.shiftKey) setOpen(false)
          }}
        >
          <Button
            disabled
            aria-describedby={reason}
            className="pointer-events-none"
          >
            {label}
          </Button>
          <span id={reason} className="sr-only">
            {t("尚未配置 AI 摘要。缺少：")}
            {summaryMissingLabel(missing)}。
          </span>
        </span>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content
          ref={content}
          side="top"
          align="start"
          sideOffset={8}
          collisionPadding={12}
          aria-label={t("AI 摘要配置说明")}
          className="analysis-config-popover"
          onPointerEnter={() => {
            hover.current = true
            clear()
          }}
          onPointerLeave={leave}
          onBlurCapture={(event) => {
            const next = event.relatedTarget as Node | null
            if (
              !content.current?.contains(next) &&
              !trigger.current?.contains(next)
            )
              leave()
          }}
          onOpenAutoFocus={(event) => event.preventDefault()}
          onEscapeKeyDown={() => {
            returnFocus.current = true
          }}
          onCloseAutoFocus={(event) => {
            event.preventDefault()
            if (returnFocus.current) {
              suppressFocus.current = true
              trigger.current?.focus()
              returnFocus.current = false
              queueMicrotask(() => {
                suppressFocus.current = false
              })
            }
          }}
        >
          <strong className="text-sm">{t("尚未配置 AI 摘要")}</strong>
          <p className="mt-1 text-sm text-muted-foreground">
            {t("缺少：")}
            {summaryMissingLabel(missing)}
            {t("。配置后可继续当前回顾。")}
          </p>
          <Button
            ref={action}
            size="sm"
            className="mt-3"
            onClick={() => {
              clear()
              setOpen(false)
              onConfigure()
            }}
            onKeyDown={(event) => {
              if (event.key === "Tab") {
                event.preventDefault()
                if (event.shiftKey) trigger.current?.focus()
                else {
                  setOpen(false)
                  afterRef.current?.focus()
                }
              }
            }}
          >
            {t("前往配置")}
          </Button>
          <Popover.Arrow className="fill-popover" />
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  )
}
