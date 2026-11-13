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
export function exampleBatch(): ReminderBatch {
  return {
    version: 1,
    batch_id: crypto.randomUUID(),
    anchors: {},
    plans: [
      {
        key: "herbal",
        title: t("中药提醒（示例）"),
        text: t("到中药提醒时间了，请按已经确定的安排处理。"),
        schedule: {
          kind: "daily",
          timezone: "Asia/Shanghai",
          starts_on: localInputDate().slice(0, 10),
          times: ["@breakfast", "20:00"],
        },
        end: { count: 7 },
      },
      {
        key: "western",
        title: t("西药提醒（示例）"),
        text: t("到西药提醒时间了，请按已经确定的安排处理。"),
        schedule: {
          kind: "daily",
          timezone: "Asia/Shanghai",
          starts_on: localInputDate().slice(0, 10),
          times: ["@breakfast", "15:30", "20:00"],
        },
      },
    ],
  }
}
export function aiInstructions() {
  return `Convert the user's requested reminder schedule into this ORIS JSON format. Return JSON only. Never invent medication doses or change a regimen. An occurrence is a reminder, not proof of an action being completed. Use a unique batch_id and unique key for each plan; reuse the identical batch_id/payload only when retrying. Use version 1. Maximum 100 plans. title <= 100 characters, text <= 1000.\nSchedules: {kind:"once",at:"RFC3339 with timezone"}; {kind:"daily",timezone:"IANA zone",starts_on:"YYYY-MM-DD",times:["HH:mm"]}; {kind:"interval",start_at:"RFC3339 with timezone",every_minutes:positive integer}. Optional end:{count:positive integer,until:"RFC3339 with timezone"}; omitted end means continuous. count limits created reminder occurrences, not doses taken.\nIf a time such as "after breakfast" is unspecified, use "@breakfast" in daily times and leave anchors empty; the user must choose the clock time before import. Do not assume a breakfast time or start date. Ask for missing start dates/timezones. The sample date below is illustrative.\n${JSON.stringify(exampleBatch(), null, 2)}\nThe validated batch can be POSTed to /v1/reminders/batch with an ORIS source Bearer token. Do not expose that token in chat or JSON. Manual imports show a preview before creating any plans.`
}
