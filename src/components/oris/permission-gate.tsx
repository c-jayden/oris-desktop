// Explain each required permission and keep the workspace closed until checks pass.
import type { ReactNode } from "react"
import {
  ArrowRight,
  Camera,
  Check,
  CircleAlert,
  FolderLock,
  Info,
  Keyboard,
  LoaderCircle,
  Monitor,
  RefreshCw,
} from "lucide-react"
import { usePermissions } from "@/lib/permissions"
import type { PresenceAction } from "@/lib/api"
import { Badge } from "@/components/ui/badge"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { BusyButton } from "@/components/oris/form-controls"
import { PixelCore } from "@/components/oris/pixel-core"

export function PermissionList() {
  const { report, checking, checked, preview, pendingAction, request } =
    usePermissions()
  const items = [
    {
      key: "camera",
      title: "摄像头",
      reason: "核验本人身份，图像仅在本机处理。",
      status: report?.camera || "unknown",
      icon: Camera,
      request: "request_camera" as PresenceAction,
      settings: "open_camera_settings" as PresenceAction,
    },
    {
      key: "accessibility",
      title: "辅助功能",
      reason: "读取可见通知，补充消息采集。",
      status: report
        ? report.accessibility
          ? "authorized"
          : "denied"
        : "unknown",
      icon: Monitor,
      request: "request_accessibility" as PresenceAction,
      settings: "open_accessibility_settings" as PresenceAction,
    },
    {
      key: "input_monitoring",
      title: "输入监控",
      reason: "感知键鼠活动，不记录输入内容。",
      status: report
        ? report.input_monitoring
          ? "authorized"
          : "denied"
        : "unknown",
      icon: Keyboard,
      request: "request_input_monitoring" as PresenceAction,
      settings: "open_input_monitoring_settings" as PresenceAction,
    },
    {
      key: "full_disk_access",
      title: "完全磁盘访问",
      reason: "只读接收所选应用的系统通知。",
      status: report?.full_disk_access || "unknown",
      icon: FolderLock,
      request: "open_full_disk_settings" as PresenceAction,
      settings: "open_full_disk_settings" as PresenceAction,
    },
  ]
  const labels: Record<string, string> = {
    authorized: "已授权",
    denied: "未授权",
    restricted: "系统限制",
    not_determined: "未授权",
    unknown: "待核验",
    unavailable: "当前无法核验",
  }
  return (
    <div className="permission-list">
      {items.map((item) => {
        const granted = !preview && item.status === "authorized"
        // Listening access can come from Accessibility, not a separate switch.
        const listeningReady = granted && item.key === "input_monitoring"
        const grantedLabel = listeningReady ? "已就绪" : "已授权"
        const reason =
          listeningReady && report?.accessibility
            ? "辅助功能已覆盖键鼠监听，无需重复授权；不记录输入内容。"
            : item.reason
        const action =
          item.key === "camera" &&
          ["denied", "restricted"].includes(item.status)
            ? item.settings
            : item.request
        return (
          <div className="permission-row permission-setup-row" key={item.key}>
            <div className="permission-copy">
              <div className="permission-title-row">
                <item.icon aria-hidden="true" />
                <strong>{item.title}</strong>
                {!granted && (
                  <Badge variant="outline">
                    {preview
                      ? "预览 · 未核验"
                      : checking && !checked
                        ? "正在检查"
                        : labels[item.status] || "待核验"}
                  </Badge>
                )}
              </div>
              <p>{reason}</p>
              {item.key === "full_disk_access" && report?.full_disk_detail && (
                <p className="permission-detail">{report.full_disk_detail}</p>
              )}
            </div>
            <div className="permission-actions">
              {granted ? (
                <Badge
                  variant="success"
                  className="permission-granted"
                  aria-label={`${item.title}${grantedLabel}`}
                >
                  <Check data-icon="inline-start" aria-hidden="true" />
                  {grantedLabel}
                </Badge>
              ) : (
                <BusyButton
                  variant="outline"
                  size="sm"
                  aria-label={`授权${item.title}`}
                  disabled={preview || Boolean(pendingAction)}
                  busy={pendingAction === action}
                  onClick={() => {
                    void request(action)
                  }}
                >
                  授权
                </BusyButton>
              )}
            </div>
          </div>
        )
      })}
    </div>
  )
}

export function PermissionGate({ children }: { children: ReactNode }) {
  const {
    report,
    allGranted,
    accepted,
    preview,
    checking,
    refreshing,
    entering,
    checked,
    error,
    pendingAction,
    refresh,
    enter,
  } = usePermissions()
  if (allGranted && accepted) return children
  const grantedCount =
    report && !preview
      ? [
          report.camera === "authorized",
          report.accessibility,
          report.input_monitoring,
          report.full_disk_access === "authorized",
        ].filter(Boolean).length
      : 0
  return (
    <main className="permission-gate" aria-labelledby="permission-heading">
      <div className="permission-gate-content">
        <div className="permission-gate-brand">
          <PixelCore />
          <span>ORIS</span>
        </div>
        {/* Keep the main actions visible even when a long status message needs scrolling. */}
        <section className="permission-gate-body" aria-label="权限清单">
          <header className="permission-gate-heading">
            <h1 id="permission-heading">准备好系统权限</h1>
            <p>完成所需系统授权，即可进入 ORIS。</p>
          </header>
          {preview && (
            <Alert className="mb-5">
              <Info />
              <AlertDescription>
                当前是浏览器界面预览，无法读取或授予真实 macOS 权限。请在 ORIS
                桌面应用中完成授权。
              </AlertDescription>
            </Alert>
          )}
          {error && (
            <Alert variant="destructive" className="mb-5">
              <CircleAlert />
              <AlertDescription>{error}</AlertDescription>
            </Alert>
          )}
          <PermissionList />
          <div className="permission-gate-note">
            <Info aria-hidden="true" />
            <p>
              {!preview && import.meta.env.DEV
                ? "开发模式下，系统权限可能显示为启动它的终端。验收 ORIS 自身权限时，请打开打包后的 ORIS Desktop.app。"
                : "授权后返回此处会自动刷新；若系统要求重新打开应用，请按提示操作。"}
            </p>
          </div>
        </section>
        <footer className="permission-gate-footer">
          <div role="status" aria-live="polite">
            {preview ? (
              "真实授权尚未核验"
            ) : checking && !checked ? (
              <>
                <LoaderCircle className="animate-spin" />
                正在检查系统权限
              </>
            ) : allGranted ? (
              <>
                <Check />
                四项权限已就绪
              </>
            ) : (
              `${grantedCount} / 4 项已就绪`
            )}
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <BusyButton
              variant="outline"
              disabled={preview || Boolean(pendingAction)}
              busy={refreshing}
              onClick={() => {
                void refresh()
              }}
            >
              <RefreshCw data-icon="inline-start" />
              刷新状态
            </BusyButton>
            <BusyButton
              disabled={!allGranted || preview || Boolean(pendingAction)}
              busy={entering}
              onClick={() => {
                void enter()
              }}
            >
              进入 ORIS
              <ArrowRight data-icon="inline-end" />
            </BusyButton>
          </div>
        </footer>
      </div>
    </main>
  )
}
