// Translate native SMS access states into permission guidance without treating unknown states as denial.
import { t } from "@/lib/i18n"
export function smsAccessPresentation(
  access: Record<string, unknown>,
  unsupported = false,
  enabled = false
) {
  if (unsupported)
    return {
      title: t("此平台暂不支持短信"),
      detail: t("请在 Mac 上使用短信接入。"),
      authorize: false,
    }
  if (access.available === true)
    return {
      title: enabled ? t("等待新短信") : t("读取权限可用"),
      detail: t("本机已可读取；iPhone 短信同步需单独开启。"),
      authorize: false,
    }
  if (access.status === "permission_required")
    return {
      title: t("需要允许读取短信"),
      detail: t(
        "在系统设置中允许 ORIS 完全磁盘访问。返回后自动检测。若系统提示需要重新打开，请退出并重新打开 ORIS。"
      ),
      authorize: true,
    }
  if (access.status === "not_found")
    return {
      title: t("尚未找到信息存储"),
      detail: t("先在 Mac「信息」中开启 iPhone 短信同步。"),
      authorize: false,
    }
  if (access.status === "unsupported_schema")
    return {
      title: t("当前信息格式暂不支持"),
      detail: t("暂时无法读取短信，可查看接入说明。"),
      authorize: false,
    }
  if (access.status === "read_error")
    return {
      title: t("暂时无法读取短信"),
      detail: t("稍后会自动重试，可查看接入说明。"),
      authorize: false,
    }
  return {
    title: t("正在检查读取权限"),
    detail: t("自动检查不会申请授权或读取短信正文。"),
    authorize: false,
  }
}
