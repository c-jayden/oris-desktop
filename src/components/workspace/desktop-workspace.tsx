import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Compose navigation, page content and player controls around the Service snapshot.
import { ConfirmDialog } from "@/components/oris/confirm-dialog"
import type { ReviewDraft } from "@/components/oris/mail-review"
import { useTheme } from "@/components/theme-provider"
import { TooltipProvider } from "@/components/ui/tooltip"
import { api } from "@/lib/api"
import { useSetupNavigation } from "@/lib/setup-navigation"
import { useWorkspace } from "@/lib/workspace"
import { Info } from "lucide-react"
import { useEffect, useLayoutEffect, useRef, useState } from "react"

import { SetupWizard } from "@/components/oris/setup-wizard"
import { pages } from "./navigation"
import { PlayerBar } from "./player-bar"
import { SpeakDialog } from "./speak-dialog"
import { WorkspaceContent } from "./workspace-content"
import { WorkspaceHeader } from "./workspace-header"
import { WorkspaceSidebar } from "./workspace-sidebar"
// Keep navigation local to React; message and playback state come from Rust.
export function DesktopWorkspace() {
  useLanguage()

  const {
    snapshot,
    ready,
    preview,
    pending,
    actionCompletion,
    perform,
    confirmation,
    closeConfirmation,
    executeConfirmation,
    setFeedbackContext,
  } = useWorkspace()
  const { theme, setTheme } = useTheme()
  const themeAdoption = useRef(false)
  useEffect(() => {
    if (!ready || !snapshot.configuration) return
    if (snapshot.history_lock.locked) {
      if (theme !== snapshot.settings.theme) setTheme(snapshot.settings.theme)
      return
    }
    if (snapshot.configuration.client_theme_pending) {
      if (!themeAdoption.current) {
        themeAdoption.current = true
        void perform("theme-migration", () =>
          api.adoptTheme(theme, snapshot.settings_revision)
        )
      }
    } else if (theme !== snapshot.settings.theme)
      setTheme(snapshot.settings.theme)
  }, [
    ready,
    snapshot.configuration,
    snapshot.history_lock.locked,
    snapshot.settings.theme,
    snapshot.settings_revision,
    theme,
    setTheme,
    perform,
  ])
  const [collapsed, setCollapsed] = useState(() => {
    try {
      return localStorage.getItem("oris-sidebar-collapsed") === "true"
    } catch {
      return false
    }
  })
  const toggleSidebar = () =>
    setCollapsed((old) => {
      const next = !old
      try {
        localStorage.setItem("oris-sidebar-collapsed", String(next))
      } catch {
        /* Keep session preference. */
      }
      return next
    })
  const [reviewResume, setReviewResume] = useState<ReviewDraft | null>(null)
  const [sourceDialogOpen, setSourceDialogOpen] = useState(false)
  const navigation = useSetupNavigation(
    snapshot,
    pending,
    actionCompletion,
    sourceDialogOpen || Boolean(confirmation)
  )
  const { route, navigate } = navigation
  useLayoutEffect(() => {
    setFeedbackContext(route.page)
  }, [route.page, setFeedbackContext])
  const [speakOpen, setSpeakOpen] = useState(false)
  const currentPage = pages.find((page) => page.id === route.page) || pages[0]
  const [finishingGuide, setFinishingGuide] = useState(false)
  const locked = snapshot.history_lock.locked
  return (
    <TooltipProvider delayDuration={300}>
      {ready &&
      !locked &&
      (finishingGuide ||
        !snapshot.settings.onboarding_completed ||
        route.page === "guide") ? (
        <>
          <SetupWizard
            revisiting={snapshot.settings.onboarding_completed}
            navigate={navigate}
            onFinishingChange={setFinishingGuide}
          />
          <ConfirmDialog
            confirmation={confirmation}
            busy={pending.has("confirm")}
            onClose={closeConfirmation}
            onConfirm={executeConfirmation}
          />
        </>
      ) : (
        <div className="app-shell" data-sidebar-collapsed={collapsed}>
          <a className="sr-skip" href="#main-content">
            {t("跳到主要内容")}
          </a>
          <WorkspaceSidebar
            page={route.page}
            collapsed={collapsed}
            toggleSidebar={toggleSidebar}
            navigate={navigate}
          />
          <main id="main-content" className="app-main" tabIndex={-1}>
            <WorkspaceHeader
              page={currentPage}
              onSpeak={() => setSpeakOpen(true)}
            />
            {preview && (
              <div className="preview-banner">
                <Info />
                <span>
                  {t(
                    "界面预览 · 本机通知、摄像头和语音服务尚未连接，请在桌面应用中使用。"
                  )}
                </span>
              </div>
            )}
            <div
              className={
                !locked && route.page === "settings"
                  ? "page-body page-body-settings"
                  : "page-body"
              }
            >
              <WorkspaceContent
                navigation={navigation}
                reviewResume={reviewResume}
                setReviewResume={setReviewResume}
                setSourceDialogOpen={setSourceDialogOpen}
              />
            </div>
            <PlayerBar openSettings={() => navigate("settings", "voice")} />
          </main>
          {!locked && (
            <SpeakDialog open={speakOpen} onClose={() => setSpeakOpen(false)} />
          )}
          {!locked && (
            <ConfirmDialog
              confirmation={confirmation}
              busy={pending.has("confirm")}
              onClose={closeConfirmation}
              onConfirm={executeConfirmation}
            />
          )}
        </div>
      )}
    </TooltipProvider>
  )
}
