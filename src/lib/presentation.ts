// Turn backend values into labels and times for display. Do not change app state here.
import type { Job } from "./api"

export function isUnspoken(job: Job): boolean {
  return !job.handled && ["pending_summary", "queued", "synthesizing", "playing", "paused", "failed", "interrupted"].includes(job.status)
}

export const jobStatusLabels: Record<string, string> = {
  received: "已接收",
  pending_summary: "等待整理",
  collecting: "等待合并",
  summarizing: "正在整理",
  queued: "待播报",
  preparing: "正在合成",
  synthesizing: "正在合成",
  playing: "播放中",
  paused: "已暂停",
  played: "已播报",
  completed: "已播报",
  skipped: "已跳过",
  cancelled: "已取消",
  failed: "失败",
  interrupted: "已中断",
  expired: "已过期",
  filtered: "已过滤",
}

export const presenceLabels: Record<string, string> = {
  unknown: "在场状态未知",
  present: "在场",
  away: "已离开",
  locked: "屏幕已锁定",
}
export const sourceKindLabels: Record<string, string> = {
  webhook: "Webhook / 外部 AI",
  imap: "IMAP 邮箱",
  mail: "IMAP 邮箱",
  notification: "系统通知",
  sms: "短信",
  manual: "手动播报",
}
export const waitingReasonLabels: Record<string, string> = {
  identity_required: "等待本人身份确认",
  identity_expired: "身份已过期，等待核验",
  not_present: "等待本人回来",
  away: "等待本人回来",
  locked: "等待解锁",
  unknown: "等待确认在场状态",
  paused: "自动播报已暂停",
  quiet: "勿扰中",
  quiet_mode: "勿扰中",
  dnd: "勿扰中",
  camera_unavailable: "摄像头不可用",
  summary_failed: "摘要失败",
  minimax_key_missing: "请先配置 MiniMax API Key",
  muted: "已静音",
  private_verification_required: "等待在场确认",
  automatic_disabled: "手动播报模式",
  refreshing: "正在检查新消息",
  awaiting_summary: "正在整理消息",
  collecting: "等待同一会话消息合并",
  source_disabled: "来源已暂停",
  not_configured: "尚未配置",
}

export function statusLabel(status: string) {
  return jobStatusLabels[status] ?? status
}
export function reasonLabel(reason?: string | null) {
  return reason ? (waitingReasonLabels[reason] ?? reason) : ""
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
  if (minutes < 1) return "刚刚"
  if (minutes < 60) return `${minutes} 分钟前`
  if (minutes < 1440) return `${Math.floor(minutes / 60)} 小时前`
  return new Date(timestamp).toLocaleDateString("zh-CN", {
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
    ? new Date(timestamp).toLocaleString("zh-CN", { hour12: false })
    : "—"
}
export function playbackTime(milliseconds: number) {
  const seconds = Math.floor(milliseconds / 1000)
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`
}
export function errorText(error: unknown) {
  return error instanceof Error
    ? error.message
    : typeof error === "string"
      ? error
      : "操作没有完成，请稍后重试。"
}

// Older records may contain stacked replay markers. Keep their stored text intact.
export function jobTitle(title: string): string {
  return title.replace(/^(?:重播 · ){2,}/u, "重播 · ") || "直接播报"
}

// Only generated greetings use this preference; stored messages keep their original text.
export function sampleGreeting(salutation: string = ""): string {
  const address = salutation.trim()
  return `晚上好${address ? `，${address}` : ""}。我是 ORIS。新的消息已经整理好了，我们先处理最重要的一件。`
}
