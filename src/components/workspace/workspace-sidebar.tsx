import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Render page navigation, message counts and the current presence indicator.
import { PixelCore } from "@/components/oris/pixel-core"
import { Button } from "@/components/ui/button"
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip"
import { isUnspoken, presenceLabels } from "@/lib/presentation"
import { useWorkspace } from "@/lib/workspace"
import {
  ChevronLeft,
  ChevronRight,
  CircleHelp,
  Settings,
  UserRound,
  UserRoundX,
} from "lucide-react"

import { pages } from "./navigation"

export function WorkspaceSidebar({
  page: pageId,
  collapsed,
  toggleSidebar,
  navigate,
}: {
  page: string
  collapsed: boolean
  toggleSidebar: () => void
  navigate: (page: string, section?: string) => void
}) {
  useLanguage()
  const { snapshot, pending, preview } = useWorkspace()
  const locked = snapshot.history_lock.locked
  const presenceText = preview
    ? t("界面预览")
    : presenceLabels[snapshot.presence.state] || t("等待检测")
  const pendingCount =
    snapshot.counts?.unspoken ?? snapshot.jobs.filter(isUnspoken).length
  const coreState =
    snapshot.playback.status === "playing"
      ? "playing"
      : pending.has("presence:verify") || pending.has("presence:enroll")
        ? "checking"
        : "idle"
  return (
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
                aria-current={pageId === page.id ? "page" : undefined}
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
              <div key={page.id} className="contents">
                {page.id === "connections" && (
                  <div
                    className="sidebar-nav-divider"
                    role="separator"
                    aria-hidden="true"
                  />
                )}
                <Tooltip>
                  <TooltipTrigger asChild>{link}</TooltipTrigger>
                  {collapsed && (
                    <TooltipContent side="right">{page.title}</TooltipContent>
                  )}
                </Tooltip>
              </div>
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
                    : presenceLabels[snapshot.presence.state] || t("等待检测")}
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
  )
}
