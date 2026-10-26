import { appLocale, getLanguage, systemText, t } from "@/lib/i18n"
// Turn backend values into labels and times for display. Do not change app state here.
import type { Job, Source } from "./api"

export function isUnspoken(job: Job): boolean {
  return (
    !job.handled &&
    [
      "pending_summary",
      "queued",
      "synthesizing",
      "playing",
      "paused",
      "failed",
      "interrupted",
    ].includes(job.status)
  )
}

export const jobStatusLabels: Record<string, string> = {
  get received() {
    return t("已接收")
  },
  get pending_summary() {
    return t("等待整理")
  },
  get collecting() {
    return t("等待合并")
  },
  get summarizing() {
    return t("正在整理")
  },
  get queued() {
    return t("待播报")
  },
  get preparing() {
    return t("正在合成")
  },
  get synthesizing() {
    return t("正在合成")
  },
  get playing() {
    return t("播放中")
  },
  get paused() {
    return t("已暂停")
  },
  get played() {
    return t("已播报")
  },
  get completed() {
    return t("已播报")
  },
  get skipped() {
    return t("已跳过")
  },
  get cancelled() {
    return t("已取消")
  },
  get failed() {
    return t("失败")
  },
  get interrupted() {
    return t("已中断")
  },
  get expired() {
    return t("已过期")
  },
  get filtered() {
    return t("已过滤")
  },
}

export const presenceLabels: Record<string, string> = {
  get unknown() {
    return t("在场状态未知")
  },
  get present() {
    return t("在场")
  },
  get away() {
    return t("已离开")
  },
  get locked() {
    return t("屏幕已锁定")
  },
}
export const sourceKindLabels: Record<string, string> = {
  get webhook() {
    return t("Webhook / 外部 AI")
  },
  get imap() {
    return t("IMAP 邮箱")
  },
  get mail() {
    return t("IMAP 邮箱")
  },
  get notification() {
    return t("系统通知")
  },
  get sms() {
    return t("短信")
  },
  get manual() {
    return t("手动播报")
  },
}
export const waitingReasonLabels: Record<string, string> = {
  get summary_queued_after_reload() {
    return t("原文已更新，等待重新整理")
  },
  get mail_refresh_in_progress() {
    return t("正在重新读取原文")
  },
  get summary_in_progress() {
    return t("AI 正在整理消息")
  },
  get summary_retry_requested() {
    return t("等待整理")
  },
  get summary_retry_scheduled() {
    return t("等待自动重试")
  },
  get summary_retry_exhausted() {
    return t("自动重试已停止，请手动重试")
  },
  get summary_needs_attention() {
    return t("请检查 AI 摘要设置后重试")
  },
  get identity_required() {
    return t("等待本人身份确认")
  },
  get identity_expired() {
    return t("身份已过期，等待核验")
  },
  get not_present() {
    return t("等待本人回来")
  },
  get away() {
    return t("等待本人回来")
  },
  get locked() {
    return t("等待解锁")
  },
  get unknown() {
    return t("等待确认在场状态")
  },
  get paused() {
    return t("自动播报已暂停")
  },
  get quiet() {
    return t("勿扰中")
  },
  get quiet_mode() {
    return t("勿扰中")
  },
  get dnd() {
    return t("勿扰中")
  },
  get camera_unavailable() {
    return t("摄像头不可用")
  },
  get summary_failed() {
    return t("摘要失败")
  },
  get minimax_key_missing() {
    return t("请先配置 MiniMax API Key")
  },
  get muted() {
    return t("已静音")
  },
  get private_verification_required() {
    return t("等待在场确认")
  },
  get automatic_disabled() {
    return t("手动播报模式")
  },
  get refreshing() {
    return t("正在检查新消息")
  },
  get awaiting_summary() {
    return t("正在整理消息")
  },
  get collecting() {
    return t("等待同一会话消息合并")
  },
  get source_disabled() {
    return t("来源已暂停")
  },
  get not_configured() {
    return t("尚未配置")
  },
}

