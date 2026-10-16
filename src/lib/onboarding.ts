// Setup keeps camera identity optional and checks the actual voice and source connections.
import type { Snapshot, Source } from "./api"
export function sourceReady(snapshot: Snapshot, source: Source): boolean {
  if (!source.enabled) return false
  if (source.kind === "notification")
    return (
      snapshot.settings.notifications_enabled &&
      snapshot.diagnostics.notification_access.available === true &&
      Boolean(source.config.bundle_id)
    )
  if (source.kind === "sms") return snapshot.diagnostics.sms?.status === "watching"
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
  const modeReady = !snapshot.settings.presence_enabled || !snapshot.settings.camera_assist_enabled ||
    (snapshot.presence.enrolled && !snapshot.presence.identity_storage_error)
  const sample = Boolean(snapshot.onboarding?.sample_completed)
  return [
    {
      id: "mode",
      title: "选择何时开口",
      description: !snapshot.settings.presence_enabled
        ? "手动播报：由你决定播放时间"
        : snapshot.settings.camera_assist_enabled
          ? modeReady ? "摄像头辅助：识别主人后保持在场" : "摄像头辅助需要先录入本人身份"
          : "默认根据键鼠活动自动播报，无需摄像头",
      completed: modeReady,
      page: "settings",
      section: "presence",
    },
    {
      id: "voice",
      title: "让 ORIS 拥有声音",
      description: voice
        ? "当前声音配置已通过连接测试"
        : snapshot.secret_origins?.minimax === "unavailable"
          ? "已保存的密钥暂不可读，请恢复凭据访问"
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
        : "系统通知、邮箱、短信或外部请求，任选一种完成接入",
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
