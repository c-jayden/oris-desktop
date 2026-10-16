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
      reason: "读取所选应用的系统通知和已启用的短信来源。",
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
  const visible = items.filter(item => !platform || platform === "macos" || item.key === "camera")
  const authorized = visible.filter(item => !preview && item.status === "authorized")
  const actionable = visible.filter(item => preview || item.status !== "authorized")
  return (
    <>
      {checking && checked && <p className="form-hint" role="status">正在重新检查权限…</p>}
    <div className="permission-list" aria-busy={checking}>
      {actionable.map((item) => {
        const canTryCamera = !preview && platform === "windows" &&
          item.key === "camera" &&
          !["denied", "restricted", "unavailable"].includes(item.status)
        const reason =
          canTryCamera
            ? "可在“播报与在场”中测试，系统届时会检查权限。"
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
                {(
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
              ) : (
                <BusyButton
                  variant="outline"
                  size="sm"
                  aria-label={action.startsWith("open_") ? `打开${item.title}设置` : `授权${item.title}`}
                  disabled={preview || item.status === "unavailable" || Boolean(pendingAction)}
                  busy={pendingAction === action}
                  onClick={() => {
                    void request(action)
                  }}
                >
                  {action.startsWith("open_") ? "打开设置" : "授权"}
                </BusyButton>
              )}
            </div>
          </div>
        )
      })}
      {authorized.length > 0 && <div className="permission-summary">
        <span className="permission-summary-label"><Check aria-hidden="true" />已授权</span>
        <ul aria-label="已授权权限">{authorized.map(item => <li key={item.key} aria-label={`${item.title}已授权`}>{item.title}</li>)}</ul>
      </div>}
    </div>
    </>
  )
}

