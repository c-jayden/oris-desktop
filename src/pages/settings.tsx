import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Settings forms send small changes to Rust. Secret values are handled separately.
import { VoiceSettings } from "@/components/oris/voice-settings"
import { Button } from "@/components/ui/button"
import { useWorkspace } from "@/lib/workspace"
import { useEffect, useRef, useState } from "react"

import { ShortcutSettings } from "@/components/oris/shortcut-settings"
import { GeneralSettings } from "@/components/oris/general-settings"
import { PresenceSettings } from "@/components/oris/presence-settings"
import { PrivacySettings } from "@/components/oris/privacy-settings"
import { QuietSettings } from "@/components/oris/quiet-settings"
import { SummarySettings } from "@/components/oris/summary-settings"

const sections = [
  {
    id: "general",
    get label() {
      return t("通用")
    },
  },
  {
    id: "voice",
    get label() {
      return t("声音与字幕")
    },
  },
  {
    id: "presence",
    get label() {
      return t("在场感知")
    },
  },
  {
    id: "quiet",
    get label() {
      return t("打扰规则")
    },
  },
  {
    id: "summary",
    get label() {
      return t("AI 摘要")
    },
  },
  {
    id: "shortcuts",
    get label() {
      return t("快捷键")
    },
  },
  {
    id: "privacy",
    get label() {
      return t("访问与数据")
    },
  },
]

export function SettingsPage({
  onReturnToReview,
  onOpenGuide,
  guideStep,
  initialSection = "general",
  onSectionChange,
}: {
  guideStep?: string
  onOpenGuide?: () => void
  onReturnToReview?: () => void
  initialSection?: string
  onSectionChange?: () => void
}) {
  useLanguage()

  const { pending: settingsPending } = useWorkspace()
  const [section, setSection] = useState(
    initialSection === "connection"
      ? "general"
      : initialSection === "summary-review"
        ? "summary"
        : initialSection
  )
  const summaryJumpUsed = useRef(false)
  useEffect(() => {
    const targetId =
      initialSection === "summary-review" && section === "summary"
        ? "summary-settings-target"
        : null
    if (!targetId || summaryJumpUsed.current) return
    const target = document.getElementById(targetId)
    const frame = requestAnimationFrame(() => {
      summaryJumpUsed.current = true
      const scroller = target?.closest<HTMLElement>(".settings-content")
      if (target && scroller) {
        const rect = target.getBoundingClientRect(),
          viewport = scroller.getBoundingClientRect()
        scroller.scrollTo({
          top:
            scroller.scrollTop +
            rect.top -
            viewport.top -
            Math.max(16, (viewport.height - rect.height) / 2),
          behavior: "auto",
        })
      }
      if (document.activeElement === document.body)
        target?.focus({ preventScroll: true })
      target?.setAttribute("data-highlight", "true")
    })
    const timer = setTimeout(
      () => target?.removeAttribute("data-highlight"),
      1600
    )
    return () => {
      cancelAnimationFrame(frame)
      clearTimeout(timer)
      target?.removeAttribute("data-highlight")
    }
  }, [initialSection, section])

  const content =
    section === "voice" ? (
      <VoiceSettings guideStep={guideStep} />
    ) : section === "summary" ? (
      <SummarySettings />
    ) : section === "presence" ? (
      <PresenceSettings />
    ) : section === "quiet" ? (
      <QuietSettings />
    ) : section === "shortcuts" ? (
      <ShortcutSettings />
    ) : section === "general" ? (
      <GeneralSettings onOpenGuide={onOpenGuide} />
    ) : (
      <PrivacySettings />
    )
  return (
    <div className="settings-layout">
      <nav className="settings-nav" aria-label={t("设置分类")}>
        {sections.map((item) => (
          <button
            key={item.id}
            aria-current={section === item.id ? "page" : undefined}
            onClick={() => {
              if (item.id !== section) {
                onSectionChange?.()
                setSection(item.id)
              }
            }}
          >
            {item.label}
          </button>
        ))}
      </nav>
      <div
        className="settings-content"
        key={section}
        role="region"
        aria-label={t("设置内容")}
        tabIndex={0}
      >
        {onReturnToReview && initialSection === "summary-review" && (
          <Button
            variant="outline"
            className="mb-4"
            disabled={settingsPending.has("summary-save")}
            onClick={onReturnToReview}
          >
            {t("返回邮件回顾")}
          </Button>
        )}
        {content}
      </div>
    </div>
  )
}
