// App entry, workspace access, navigation, and shared player controls.
import { useState, type FormEvent } from "react"
import {
  AudioLines,
  CircleAlert,
  History,
  Inbox,
  Info,
  LoaderCircle,
  LockKeyhole,
  Moon,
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
import { api } from "@/lib/api"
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
    title: "待播消息",
    description: "让 ORIS 把新消息和离开期间的事情说给你听。",
    icon: Inbox,
  },
  {
    id: "history",
    title: "播报记录",
    description: "每次提醒，都有迹可循。",
    icon: History,
  },
  {
    id: "connections",
    title: "接入",
    description: "把你关心的消息，汇集到同一个地方。",
    icon: Plug,
  },
  {
    id: "automations",
    title: "自动化",
    description: "消息到达之后，交给你熟悉的工具。",
    icon: Workflow,
  },
  {
    id: "settings",
    title: "设置",
    description: "调整声音、在场感知与提醒习惯。",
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
  const { perform, pending } = useWorkspace()
  const [text, setText] = useState("")
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (!text.trim()) return
    const ok = await perform(
      "speak",
      () => api.speak(text.trim()),
      "文本已加入播报队列"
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
          <DialogTitle>让 ORIS 说一句话</DialogTitle>
          <DialogDescription>
            文本会原样进入队列，不经过 AI 改写。
          </DialogDescription>
        </DialogHeader>
        <form
          onSubmit={(event) => {
            void submit(event)
          }}
        >
          <FieldGroup>
            <Field>
              <FieldLabel htmlFor="speak-text">播报内容</FieldLabel>
              <Textarea
                id="speak-text"
                value={text}
                onChange={(event) => setText(event.target.value)}
                placeholder="写下你希望 ORIS 说的话…"
                rows={5}
                maxLength={10000}
                required
                autoFocus
              />
              <FieldDescription>
                自动播放仍遵守在场、锁屏和勿扰规则。也可以在待播消息里手动播放。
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
              取消
            </Button>
            <BusyButton
              type="submit"
              busy={pending.has("speak")}
              disabled={!text.trim()}
            >
              <AudioLines data-icon="inline-start" />
              加入播报队列
            </BusyButton>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

// Show and control the one backend player shared by all pages.
function PlayerBar({ openSettings }: { openSettings: () => void }) {
  const { snapshot, perform, pending } = useWorkspace()
  const { playback, settings } = snapshot
  const current = snapshot.jobs.find((job) => job.id === playback.job_id)
  const playing = playback.status === "playing"
  const paused = playback.status === "paused"
  const busy = pending.has("player")
  const hasAudio = playing || paused
  const hasActive = Boolean(playback.job_id) || hasAudio
  const queueCount = snapshot.jobs.filter((job) =>
    ["pending_summary", "queued", "synthesizing"].includes(job.status)
  ).length
  const progress = playback.duration_ms
    ? Math.min(100, (playback.elapsed_ms / playback.duration_ms) * 100)
    : 0
  const act = (action: "pause" | "resume" | "stop" | "skip") => {
    void perform("player", () => api.player(action))
  }
  return (
    <footer className="player-bar" aria-label="播放控制">
      <div className="player-controls">
        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              size="icon"
              variant={hasAudio ? "default" : "secondary"}
              disabled={!hasAudio || busy}
              aria-label={playing ? "暂停播放" : "继续播放"}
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
          </TooltipTrigger>
          <TooltipContent>{playing ? "暂停播放" : "继续播放"}</TooltipContent>
        </Tooltip>
      </div>
      <div className="player-copy">
        <div className="player-title">
          {(!snapshot.history_lock.locked && current?.title) ||
            (settings.muted ? "ORIS 已静音" :
            (settings.paused
              ? "自动播报已暂停"
              : settings.quiet
                ? "勿扰中，消息会替你留好"
                : "ORIS 随时待命"))}
        </div>
        <div className="player-meta">
          {playback.status === "synthesizing"
            ? "正在生成语音…"
            : hasAudio
            ? `${paused ? "已暂停" : "正在播放"} · ${playbackTime(playback.elapsed_ms)}${playback.duration_ms ? ` / ${playbackTime(playback.duration_ms)}` : ""}`
            : queueCount > 0
              ? `${queueCount} 条消息等待播报`
              : "没有正在播放的消息"}
        </div>
        {hasAudio && (
          <div
            className="player-track"
            role="progressbar"
            aria-label="播放进度"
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
        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              size="icon"
              variant="ghost"
              aria-label="停止播放"
              disabled={!hasActive || busy}
              onClick={() => act("stop")}
            >
              <Square />
            </Button>
          </TooltipTrigger>
          <TooltipContent>停止播放</TooltipContent>
        </Tooltip>
        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              size="icon"
              variant="ghost"
              aria-label="跳过当前消息"
              disabled={!hasActive || busy}
              onClick={() => act("skip")}
            >
              <SkipForward />
            </Button>
          </TooltipTrigger>
          <TooltipContent>跳过当前消息</TooltipContent>
        </Tooltip>
      </div>
      <Button
        variant="ghost"
        size="sm"
        className="player-device"
        onClick={openSettings}
        disabled={snapshot.history_lock.locked}
        aria-label="设置声音与输出设备"
      >
        <Volume2 data-icon="inline-start" />
        {settings.output_device === "default" ? "系统输出" : "音频输出"}
      </Button>
    </footer>
  )
}

// Keep navigation local to React; message and playback state come from Rust.
function DesktopWorkspace() {
  const {
    snapshot,
    loading,
    ready,
    refresh,
    preview,
    pending,
    actionCompletion,
    saveSettings,
    perform,
    confirmation,
    closeConfirmation,
    executeConfirmation,
  } = useWorkspace()
  const [sourceDialogOpen, setSourceDialogOpen] = useState(false)
  const { route, navigate, startSetup, cancelSetup } = useSetupNavigation(
    snapshot,
    pending,
    actionCompletion,
    sourceDialogOpen || Boolean(confirmation)
  )
  const [speakOpen, setSpeakOpen] = useState(false)
  const currentPage = pages.find((page) => page.id === route.page) || pages[0]
  const pendingCount = snapshot.jobs.filter(isUnspoken).length
  const locked = snapshot.history_lock.locked
  const coreState =
    snapshot.playback.status === "playing"
      ? "playing"
      : pending.has("presence:verify") || pending.has("presence:enroll")
        ? "checking"
        : "idle"
  return (
    <TooltipProvider delayDuration={300}>
      <div className="app-shell">
        <a className="sr-skip" href="#main-content">
          跳到主要内容
        </a>
        <aside className="app-sidebar">
          <div className="brand">
            <PixelCore state={coreState} />
            <div className="brand-wordmark">
              <div className="brand-name">ORIS</div>
              <div className="brand-subtitle">你的桌面声音助理</div>
            </div>
          </div>
          {!locked && <nav className="sidebar-nav" aria-label="主导航">
            {pages.map((page) => (
              <button
                key={page.id}
                className="nav-link"
                onClick={() => navigate(page.id)}
                aria-current={route.page === page.id ? "page" : undefined}
                aria-label={page.title}
                title={page.title}
              >
                <page.icon aria-hidden="true" />
                <span className="nav-label">{page.title}</span>
                {page.id === "inbox" && pendingCount > 0 && (
                  <span className="nav-count">{pendingCount}</span>
                )}
              </button>
            ))}
          </nav>}
          <div className="sidebar-bottom">
            <div
              className="presence-indicator"
              title={snapshot.presence.reason}
            >
              <span
                className="status-dot"
                data-state={snapshot.presence.state}
              />
              <span>
                {preview
                  ? "界面预览"
                  : presenceLabels[snapshot.presence.state] || "等待检测"}
              </span>
            </div>
            <p className="form-hint">
              {preview
                ? "本机功能尚未连接"
                : snapshot.settings.paused
                  ? "自动播报已暂停"
                  : !snapshot.settings.presence_enabled
                    ? "手动播报模式"
                    : snapshot.settings.camera_assist_enabled
                      ? "摄像头辅助感知"
                      : "根据键鼠活动播报"}
            </p>
            <Button
              variant="ghost"
              size="sm"
              className="justify-start px-0"
              onClick={() => navigate("settings", "presence")}
              disabled={locked}
            >
              在场检测设置
              <Settings data-icon="inline-end" />
            </Button>
          </div>
        </aside>
        <main id="main-content" className="app-main" tabIndex={-1}>
          <header className="topbar">
            <div>
              <h1 className="page-title">{locked ? "ORIS" : currentPage.title}</h1>
              <p className="page-subtitle">{locked ? "客户端已锁定，声音服务继续运行。" : currentPage.description}</p>
            </div>
            <div className="topbar-actions">
              <BusyButton variant="outline" busy={pending.has("check-and-speak") || snapshot.refresh.running} onClick={() => void perform("check-and-speak", api.checkAndSpeak)}>
                <RefreshCw data-icon="inline-start" />检查并播报
              </BusyButton>
              <Button variant={snapshot.settings.muted ? "secondary" : "ghost"} size="icon" aria-label={snapshot.settings.muted ? "取消静音" : "静音"} aria-pressed={snapshot.settings.muted} disabled={pending.has("mute")} onClick={() => void perform("mute", () => api.setMuted(!snapshot.settings.muted))}>
                {snapshot.settings.muted ? <VolumeX /> : <Volume2 />}
              </Button>
              {!locked && <>
              <Tooltip>
                <TooltipTrigger asChild>
                  <Button
                    variant={snapshot.settings.quiet ? "secondary" : "ghost"}
                    size="icon"
                    aria-label={
                      snapshot.settings.quiet ? "关闭勿扰" : "开启勿扰"
                    }
                    aria-pressed={snapshot.settings.quiet}
                    disabled={pending.has("settings")}
                    onClick={() => {
                      void saveSettings({ quiet: !snapshot.settings.quiet })
                    }}
                  >
                    <Moon />
                  </Button>
                </TooltipTrigger>
                <TooltipContent>
                  {snapshot.settings.quiet ? "关闭勿扰" : "开启勿扰"}
                </TooltipContent>
              </Tooltip>
              <Tooltip>
                <TooltipTrigger asChild>
                  <Button
                    variant={snapshot.settings.paused ? "secondary" : "ghost"}
                    size="icon"
                    aria-label={
                      snapshot.settings.paused ? "恢复自动播报" : "暂停自动播报"
                    }
                    aria-pressed={snapshot.settings.paused}
                    disabled={pending.has("settings")}
                    onClick={() => {
                      void saveSettings({ paused: !snapshot.settings.paused })
                    }}
                  >
                    {snapshot.settings.paused ? <Play /> : <Pause />}
                  </Button>
                </TooltipTrigger>
                <TooltipContent>
                  {snapshot.settings.paused ? "恢复自动播报" : "暂停自动播报"}
                </TooltipContent>
              </Tooltip>
              <Button variant="outline" onClick={() => setSpeakOpen(true)}>
                <Plus data-icon="inline-start" />
                说一句话
              </Button>
              {snapshot.history_lock.enabled && <Button variant="ghost" size="icon" aria-label="锁定客户端" disabled={pending.has("history-lock")} onClick={() => void perform("history-lock", api.lockHistory)}><LockKeyhole /></Button>}
              </>}
            </div>
          </header>
          {preview && (
            <div className="preview-banner">
              <Info />
              <span>
                界面预览 · 本机通知、摄像头和语音服务尚未连接，请在桌面应用中使用。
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
                  正在读取本机状态
                </span>
              </div>
            ) : !ready ? (
              <Empty className="empty-panel">
                <EmptyHeader>
                  <EmptyMedia variant="icon">
                    <CircleAlert />
                  </EmptyMedia>
                  <EmptyTitle>暂时无法连接本机服务</EmptyTitle>
                  <EmptyDescription>
                    配置和消息尚未读取。可以重试连接，上方提示会保留具体原因。
                  </EmptyDescription>
                </EmptyHeader>
                <Button
                  variant="outline"
                  onClick={() => {
                    void refresh()
                  }}
                >
                  重新连接
                </Button>
              </Empty>
            ) : locked ? (
              <HistoryLock />
            ) : route.page === "inbox" ? (
              <InboxPage
                key="inbox"
                navigate={navigate}
                onSetupStart={startSetup}
              />
            ) : route.page === "history" ? (
              <InboxPage key="history" history navigate={navigate} />
            ) : route.page === "connections" ? (
              <ConnectionsPage
                key={route.key}
                initialSection={route.section}
                onBlockingChange={setSourceDialogOpen}
              />
            ) : route.page === "automations" ? (
              <AutomationsPage />
            ) : (
              <SettingsPage
                key={route.key}
                initialSection={route.section}
                onSectionChange={cancelSetup}
              />
            )}
          </div>
          <PlayerBar openSettings={() => navigate("settings", "voice")} />
        </main>
        {!locked && <SpeakDialog open={speakOpen} onClose={() => setSpeakOpen(false)} />}
        {!locked && <ConfirmDialog
          confirmation={confirmation}
          busy={pending.has("confirm")}
          onClose={closeConfirmation}
          onConfirm={executeConfirmation}
        />}
      </div>
    </TooltipProvider>
  )
}

// Permissions are requested by individual features, never as a global entry gate.
export function App() {
  return (
    <PermissionsProvider>
      <WorkspaceProvider>
        <DesktopWorkspace />
      </WorkspaceProvider>
    </PermissionsProvider>
  )
}
export default App
