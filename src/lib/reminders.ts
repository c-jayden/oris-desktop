import { t } from "@/lib/i18n"
export type ReminderSchedule =
  | { kind: "once"; at: string }
  | { kind: "daily"; timezone: string; starts_on: string; times: string[] }
  | { kind: "interval"; start_at: string; every_minutes: number }
export type ReminderInput = {
  key: string
  title: string
  text: string
  schedule: ReminderSchedule
  end?: { count?: number | null; until?: string | null }
}
export type ReminderBatch = {
  version: 1
  batch_id: string
  anchors?: Record<string, string>
  plans: ReminderInput[]
}
export type ReminderPlan = ReminderInput & {
  revision?: number
  id: string
  source_id: string
  emitted: number
  next_at: number | null
  paused: boolean
  cancelled: boolean
  created_at: number
}
export type ReminderPreview = {
  batch: ReminderBatch
  preview: { plan: ReminderInput; next_at: number }[]
}
export function scheduleLabel(schedule: ReminderSchedule) {
  if (schedule.kind === "once") return t("单次提醒")
  if (schedule.kind === "daily") {
    const times = schedule.times.join(" · ")
    return schedule.timezone ===
      Intl.DateTimeFormat().resolvedOptions().timeZone
      ? t("每天 {0}", [times])
      : t("每天 {0}（{1}）", [times, schedule.timezone])
  }
  const minutes = schedule.every_minutes
  return minutes % 1440 === 0
    ? t("每 {0} 天", [minutes / 1440])
    : minutes % 60 === 0
      ? t("每 {0} 小时", [minutes / 60])
      : t("每 {0} 分钟", [minutes])
}
export function localInputDate(date = new Date()) {
  return new Date(date.getTime() - date.getTimezoneOffset() * 60_000)
    .toISOString()
    .slice(0, 16)
}
