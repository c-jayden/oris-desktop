// Setup checks describe current readiness; temporary identity expiry is not a reset.
import type { Snapshot, Source } from "./api"
export function sourceReady(snapshot: Snapshot, source: Source): boolean {
  if (!source.enabled) return false
  if (source.kind === "notification")
    return (
      snapshot.settings.notifications_enabled &&
      snapshot.diagnostics.notification_access.available === true &&
      Boolean(source.config.bundle_id)
    )
  if (source.kind === "mail")
    return Boolean(
      source.config.password_configured &&
      snapshot.onboarding?.mail_tested[source.id]
    )
  if (source.kind === "webhook")
    return Boolean(
      source.token_hint &&
      snapshot.settings.server.enabled &&
      snapshot.diagnostics.api_running
    )
  return false
}
export function setupSteps(snapshot: Snapshot) {
  const voice = Boolean(snapshot.onboarding?.voice_tested)
  const source = snapshot.sources.some((item) => sourceReady(snapshot, item))
  const identity =
    snapshot.presence.enrolled &&
    snapshot.settings.presence_enabled &&
    !snapshot.presence.identity_storage_error
  const sample = Boolean(snapshot.onboarding?.sample_completed)
  return [
    {
      id: "identity",
      title: "认识坐在屏幕前的你",
      description: identity
        ? "已录入本人身份并开启在场检测"
        : snapshot.presence.identity_storage_error
          ? "身份档案暂不可读，请在设置中恢复访问"
          : snapshot.presence.enrolled
            ? "身份已录入，请开启在场检测"
            : "选择摄像头，录入本人身份并开启检测",
      completed: identity,
      page: "settings",
      section: "presence",
    },
    {
      id: "voice",
      title: "让 ORIS 拥有声音",
      description: voice
        ? "当前声音配置已通过连接测试"
        : snapshot.secret_origins?.minimax === "unavailable"
          ? "已保存的密钥暂不可读，请恢复钥匙串访问"
          : snapshot.secret_status.minimax
            ? "已填写密钥，请测试已保存的声音配置"
            : "填写 MiniMax 密钥，保存并测试连接",
      completed: voice,
      page: "settings",
      section: "voice",
    },
    {
      id: "sources",
      title: "接收你关心的消息",
      description: source
        ? "已有可用来源；可继续添加其他应用或邮箱"
        : "系统通知、邮箱、应用与 AI，任选一种完成接入",
      completed: source,
      page: "connections",
      section: "choose",
    },
    {
      id: "sample",
      title: "听听第一句问候",
      description: sample
        ? "试听任务已完整播放，请确认实际听感"
        : "播放一段试听；等待原因会显示在声音设置中",
      completed: sample,
      page: "settings",
      section: "voice",
    },
  ]
}
