import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Explain optional system permissions without blocking the workspace.
import { Camera, Check, FolderLock, Keyboard, Monitor } from "lucide-react"
import { usePermissions } from "@/lib/permissions"
import type { PresenceAction } from "@/lib/api"
import { Badge } from "@/components/ui/badge"
import { BusyButton } from "@/components/oris/form-controls"

export function PermissionList({
  platform,
  guided = false,
}: { platform?: string; guided?: boolean } = {}) {
  useLanguage()

  const { report, checking, checked, preview, pendingAction, request } =
    usePermissions()
  const items = [
    {
      key: "camera",
      title: t("摄像头"),
      reason: t("核验本人身份，图像仅在本机处理。"),
      status: report?.camera || "unknown",
      icon: Camera,
      request: "request_camera" as PresenceAction,
      settings: "open_camera_settings" as PresenceAction,
    },
    {
      key: "accessibility",
      title: t("辅助功能"),
      reason: t("读取可见通知，补充消息采集。"),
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
      title: t("输入监控"),
      reason: t("感知键鼠活动，不记录输入内容。"),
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
      title: t("完全磁盘访问"),
      reason: t("读取所选应用的系统通知和已启用的短信来源。"),
      status: report?.full_disk_access || "unknown",
      icon: FolderLock,
      request: "open_full_disk_settings" as PresenceAction,
      settings: "open_full_disk_settings" as PresenceAction,
    },
  ]
  const labels: Record<string, string> = {
    authorized: t("已授权"),
    denied: t("未授权"),
    restricted: t("系统限制"),
    not_determined: t("未授权"),
    unknown: t("待核验"),
    unavailable: t("当前无法核验"),
  }
  const visible = items.filter(
    (item) => !platform || platform === "macos" || item.key === "camera"
  )
  const authorized = visible.filter(
    (item) => !preview && item.status === "authorized"
  )
  const actionable = visible.filter(
    (item) => preview || item.status !== "authorized"
  )
  return (
    <>
      {checking && checked && (
        <p className="form-hint" role="status">
          {t("正在重新检查权限…")}
        </p>
      )}
      <div
        className="permission-list"
        data-guided={guided || undefined}
        aria-busy={checking}
      >
        {(guided ? visible : actionable).map((item) => {
          const granted = !preview && item.status === "authorized"
          const canTryCamera =
            !preview &&
            platform === "windows" &&
            item.key === "camera" &&
            !["denied", "restricted", "unavailable"].includes(item.status)
          const reason =
            guided &&
            item.key === "full_disk_access" &&
            item.status === "denied"
              ? t("用于通知和短信。当前后台访问受限。")
              : canTryCamera
                ? t("可在“播报与在场”中测试，系统届时会检查权限。")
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
                  {(!guided ||
                    preview ||
                    ["restricted", "unavailable"].includes(item.status)) && (
                    <Badge variant="outline">
                      {preview
                        ? t("预览 · 未核验")
                        : checking && !checked
                          ? t("正在检查")
                          : item.key === "full_disk_access" &&
                              item.status === "denied"
                            ? t("后台访问受限")
                            : labels[item.status] || t("待核验")}
                    </Badge>
                  )}
                </div>
                <p>{systemText(reason)}</p>
                {!guided &&
                  item.key === "full_disk_access" &&
                  report?.full_disk_detail && (
                    <p className="permission-detail">
                      {item.status === "denied"
                        ? t(
                            "当前后台服务无法访问受保护文件。如果系统开关已打开，请核对授权的 ORIS 版本并重启其后台服务。"
                          )
                        : systemText(report.full_disk_detail)}
                    </p>
                  )}
              </div>
              <div className="permission-actions">
                {guided && granted ? (
                  <span className="guided-granted">
                    <Check aria-hidden="true" />
                    {t("已授权")}
                  </span>
                ) : canTryCamera ? (
                  <Badge variant="outline">{t("可直接测试")}</Badge>
                ) : (
                  <BusyButton
                    variant="outline"
                    size="sm"
                    aria-label={
                      action.startsWith("open_")
                        ? t("打开{0}设置", [item.title])
                        : t("授权{0}", [item.title])
                    }
                    disabled={
                      preview ||
                      item.status === "unavailable" ||
                      Boolean(pendingAction)
                    }
                    busy={pendingAction === action}
                    onClick={() => {
                      void request(action)
                    }}
                  >
                    {action.startsWith("open_") ? t("打开设置") : t("授权")}
                  </BusyButton>
                )}
              </div>
            </div>
          )
        })}
        {!guided && authorized.length > 0 && (
          <div className="permission-summary">
            <span className="permission-summary-label">
              <Check aria-hidden="true" />
              {t("已授权")}
            </span>
            <ul aria-label={t("已授权权限")}>
              {authorized.map((item) => (
                <li key={item.key} aria-label={t("{0}已授权", [item.title])}>
                  {item.title}
                </li>
              ))}
            </ul>
          </div>
        )}
      </div>
    </>
  )
}
