// Explain optional system permissions without blocking the workspace.
import {
  Camera,
  Check,
  FolderLock,
  Keyboard,
  Monitor,
} from "lucide-react"
import { usePermissions } from "@/lib/permissions"
import type { PresenceAction } from "@/lib/api"
import { Badge } from "@/components/ui/badge"
import { BusyButton } from "@/components/oris/form-controls"

export function PermissionList({ platform }: { platform?: string } = {}) {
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
      {items.filter((item) => !platform || platform === "macos" || item.key === "camera").map((item) => {
        const granted = !preview && item.status === "authorized"
        const canTryCamera = !preview && platform === "windows" &&
          item.key === "camera" && !granted &&
          !["denied", "restricted", "unavailable"].includes(item.status)
        // Listening access can come from Accessibility, not a separate switch.
        const listeningReady = granted && item.key === "input_monitoring"
        const grantedLabel = listeningReady ? "已就绪" : "已授权"
        const reason =
          canTryCamera
            ? "可在“播报与在场”中测试或录入。实际访问时由系统检查摄像头权限。"
            : listeningReady && report?.accessibility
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
              {canTryCamera ? (
                <Badge variant="outline">可直接测试</Badge>
              ) : granted ? (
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
                  disabled={preview || item.status === "unavailable" || Boolean(pendingAction)}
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

