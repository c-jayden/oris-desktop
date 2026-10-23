import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// App entry, workspace access, navigation, and shared player controls.
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type FormEvent,
} from "react"
import {
  AudioLines,
  ChevronLeft,
  ChevronRight,
  UserRound,
  UserRoundX,
  CircleHelp,
  CircleAlert,
  History,
  Inbox,
  Info,
  LoaderCircle,
  LockKeyhole,
  Pause,
  Play,
  Plug,
  Plus,
  RefreshCw,
  Settings,
  SkipForward,
  Square,
  Volume2,
  VolumeX,
  Workflow,
} from "lucide-react"
import { useSetupNavigation } from "@/lib/setup-navigation"
import type { ReviewDraft } from "@/components/oris/mail-review"
import { api } from "@/lib/api"
import { useTheme } from "@/components/theme-provider"
import { WorkspaceProvider, useWorkspace } from "@/lib/workspace"
import { PermissionsProvider } from "@/lib/permissions"
import { HistoryLock } from "@/components/oris/history-lock"
import { isUnspoken, playbackTime, presenceLabels } from "@/lib/presentation"
import { Button } from "@/components/ui/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import {
  Field,
  FieldDescription,
  FieldGroup,
  FieldLabel,
} from "@/components/ui/field"
import { Textarea } from "@/components/ui/textarea"
import {
  Empty,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
  EmptyDescription,
} from "@/components/ui/empty"
import { Skeleton } from "@/components/ui/skeleton"
import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "@/components/ui/tooltip"
import { PixelCore } from "@/components/oris/pixel-core"
import { BusyButton } from "@/components/oris/form-controls"
import { ConfirmDialog } from "@/components/oris/confirm-dialog"
import { InboxPage } from "@/pages/inbox"
import { ConnectionsPage } from "@/pages/connections"
import { AutomationsPage } from "@/pages/automations"
import { SettingsPage } from "@/pages/settings"

const pages = [
  {
    id: "inbox",
    get title() {
      return t("待播消息")
    },
    get description() {
      return t("让 ORIS 把新消息和离开期间的事情说给你听。")
    },
    icon: Inbox,
  },
  {
    id: "history",
    get title() {
      return t("播报记录")
    },
    get description() {
      return t("每次提醒，都有迹可循。")
    },
    icon: History,
  },
  {
    id: "connections",
    get title() {
      return t("接入")
    },
    get description() {
      return t("把你关心的消息，汇集到同一个地方。")
    },
    icon: Plug,
  },
  {
    id: "automations",
    get title() {
      return t("自动化")
    },
    get description() {
      return t("消息到达之后，交给你熟悉的工具。")
    },
    icon: Workflow,
  },
  {
    id: "settings",
    get title() {
      return t("设置")
    },
    get description() {
      return t("调整声音、在场感知与提醒习惯。")
    },
    icon: Settings,
  },
]

