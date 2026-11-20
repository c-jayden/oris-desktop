import { t } from "@/lib/i18n"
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
  if (source.kind === "sms")
    return snapshot.diagnostics.sms?.status === "watching"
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
export function speakingModeReady(snapshot: Snapshot) {
  return (
    !snapshot.settings.presence_enabled ||
    !snapshot.settings.camera_assist_enabled ||
    (snapshot.presence.enrolled && !snapshot.presence.identity_storage_error)
  )
}
export function setupSteps(snapshot: Snapshot) {
  const voice = Boolean(snapshot.onboarding?.voice_tested)
  const source = snapshot.sources.some((item) => sourceReady(snapshot, item))
  const modeReady = speakingModeReady(snapshot)
  const sample = Boolean(snapshot.onboarding?.sample_completed)
  return [
    {
      id: "mode",
      title: t("选择何时开口"),
      description: !snapshot.settings.presence_enabled
        ? t("手动播报：由你决定播放时间")
        : snapshot.settings.camera_assist_enabled
          ? modeReady
            ? t("摄像头辅助：识别主人后保持在场")
            : t("摄像头辅助需要先录入本人身份")
          : t("默认根据键鼠活动自动播报，无需摄像头"),
      completed: modeReady,
      page: "settings",
      section: "presence",
    },
    {
      id: "voice",
      title: t("让 ORIS 拥有声音"),
      description: voice
        ? t("当前声音配置已通过连接测试")
        : snapshot.secret_origins?.minimax === "unavailable"
          ? t("已保存的密钥暂不可读，请恢复凭据访问")
          : snapshot.secret_status.minimax
            ? t("已填写密钥，请测试已保存的声音配置")
            : t("填写 MiniMax 密钥，保存并测试连接"),
      completed: voice,
      page: "settings",
      section: "voice",
    },
    {
      id: "sample",
      title: t("听听第一句问候"),
      description: sample
        ? t("试听任务已完整播放，请确认实际听感")
        : t("播放一段试听；等待原因会显示在声音设置中"),
      completed: sample,
      page: "settings",
      section: "voice",
    },
    {
      id: "sources",
      title: t("接入消息来源（可选）"),
      description: source
        ? t("已有可用来源；可继续添加其他应用或邮箱")
        : t("使用个人提醒可以跳过。要接收其他应用的消息，再添加来源。"),
      completed: source,
      page: "connections",
      section: "choose",
    },
  ]
}