export function statusLabel(status: string) {
  return jobStatusLabels[status] ?? status
}
export function reasonLabel(reason?: string | null) {
  return reason ? (waitingReasonLabels[reason] ?? systemText(reason)) : ""
}
export function relativeTime(value: number | string) {
  const timestamp =
    typeof value === "number"
      ? value < 1e12
        ? value * 1000
        : value
      : Date.parse(value)
  if (!Number.isFinite(timestamp)) return "—"
  const minutes = Math.max(0, Math.floor((Date.now() - timestamp) / 60000))
  if (minutes < 1) return t("刚刚")
  if (minutes < 60)
    return getLanguage() === "en"
      ? new Intl.RelativeTimeFormat(appLocale()).format(-minutes, "minute")
      : t("{0} 分钟前", [minutes])
  if (minutes < 1440)
    return getLanguage() === "en"
      ? new Intl.RelativeTimeFormat(appLocale()).format(
          -Math.floor(minutes / 60),
          "hour"
        )
      : t("{0} 小时前", [Math.floor(minutes / 60)])
  return new Date(timestamp).toLocaleDateString(appLocale(), {
    month: "short",
    day: "numeric",
  })
}
export function fullTime(value: number | string) {
  const timestamp =
    typeof value === "number"
      ? value < 1e12
        ? value * 1000
        : value
      : Date.parse(value)
  return Number.isFinite(timestamp)
    ? new Date(timestamp).toLocaleString(appLocale(), { hour12: false })
    : "—"
}
export function playbackTime(milliseconds: number) {
  const seconds = Math.floor(milliseconds / 1000)
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`
}
export function errorText(error: unknown) {
  const message =
    error instanceof Error
      ? error.message
      : typeof error === "string"
        ? error
        : t("操作没有完成，请稍后重试。")
  const known: Record<string, string> = {
    configuration_file_changed:
      "配置文件已被外部修改。请重启后台服务后重新载入，当前草稿仍保留。",
    configuration_conflict:
      "配置已在其他窗口或命令中更新。请重新打开编辑项后核对再保存，当前草稿仍保留。",
    history_locked: "客户端已锁定，请解锁后重试。",
    revision_required: "请先重新载入要编辑的配置，再保存更改。",
    outcome_unknown:
      "操作已经开始，但结果暂未确认。请先查看当前状态，勿直接重复执行。",
    content_changed: "原文已更新，请重新打开这条记录后继续阅读。",
  }
  const code = message.split(":", 1)[0]
  return known[code] ? t(known[code]) : systemText(message)
}

// Older records may contain stacked replay markers. Keep their stored text intact.
export function jobTitle(title: string, kind?: string): string {
  if (kind === "mail_review" || kind === "briefing") return systemText(title)
  const normalized = title.replace(/^(?:重播 · ){2,}/u, "重播 · ")
  if (normalized.startsWith("重播 · "))
    return t("重播 · ") + normalized.slice("重播 · ".length)
  if (kind === "webhook_batch")
    return normalized.replace(
      / · (合并摘要|等待整理)$/,
      (_, label: string) => ` · ${systemText(label)}`
    )
  return normalized || t("直接播报")
}

// Only generated greetings use this preference; stored messages keep their original text.
export function sampleGreeting(salutation: string = ""): string {
  const address = salutation.trim()
  return t(
    "晚上好{0}。我是 ORIS。新的消息已经整理好了，我们先处理最重要的一件。",
    [address ? `${getLanguage() === "en" ? ", " : "，"}${address}` : ""]
  )
}

export const historyStates = new Set([
  "completed",
  "failed",
  "interrupted",
  "skipped",
  "expired",
  "cancelled",
])

// Lists, detail headings and selection labels share one source-aware title.
export function messageTitle(
  job: Job,
  sources: Pick<Source, "id" | "kind">[],
  language: string
): string {
  const title = jobTitle(
    job.kind !== "briefing" &&
      (job.presentation_count ?? job.mail_presentations?.length) === 1 &&
      job.output_language === language
      ? job.mail_presentations?.[0]?.title || job.title
      : job.title,
    job.kind
  )
  const notification =
    job.kind === "event" &&
    (job.summary_mode === "notification_sender" ||
      sources.some(
        (source) =>
          source.id === job.source_id && source.kind === "notification"
      ))
  return notification && job.source_name && job.source_name !== title
    ? `${job.source_name} · ${title}`
    : title
}
