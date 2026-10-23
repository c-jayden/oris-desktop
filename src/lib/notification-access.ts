import { t } from "@/lib/i18n"
// Never show a raw native/database error as permission guidance.
export function notificationAccessMessage(
  access: Record<string, unknown>
): string {
  const state = access.database_status || access.status
  const banner = access.accessibility === true ? t(" 可尝试读取可见横幅。") : ""
  switch (state) {
    case "permission_required":
      return (
        t("请在系统设置中允许 ORIS 完全磁盘访问，然后退出并重新打开应用。") +
        banner
      )
    case "unsupported_schema":
      return t("通知存储格式暂不受支持，并非权限不足。") + banner
    case "not_found":
      return (
        t("未找到通知数据库，可能与系统版本或尚未生成通知历史有关。") + banner
      )
    case "read_error":
    case "error":
      return t("通知存储暂时无法读取，应用会自动检查。") + banner
    case "readable":
    case "available":
      return t("可读取已启用应用的通知，不保证覆盖全部通知。")
    case "banner_only":
      return t("目前仅能尝试读取可见横幅，通知历史暂不可用。")
    default:
      return t("应用会自动检查通知读取能力。")
  }
}
