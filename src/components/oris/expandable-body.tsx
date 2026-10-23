import { useId, useLayoutEffect, useRef, useState } from "react"
import { ChevronDown, ChevronUp } from "lucide-react"
import { t } from "@/lib/i18n"
import { MessageText } from "./message-text"

// One real-height animation; no internal scroll area or focusable clipped links.
export function ExpandableBody({
  text,
  label,
  literal = false,
  visible = true,
  hideLabel = false,
}: {
  text: string
  label: string
  literal?: boolean
  visible?: boolean
  hideLabel?: boolean
}) {
  const id = useId()
  const region = useRef<HTMLDivElement>(null)
  const inner = useRef<HTMLDivElement>(null)
  const heading = useRef<HTMLDivElement>(null)
  const topButton = useRef<HTMLButtonElement>(null)
  const focusAfterToggle = useRef(false)
  const anchorBefore = useRef<number | null>(null)
  const before = useRef<number | null>(null)
  const animation = useRef<Animation | null>(null)
  const [expanded, setExpanded] = useState(false)
  const [size, setSize] = useState({ height: 280, overflow: false })
  useLayoutEffect(() => {
    const measure = () => {
      if (!inner.current || !inner.current.getClientRects().length) return
      const height = Math.max(144, Math.min(280, window.innerHeight * 0.38))
      const overflow = inner.current.scrollHeight > height + 2
      setSize((current) =>
        current.height === height && current.overflow === overflow
          ? current
          : { height, overflow }
      )
    }
    measure()
    const observer =
      typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure)
    if (inner.current) observer?.observe(inner.current)
    window.addEventListener("resize", measure)
    const fonts = document.fonts
    fonts?.addEventListener("loadingdone", measure)
    return () => {
      observer?.disconnect()
      window.removeEventListener("resize", measure)
      fonts?.removeEventListener("loadingdone", measure)
    }
  }, [text, visible])
  useLayoutEffect(() => {
    if (focusAfterToggle.current) {
      focusAfterToggle.current = false
      const parent = heading.current?.closest<HTMLElement>(".message-detail")
      if (parent && heading.current && anchorBefore.current !== null)
        parent.scrollTop +=
          heading.current.getBoundingClientRect().top - anchorBefore.current
      topButton.current?.focus({ preventScroll: true })
    }
    if (before.current === null || !region.current) return
    const from = before.current
    before.current = null
    animation.current?.cancel()
    if (
      window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ||
      !region.current.animate
    )
      return
    animation.current = region.current.animate(
      [
        { height: `${from}px` },
        { height: `${region.current.getBoundingClientRect().height}px` },
      ],
      { duration: 200, easing: "cubic-bezier(.2,0,.2,1)" }
    )
    return () => animation.current?.cancel()
  }, [expanded])
  const toggle = (fromEnd = false) => {
    if (expanded && fromEnd) {
      const target =
        heading.current
          ?.closest(".mail-reader")
          ?.querySelector(".reading-tabs") || heading.current
      target?.scrollIntoView?.({ block: "start", behavior: "auto" })
    }
    focusAfterToggle.current = true
    anchorBefore.current = heading.current?.getBoundingClientRect().top ?? null
    before.current = region.current?.getBoundingClientRect().height ?? null
    setExpanded((value) => !value)
  }
  const clipped = size.overflow && !expanded
  return (
    <section className="reading-body" aria-label={label}>
      <div ref={heading} className="reading-body-heading">
        <span className={hideLabel ? "sr-only" : "detail-label"}>
          {label}
          {clipped ? ` · ${t("预览")}` : ""}
        </span>
        {size.overflow && expanded && (
          <button
            ref={topButton}
            type="button"
            className="reading-link"
            aria-expanded
            aria-controls={id}
            onClick={() => toggle()}
          >
            {t("收起全文")}
            <ChevronUp aria-hidden="true" />
          </button>
        )}
      </div>
      <div
        ref={region}
        id={id}
        className="reading-body-clip"
        data-clipped={clipped}
        style={{ height: clipped ? size.height : "auto" }}
      >
        <div
          ref={inner}
          className="reading-copy"
          inert={clipped || undefined}
          aria-hidden={clipped || undefined}
        >
          {literal ? text : <MessageText text={text} compactLinks />}
        </div>
        {clipped && <div className="reading-body-fade" aria-hidden="true" />}
      </div>
      {clipped && (
        <p className="sr-only">
          {t("正文预览；展开后可阅读完整内容及访问链接。")}{" "}
          {Array.from(text.slice(0, 480)).slice(0, 240).join("")}
        </p>
      )}
      {size.overflow && (
        <button
          ref={!expanded ? topButton : undefined}
          type="button"
          className="reading-link reading-body-control"
          aria-expanded={expanded}
          aria-controls={id}
          onClick={() => toggle(expanded)}
        >
          {t(expanded ? "收起全文" : "展开全文")}
          {expanded ? (
            <ChevronUp aria-hidden="true" />
          ) : (
            <ChevronDown aria-hidden="true" />
          )}
        </button>
      )}
    </section>
  )
}
