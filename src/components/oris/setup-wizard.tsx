import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react"
import { Button } from "@/components/ui/button"
import { t } from "@/lib/i18n"
import { useWorkspace } from "@/lib/workspace"
import { PermissionList } from "./permission-gate"
import { usePermissions } from "@/lib/permissions"
import { PresenceSettings } from "./presence-settings"
import { VoiceSettings } from "./voice-settings"
import { speakingModeReady } from "@/lib/onboarding"
import { SetupGlow } from "./setup-glow"
import { PixelCore } from "./pixel-core"
import { ArrowRight, Bell, Plug } from "lucide-react"

function captionLine(text: string, start: number, extraHold = 0) {
  let at = start
  let visible = ""
  const frames = Array.from(text, (char) => {
    visible += char
    const frame = { at, text: visible }
    at += /[,，、:：]/u.test(char)
      ? 168
      : /\s/u.test(char)
        ? 30
        : /[a-z0-9]/iu.test(char)
          ? 46
          : 92
    return frame
  })
  const fade = at + 600 + extraHold + Math.min(500, (at - start) * 0.32)
  return { frames, fade, end: fade + 240 }
}
const progressKey = "oris-first-run-step"
const steps = ["permissions", "voice", "presence", "sources"] as const

export function SetupWizard({
  revisiting: alreadyCompleted,
  navigate,
  onFinishingChange,
}: {
  revisiting: boolean
  onFinishingChange?: (finishing: boolean) => void
  navigate: (page: string) => void
}) {
  const [revisiting] = useState(alreadyCompleted)
  const { pending, saveSettings, snapshot } = useWorkspace()
  const { error: permissionError, pendingAction } = usePermissions()
  const modeReady = speakingModeReady(snapshot)
  const [step, setStep] = useState(() => {
    try {
      const saved = revisiting
        ? sessionStorage.getItem("oris-guide-step")
        : localStorage.getItem(progressKey)
      // The three-step guide stored zero-based numeric indices.
      const index =
        saved && /^[012]$/.test(saved)
          ? Number(saved) + 1
          : steps.findIndex((id) => id === saved)
      if (index >= 0) return index === 3 && !modeReady ? 2 : index
    } catch {
      /* Storage is optional. */
    }
    return 0
  })
  const [intro, setIntro] = useState(
    () =>
      typeof window.matchMedia === "function" &&
      !window.matchMedia("(prefers-reduced-motion: reduce)").matches
  )
  const [caption, setCaption] = useState("")
  const [resumeStep] = useState(step)
  const titles = [t("权限"), t("声音"), t("播报模式"), t("提醒与消息")]
  const greeting = resumeStep > 0 ? t("欢迎回来") : t("你好，我是 ORIS")
  const message =
    resumeStep > 0
      ? t("接着上次的进度，继续配置{0}", [titles[resumeStep]])
      : t("你离开时，消息会留到你回来")
  const lines = useMemo(() => {
    const first = captionLine(greeting, 520, 120)
    return [first, captionLine(message, first.end + 120)]
  }, [greeting, message])
  // The glow starts fading at 64% of the shared timeline, just after the last caption.
  const introDuration = lines[1].end / 0.64
  const captionElement = useRef<HTMLParagraphElement>(null)
  const logo = useRef<HTMLSpanElement>(null)
  useLayoutEffect(() => {
    const anchor = logo.current
    const mark = anchor?.firstElementChild
    if (!intro || !anchor || !mark) return
    // Measure the stationary slot. Its child alone moves, including on a StrictMode remount.
    const rect = anchor.getBoundingClientRect()
    const x = (window.innerWidth - rect.width) / 2 - rect.left
    const y = (window.innerHeight - rect.height) / 2 - rect.top - 12
    const openingSize = rect.width <= 36 ? 56 : 88
    const center = `translate(${x}px, ${y}px) scale(${openingSize / rect.width})`
    const animation = mark.animate(
      [
        { offset: 0, opacity: 0, transform: center },
        { offset: 0.06, opacity: 0, transform: center },
        { offset: 0.18, opacity: 1, transform: center },
        {
          offset: 0.74,
          opacity: 1,
          transform: center,
          easing: "cubic-bezier(.5,0,.17,1)",
        },
        { offset: 0.87, opacity: 1, transform: "none" },
        { offset: 1, opacity: 1, transform: "none" },
      ],
      { duration: introDuration, fill: "both" }
    )
    const finish = () => setIntro(false)
    const timers: number[] = []
    setCaption("")
    const captionAnimation = captionElement.current?.animate(
      lines.flatMap((line) => [
        { offset: line.frames[0].at / introDuration, opacity: 1 },
        { offset: line.fade / introDuration, opacity: 1 },
        { offset: line.end / introDuration, opacity: 0 },
      ]),
      { duration: introDuration, fill: "both" }
    )
    for (const line of lines) {
      for (const frame of line.frames) {
        timers.push(window.setTimeout(() => setCaption(frame.text), frame.at))
      }
      timers.push(window.setTimeout(() => setCaption(""), line.end))
    }
    timers.push(window.setTimeout(finish, introDuration))
    const key = (event: KeyboardEvent) => {
      if (event.key === "Escape" || event.key === "Enter") {
        event.preventDefault()
        finish()
      }
    }
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)")
    reduced.addEventListener("change", finish)
    window.addEventListener("keydown", key)
    window.addEventListener("resize", finish)
    return () => {
      animation.cancel()
      captionAnimation?.cancel()
      timers.forEach((timer) => clearTimeout(timer))
      window.removeEventListener("keydown", key)
      window.removeEventListener("resize", finish)
      reduced.removeEventListener("change", finish)
    }
  }, [intro, lines, introDuration])
  const title = useRef<HTMLHeadingElement>(null)
  useEffect(() => {
    if (!intro) title.current?.focus({ preventScroll: true })
    {
      try {
        if (revisiting) sessionStorage.setItem("oris-guide-step", steps[step])
        else localStorage.setItem(progressKey, steps[step])
      } catch {
        /* Session progress still works. */
      }
    }
  }, [step, revisiting, intro])
  const root = useRef<HTMLElement>(null)
  const destinationPending = useRef(false)
  const [finishing, setFinishing] = useState(false)
  const busy = finishing || pending.size > 0 || Boolean(pendingAction)
  const pageRef = useRef<HTMLElement>(null)
  const leaving = useRef<Animation | null>(null)
  const [direction, setDirection] = useState<"forward" | "back" | null>(null)
  useEffect(
    () => () => {
      leaving.current?.cancel()
    },
    []
  )
  const changePage = async (next: number) => {
    if (busy || leaving.current || (next === 3 && !modeReady)) return
    const forward = next > step
    const page = pageRef.current
    if (
      page?.animate &&
      !window.matchMedia("(prefers-reduced-motion: reduce)").matches
    ) {
      const current = getComputedStyle(page)
      const exit = page.animate(
        [
          { opacity: current.opacity, transform: current.transform },
          { opacity: 0, transform: `translateX(${forward ? -8 : 8}px)` },
        ],
        { duration: 125, easing: "ease-in", fill: "forwards" }
      )
      leaving.current = exit
      try {
        await exit.finished
      } catch {
        return
      } finally {
        leaving.current = null
      }
    }
    setDirection(forward ? "forward" : "back")
    setStep(next)
  }
  const finish = async (page: string) => {
    if (!modeReady) {
      setStep(2)
      return
    }
    if (busy || leaving.current || destinationPending.current) return
    destinationPending.current = true
    setFinishing(true)
    onFinishingChange?.(true)
    try {
      if (!revisiting && !(await saveSettings({ onboarding_completed: true })))
        return
      const surface = root.current
      if (!surface) return
      if (
        surface.animate &&
        !window.matchMedia("(prefers-reduced-motion: reduce)").matches
      ) {
        const exit = surface.animate([{ opacity: 1 }, { opacity: 0 }], {
          duration: 260,
          easing: "ease-in-out",
          fill: "forwards",
        })
        leaving.current = exit
        try {
          await exit.finished
        } catch {
          return
        }
      }
      if (!surface.isConnected) return
      try {
        localStorage.removeItem(progressKey)
      } catch {
        /* Optional. */
      }
      navigate(page)
    } finally {
      destinationPending.current = false
      setFinishing(false)
      onFinishingChange?.(false)
    }
  }
  return (
    <main
      ref={root}
      className="setup-window"
      style={
        {
          "--setup-duration": introDuration + "ms",
        } as import("react").CSSProperties
      }
      data-intro={intro || undefined}
    >
      <SetupGlow anchor={logo} intro={intro} duration={introDuration} />
      {intro && (
        <>
          <p
            ref={captionElement}
            aria-hidden="true"
            className="setup-intro-caption"
          >
            {caption}
          </p>
          <span className="sr-only">
            {greeting}，{message}
          </span>
        </>
      )}
      <div className="setup-stage">
        <div className="setup-layout" inert={intro}>
          <aside className="setup-identity">
            <div className="setup-brand">
              <span className="setup-mark" ref={logo}>
                <span className="setup-mark-traveler">
                  <PixelCore
                    large
                    state={
                      snapshot.playback.status === "playing"
                        ? "playing"
                        : "idle"
                    }
                  />
                </span>
              </span>
              <strong>ORIS</strong>
            </div>
            <ol className="setup-steps" aria-label={t("配置步骤")}>
              {titles.map((name, i) => (
                <li
                  key={steps[i]}
                  aria-current={i === step ? "step" : undefined}
                >
                  <span>{String(i + 1).padStart(2, "0")}</span>
                  {name}
                </li>
              ))}
            </ol>
            {revisiting && (
              <Button
                variant="ghost"
                disabled={busy}
                onClick={() => navigate("settings")}
              >
                {t("返回应用")}
              </Button>
            )}
          </aside>
          <section
            className="setup-page"
            data-step={steps[step]}
            ref={pageRef}
            data-direction={direction ?? undefined}
            key={step}
          >
            <h1 ref={title} tabIndex={-1}>
              {
                [
                  t("系统权限"),
                  t("连接 MiniMax"),
                  t("选择播报模式"),
                  t("设置提醒或接入消息"),
                ][step]
              }
            </h1>
            {step === 0 ? (
              <>
                <p className="section-description">
                  {t("按需授权，也可以稍后在设置中开启。")}
                </p>
                {permissionError && (
                  <p className="form-hint text-destructive" role="alert">
                    {permissionError}
                  </p>
                )}
                <PermissionList
                  guided
                  platform={
                    typeof snapshot.capabilities?.platform === "string"
                      ? snapshot.capabilities.platform
                      : undefined
                  }
                />
              </>
            ) : step === 1 ? (
              <VoiceSettings guided />
            ) : step === 2 ? (
              <PresenceSettings guided />
            ) : (
              <div className="setup-choices">
                <Button
                  variant="outline"
                  disabled={busy}
                  onClick={() => void finish("reminders")}
                >
                  <Bell />
                  {t("使用个人提醒")}
                  <ArrowRight
                    className="setup-choice-arrow"
                    aria-hidden="true"
                  />
                </Button>
                <Button
                  variant="outline"
                  disabled={busy}
                  onClick={() => void finish("connections")}
                >
                  <Plug />
                  {t("接入消息来源")}
                  <ArrowRight
                    className="setup-choice-arrow"
                    aria-hidden="true"
                  />
                </Button>
              </div>
            )}
            <footer className="setup-actions">
              {step > 0 && (
                <Button
                  variant="ghost"
                  disabled={busy}
                  onClick={() => void changePage(step - 1)}
                >
                  {t("上一步")}
                </Button>
              )}
              {step < 3 && (
                <Button
                  disabled={busy || (step === 2 && !modeReady)}
                  onClick={() => void changePage(step + 1)}
                >
                  {step === 1 && !snapshot.onboarding?.sample_completed
                    ? t("跳过试听")
                    : t("下一步")}
                </Button>
              )}
              {step === 3 && (
                <Button disabled={busy} onClick={() => void finish("inbox")}>
                  {t("完成引导")}
                </Button>
              )}
            </footer>
          </section>
        </div>
      </div>
    </main>
  )
}