// Queue exact text supplied by the user, without asking the summary AI to rewrite it.
function SpeakDialog({
  open,
  onClose,
}: {
  open: boolean
  onClose: () => void
}) {
  useLanguage()

  const { perform, pending } = useWorkspace()
  const [text, setText] = useState("")
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (!text.trim()) return
    const ok = await perform(
      "speak",
      () => api.speak(text.trim()),
      t("文本已加入播报队列")
    )
    if (ok) {
      setText("")
      onClose()
    }
  }
  return (
    <Dialog
      open={open}
      onOpenChange={(value) => {
        if (!value && !pending.has("speak")) onClose()
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t("让 ORIS 说一句话")}</DialogTitle>
          <DialogDescription>
            {t("文本会原样进入队列，不经过 AI 改写。")}
          </DialogDescription>
        </DialogHeader>
        <form
          onSubmit={(event) => {
            void submit(event)
          }}
        >
          <FieldGroup>
            <Field>
              <FieldLabel htmlFor="speak-text">{t("播报内容")}</FieldLabel>
              <Textarea
                id="speak-text"
                value={text}
                onChange={(event) => setText(event.target.value)}
                placeholder={t("写下你希望 ORIS 说的话…")}
                rows={5}
                maxLength={10000}
                required
                autoFocus
              />
              <FieldDescription>
                {t(
                  "自动播放仍遵守在场、锁屏和勿扰规则。也可以在待播消息里手动播放。"
                )}
              </FieldDescription>
            </Field>
          </FieldGroup>

          <DialogFooter className="mt-6">
            <Button
              variant="outline"
              type="button"
              onClick={onClose}
              disabled={pending.has("speak")}
            >
              {t("取消")}
            </Button>
            <BusyButton
              type="submit"
              busy={pending.has("speak")}
              disabled={!text.trim()}
            >
              <AudioLines data-icon="inline-start" />
              {t("加入播报队列")}
            </BusyButton>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

// Show and control the one backend player shared by all pages.
function PlayerBar({ openSettings }: { openSettings: () => void }) {
  useLanguage()

  const { snapshot, perform, pending } = useWorkspace()
  const { playback, settings } = snapshot
  const current = snapshot.jobs.find((job) => job.id === playback.job_id)
  const playing = playback.status === "playing"
  const paused = playback.status === "paused"
  const busy = pending.has("player")
  const hasAudio = playing || paused
  const hasActive = Boolean(playback.job_id) || hasAudio
  const queueCount =
    snapshot.counts?.queued ??
    snapshot.jobs.filter((job) =>
      ["pending_summary", "queued", "synthesizing"].includes(job.status)
    ).length
  const progress = playback.duration_ms
    ? Math.min(100, (playback.elapsed_ms / playback.duration_ms) * 100)
    : 0
  const act = (action: "pause" | "resume" | "stop" | "skip") => {
    void perform("player", () => api.player(action))
  }
  return (
    <footer className="player-bar" aria-label={t("播放控制")}>
      <div className="player-controls">
        <Button
          size="icon"
          variant={hasAudio ? "default" : "secondary"}
          disabled={!hasAudio || busy}
          aria-label={playing ? t("暂停播放") : t("继续播放")}
          onClick={() => act(playing ? "pause" : "resume")}
        >
          {busy ? (
            <LoaderCircle className="animate-spin" />
          ) : playing ? (
            <Pause />
          ) : (
            <Play />
          )}
        </Button>
      </div>
      <div className="player-copy">
        <div className="player-title">
          {(!snapshot.history_lock.locked && current?.title) ||
            (settings.muted
              ? t("ORIS 已静音")
              : settings.paused
                ? t("自动播报已暂停")
                : settings.quiet
                  ? t("勿扰中，消息会替你留好")
                  : t("ORIS 随时待命"))}
        </div>
        <div className="player-meta">
          {playback.status === "synthesizing"
            ? t("正在生成语音…")
            : hasAudio
              ? `${paused ? t("已暂停") : t("正在播放")} · ${playbackTime(playback.elapsed_ms)}${playback.duration_ms ? ` / ${playbackTime(playback.duration_ms)}` : ""}`
              : queueCount > 0
                ? t("{0} 条消息等待播报", [queueCount])
                : t("没有正在播放的消息")}
        </div>
        {hasAudio && (
          <div
            className="player-track"
            role="progressbar"
            aria-label={t("播放进度")}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(progress)}
          >
            <div
              className="player-progress"
              style={{ width: `${progress}%` }}
            />
          </div>
        )}
      </div>
      <div className="player-controls">
        <Button
          size="icon"
          variant="ghost"
          aria-label={t("停止播放")}
          disabled={!hasActive || busy}
          onClick={() => act("stop")}
        >
          <Square />
        </Button>
        <Button
          size="icon"
          variant="ghost"
          aria-label={t("跳过当前消息")}
          disabled={!hasActive || busy}
          onClick={() => act("skip")}
        >
          <SkipForward />
        </Button>
      </div>
      <Button
        variant="ghost"
        size="sm"
        className="player-device"
        onClick={openSettings}
        disabled={snapshot.history_lock.locked}
        tooltip={t("设置声音与输出设备")}
        aria-label={t("设置声音与输出设备")}
      >
        <Volume2 data-icon="inline-start" />
        {settings.output_device === "default" ? t("系统输出") : t("音频输出")}
      </Button>
    </footer>
  )
}

// Keep navigation local to React; message and playback state come from Rust.
function DesktopWorkspace() {
  useLanguage()

  const {
    snapshot,
    loading,
    ready,
    refresh,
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
  const presenceText = preview
    ? t("界面预览")
    : presenceLabels[snapshot.presence.state] || t("等待检测")
  const [reviewResume, setReviewResume] = useState<ReviewDraft | null>(null)
  const [sourceDialogOpen, setSourceDialogOpen] = useState(false)
  const { route, navigate, startSetup, cancelSetup } = useSetupNavigation(
    snapshot,
    pending,
    actionCompletion,
    sourceDialogOpen || Boolean(confirmation)
  )
  useLayoutEffect(() => {
    setFeedbackContext(route.page)
  }, [route.page, setFeedbackContext])
  const [speakOpen, setSpeakOpen] = useState(false)
  const currentPage = pages.find((page) => page.id === route.page) || pages[0]
  const pendingCount =
    snapshot.counts?.unspoken ?? snapshot.jobs.filter(isUnspoken).length
  const locked = snapshot.history_lock.locked
  const coreState =
    snapshot.playback.status === "playing"
      ? "playing"
      : pending.has("presence:verify") || pending.has("presence:enroll")
        ? "checking"
        : "idle"
  return (
    <TooltipProvider delayDuration={300}>
      <div className="app-shell" data-sidebar-collapsed={collapsed}>
        <a className="sr-skip" href="#main-content">
          {t("跳到主要内容")}
        </a>
        <aside className="app-sidebar">
          <div className="brand">
            <PixelCore state={coreState} />
            <div className="brand-wordmark">
              <div className="brand-name">ORIS</div>
              <div className="brand-subtitle">{t("你的桌面声音助理")}</div>
            </div>
          </div>
          <Button
            className="sidebar-collapse"
            size="icon-sm"
            variant="ghost"
            aria-label={collapsed ? t("展开侧栏") : t("收起侧栏")}
            aria-expanded={!collapsed}
            onClick={toggleSidebar}
          >
            {collapsed ? <ChevronRight /> : <ChevronLeft />}
          </Button>
          {!locked && (
            <nav className="sidebar-nav" aria-label={t("主导航")}>
              {pages.map((page) => {
                const link = (
                  <button
                    className="nav-link"
                    onClick={() => navigate(page.id)}
                    aria-current={route.page === page.id ? "page" : undefined}
                    aria-label={page.title}
                  >
                    <page.icon aria-hidden="true" />
                    <span className="nav-label">{page.title}</span>
                    {page.id === "inbox" && pendingCount > 0 && (
                      <span className="nav-count">{pendingCount}</span>
                    )}
                  </button>
                )
                return (
                  <Tooltip key={page.id}>
                    <TooltipTrigger asChild>{link}</TooltipTrigger>
                    {collapsed && (
                      <TooltipContent side="right">{page.title}</TooltipContent>
                    )}
                  </Tooltip>
                )
              })}
            </nav>
          )}
          <div className="sidebar-bottom">
            <div
              className="sidebar-presence-compact"
              aria-hidden={!collapsed}
              inert={!collapsed}
            >
              <Button
                variant="ghost"
                size="icon"
                aria-label={t("在场状态：{0}。{1}。打开在场检测设置", [
                  presenceText,
                  snapshot.presence.reason,
                ])}
                disabled={locked}
                onClick={() => navigate("settings", "presence")}
              >
                {snapshot.presence.state === "present" ? (
                  <UserRound />
                ) : snapshot.presence.state === "away" ? (
                  <UserRoundX />
                ) : (
                  <CircleHelp />
                )}
              </Button>
            </div>
            <div
              className="sidebar-presence-copy"
              aria-hidden={collapsed}
              inert={collapsed}
            >
              <Tooltip>
                <TooltipTrigger asChild>
                  <div
                    className="presence-indicator"
                    tabIndex={snapshot.presence.reason ? 0 : undefined}
                  >
                    <span
                      className="status-dot"
                      data-state={snapshot.presence.state}
                    />
                    <span>
                      {preview
                        ? t("界面预览")
                        : presenceLabels[snapshot.presence.state] ||
                          t("等待检测")}
                    </span>
                  </div>
                </TooltipTrigger>
                {snapshot.presence.reason && (
                  <TooltipContent side="right">
                    {systemText(snapshot.presence.reason)}
                  </TooltipContent>
                )}
              </Tooltip>
              <p className="form-hint">
                {preview
                  ? t("本机功能尚未连接")
                  : snapshot.settings.paused
                    ? t("自动播报已暂停")
                    : !snapshot.settings.presence_enabled
                      ? t("手动播报模式")
                      : snapshot.settings.camera_assist_enabled
                        ? t("摄像头辅助感知")
                        : t("根据键鼠活动播报")}
              </p>
              <Button
                variant="ghost"
                size="sm"
                className="justify-start"
                onClick={() => navigate("settings", "presence")}
                disabled={locked}
              >
                {t("在场检测设置")}
                <Settings data-icon="inline-end" />
              </Button>
            </div>
          </div>
        </aside>
        <main id="main-content" className="app-main" tabIndex={-1}>
          <header className="topbar">
            <div>
              <h1 className="page-title">
                {locked ? "ORIS" : currentPage.title}
              </h1>
              <p className="page-subtitle">
                {locked
                  ? t("客户端已锁定，声音服务继续运行。")
                  : currentPage.description}
              </p>
            </div>
            <div className="topbar-actions">
              <BusyButton
                variant="outline"
                busy={
                  pending.has("check-and-speak") || snapshot.refresh.running
                }
                onClick={() =>
                  void perform("check-and-speak", api.checkAndSpeak)
                }
              >
                <RefreshCw data-icon="inline-start" />
                {t("检查并播报")}
              </BusyButton>
              {!locked && (
                <>
                  <Button variant="outline" onClick={() => setSpeakOpen(true)}>
                    <Plus data-icon="inline-start" />
                    {t("说一句话")}
                  </Button>
                  {snapshot.history_lock.enabled && (
                    <Button
                      variant="ghost"
                      size="icon"
                      aria-label={t("锁定客户端")}
                      disabled={pending.has("history-lock")}
                      onClick={() =>
                        void perform("history-lock", api.lockHistory)
                      }
                    >
                      <LockKeyhole />
                    </Button>
                  )}
                </>
              )}
              <Button
                variant={snapshot.settings.muted ? "secondary" : "ghost"}
                size="icon"
                aria-label={snapshot.settings.muted ? t("恢复播报") : t("静音")}
                aria-pressed={snapshot.settings.muted}
                disabled={pending.has("mute")}
                onClick={() =>
                  void perform("mute", () =>
                    api.setMuted(!snapshot.settings.muted)
                  )
                }
              >
                {snapshot.settings.muted ? <VolumeX /> : <Volume2 />}
              </Button>
            </div>
          </header>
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
            {loading ? (
              <div className="content-page flex flex-col gap-6">
                <Skeleton className="h-8 w-48" />
                <Skeleton className="h-24 w-full" />
                <Skeleton className="h-24 w-full" />
                <span className="sr-only" role="status">
                  {t("正在读取本机状态")}
                </span>
              </div>
            ) : !ready ? (
              <Empty className="empty-panel">
                <EmptyHeader>
                  <EmptyMedia variant="icon">
                    <CircleAlert />
                  </EmptyMedia>
                  <EmptyTitle>{t("暂时无法连接本机服务")}</EmptyTitle>
                  <EmptyDescription>
                    {t(
                      "配置和消息尚未读取。可以重试连接，上方提示会保留具体原因。"
                    )}
                  </EmptyDescription>
                </EmptyHeader>
                <Button
                  variant="outline"
                  onClick={() => {
                    void refresh()
                  }}
                >
                  {t("重新连接")}
                </Button>
              </Empty>
            ) : locked ? (
              <HistoryLock />
            ) : route.page === "inbox" ? (
              <InboxPage
                key={route.key}
                initialJobId={
                  route.section.startsWith("job:")
                    ? route.section.slice(4)
                    : undefined
                }
                navigate={navigate}
                onSetupStart={startSetup}
              />
            ) : route.page === "history" ? (
              <InboxPage
                key={route.key}
                history
                navigate={navigate}
                initialJobId={
                  route.section.startsWith("job:")
                    ? route.section.slice(4)
                    : undefined
                }
              />
            ) : route.page === "connections" ? (
              <ConnectionsPage
                onConfigureSms={() => navigate("settings", "summary")}
                onConnectionSettings={() => navigate("settings", "connection")}
                reviewResume={reviewResume}
                onConfigureReview={(draft) => {
                  setReviewResume(draft)
                  navigate("settings", "summary-review")
                }}
                onReviewDraftChange={setReviewResume}
                onViewReviewSummary={(id) => {
                  void refresh().then((ok) => {
                    if (ok) navigate("inbox", `job:${id}`)
                  })
                }}
                key={route.key}
                initialSection={route.section}
                onBlockingChange={setSourceDialogOpen}
              />
            ) : route.page === "automations" ? (
              <AutomationsPage />
            ) : (
              <SettingsPage
                onReturnToReview={
                  reviewResume
                    ? () => navigate("connections", "mail-review")
                    : undefined
                }
                key={route.key}
                initialSection={route.section}
                onSectionChange={cancelSetup}
              />
            )}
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
    </TooltipProvider>
  )
}

// Permissions are requested by individual features, never as a global entry gate.
export function App() {
  useLanguage()

  return (
    <PermissionsProvider>
      <WorkspaceProvider>
        <DesktopWorkspace />
      </WorkspaceProvider>
    </PermissionsProvider>
  )
}
export default App
