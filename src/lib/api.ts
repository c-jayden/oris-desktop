import type {
  ReminderInput,
  ReminderBatch,
  ReminderPlan,
  ReminderPreview,
} from "./reminders"
// Typed React-to-Tauri calls; Rust commands forward business operations to the local Service.
import { previewSnapshot } from "./api-preview"
import type {
  AutomationRule,
  AutomationRun,
  CameraDevice,
  CameraFrame,
  CameraPreview,
  EventPage,
  EventRecord,
  FaceResult,
  Job,
  JobAction,
  MailOriginal,
  MailReviewItem,
  MailReviewRun,
  MessageDetail,
  MessagePage,
  MessageQuery,
  NotificationApp,
  OutputDevice,
  PermissionReport,
  PresenceAction,
  ResourceChange,
  Settings,
  SettingsPatch,
  Snapshot,
  Source,
  SourceKind,
  Voice,
} from "./api-types"
export { defaultSettings, previewSnapshot } from "./api-preview"
export type * from "./api-types"
import { invoke, isTauri } from "@tauri-apps/api/core"
import { listen } from "@tauri-apps/api/event"

export const desktopAvailable = () => isTauri()

// Keep Tauri calls in one place so pages do not depend on the native transport.
async function command<T>(
  name: string,
  args?: Record<string, unknown>
): Promise<T> {
  if (!desktopAvailable())
    throw new Error("当前为界面预览。请在 ORIS 桌面应用中执行此操作。")
  return invoke<T>(name, args)
}
// List rows deliberately omit large originals; fetch detail before displaying the full content.

function messageRow(row: Job): Job {
  return row.detail_loaded === false
    ? { ...row, original_text: "", event_ids: [] }
    : row
}

export type NotificationOptionsValue = {
  summary_enabled: boolean
  sender_only: boolean
  debounce_enabled: boolean
  debounce_seconds: number
  include_keywords?: string[]
  exclude_keywords?: string[]
  urgent_keywords?: string[]
  vip_senders?: string[]
  muted_senders?: string[]
  vip_bypass_quiet?: boolean
}

export const api = {
  setDockVisibility: (visible: boolean) =>
    command<void>("set_dock_preference", { show_in_dock: visible }),
  onQuitFailed: (callback: (error: string) => void) =>
    desktopAvailable()
      ? listen<string>("oris:quit-failed", (event) => callback(event.payload))
      : Promise.resolve(() => {}),
  messages: async (query: MessageQuery): Promise<MessagePage> => {
    const page = await command<MessagePage>("get_messages", { query })
    return { ...page, items: page.items.map(messageRow) }
  },
  messageDetail: (id: string) =>
    command<MessageDetail>("get_message_detail", { id }),
  messageEvents: (id: string, offset: number, revision: number) =>
    command<EventPage>("get_message_events", { id, offset, revision }),
  messageText: (id: string, offset: number, revision: number) =>
    command<{ text: string; next: number | null; revision: number }>(
      "get_message_text",
      { id, offset, revision }
    ),
  automationRun: (id: string) =>
    command<AutomationRun>("get_automation_run", { id }),
  retryTranslation: (id: string) =>
    command<void>("retry_full_translation", { id }),
  prepareReading: (id: string, retry = false) =>
    command<void>("prepare_reading_points", { id, retry }),
  summaryEvidence: (id: string, event_id: string) =>
    command<EventRecord>("get_summary_evidence", { id, event_id }),
  recoverMailSummary: (job_id: string, event_id: string) =>
    command<MailOriginal>("recover_mail_summary", { job_id, event_id }),
  mailOriginal: (job_id: string, event_id: string) =>
    command<MailOriginal>("get_mail_original", { job_id, event_id }),
  reuseMailReviewResults: (id: string) =>
    command<MailReviewRun>("reuse_mail_review_results", { id }),
  mailReviewBody: (id: string, uid: number) =>
    command<MailReviewItem>("get_mail_review_body", { id, uid }),
  planMailReview: (source_id: string, from: string, through: string) =>
    command<MailReviewRun>("plan_mail_review", { source_id, from, through }),
  replayMailReviewSummary: (id: string, request_id: string) =>
    command<string>("replay_mail_review_summary", { id, request_id }),
  enqueueMailReviewSummary: (id: string) =>
    command<string>("enqueue_mail_review_summary", { id }),
  startMailReview: (id: string) => command<void>("start_mail_review", { id }),
  cancelMailReview: (id: string) => command<void>("cancel_mail_review", { id }),
  mailReviews: () =>
    desktopAvailable()
      ? command<MailReviewRun[]>("get_mail_reviews")
      : Promise.resolve([]),
  mailReviewItems: (
    id: string,
    before: number | null = null,
    category: string | null = null
  ) =>
    desktopAvailable()
      ? command<{ items: MailReviewItem[]; next: number | null }>(
          "get_mail_review_items",
          { id, before, category }
        )
      : Promise.resolve({ items: [], next: null }),
  mailSetup: (draft: Source, password: string, save: boolean) =>
    command<{
      saved: boolean
      activated: boolean
      success: boolean
      message: string
    }>("mail_setup", { draft, password, save }),
  automationRuns: (cursor: [number, string] | null = null) =>
    desktopAvailable()
      ? command<{
          items: AutomationRun[]
          next_cursor: [number, string] | null
        }>("get_automation_runs", { cursor })
      : Promise.resolve({
          items: previewSnapshot.automation_runs,
          next_cursor: null,
        }),
  saveNotificationApps: (
    bundle_ids: string[],
    source_id: string | null,
    revision?: number,
    options?: NotificationOptionsValue
  ) =>
    command<void>("save_notification_apps", {
      bundle_ids,
      source_id,
      revision,
      options,
    }),
  recheckNotifications: () => command<void>("recheck_notifications"),
  removeSecret: (name: string, revision = 0, expected_origin?: string) =>
    command<{
      configured: boolean
      origin: string
      revision: number
      settings_revision?: number
    } | void>("remove_secret_revision", {
      name,
      revision,
      ...(expected_origin ? { expected_origin } : {}),
    }),
  openLogs: () => command<void>("open_logs_folder"),
  openConfig: () => command<void>("open_config_folder"),
  clearOverride: (variable: string, expected_revision?: number) =>
    command<void>("clear_environment_override", {
      variable,
      expected_revision,
    }),
  adoptTheme: (theme: string, expected_revision?: number) =>
    command<void>("adopt_legacy_theme", { theme, expected_revision }),
  migrateCredentials: () => command<void>("migrate_legacy_credentials"),
  reportFailure: (operation: string) =>
    command<void>("report_operation_failure", {
      operation: operation.split(":")[0],
      category: "unknown",
    }),
  checkAndSpeak: () => command<void>("check_and_speak"),
  setMuted: (muted: boolean) => command<void>("set_muted", { muted }),
  configureHistoryPassword: (password: string) =>
    command<void>("configure_history_password", { password }),
  unlockHistory: (password: string) =>
    command<void>("unlock_history", { password }),
  lockHistory: () => command<void>("lock_history"),
  unlockHistoryFace: () => command<void>("unlock_history_face"),
  chooseScript: () => command<{ path: string | null }>("choose_script"),
  authorizeSecret: (name: string) =>
    command<void>("authorize_secret", { name }),
  cameraDevices: () => command<CameraDevice[]>("get_camera_devices"),
  startCamera: () => command<CameraPreview>("start_camera_preview"),
  cameraFrame: (session_id: string) =>
    command<CameraFrame>("get_camera_frame", { session_id }),
  stopCamera: (session_id: string) =>
    command<void>("stop_camera_preview", { session_id }),
  verifyIdentity: (action: "enroll" | "verify" | "enroll_add") =>
    command<FaceResult>("presence_action", { action }),
  permissions: () => command<PermissionReport>("get_permissions"),
  snapshot: () =>
    desktopAvailable()
      ? command<Snapshot>("get_snapshot").then((snapshot) => ({
          ...snapshot,
          jobs: snapshot.jobs.map(messageRow),
        }))
      : Promise.resolve(previewSnapshot),
  settings: (patch: SettingsPatch, expected_revision?: number) =>
    command<Settings>("update_settings", {
      patch,
      ...(expected_revision === undefined ? {} : { expected_revision }),
    }),
  secret: (
    name: string,
    value: string,
    revision = 0,
    expected_origin?: string
  ) =>
    command<{
      configured: boolean
      origin: string
      revision: number
      settings_revision?: number
    } | void>("save_secret_revision", {
      name,
      value,
      revision,
      ...(expected_origin ? { expected_origin } : {}),
    }),
  createSource: (name: string, kind: SourceKind) =>
    command<{ source: Source; token: string | null }>("create_source", {
      name,
      kind,
    }),
  saveSource: (source: Source) => command<Source>("save_source", { source }),
  sourceToken: (id: string) =>
    command<{ token: string }>("get_source_token", { id }),
  rotateToken: (id: string, revision?: number) =>
    command<{ token: string }>("rotate_source_token", { id, revision }),
  deleteSource: (id: string, revision?: number) =>
    command<void>("delete_source", { id, revision }),
  recheckSms: () => command<void>("recheck_sms"),
  notificationApps: () => command<NotificationApp[]>("get_notification_apps"),
  sample: (text: string) => command<Job>("submit_sample", { text }),
  reminderPlans: () => command<ReminderPlan[]>("get_reminder_plans"),
  draftReminders: async (
    text: string,
    clarification: string,
    timezone: string,
    batch_id: string
  ) => {
    const draft = await command<
      Partial<ReminderPreview> & {
        questions?: string[]
        validation_error?: string
      }
    >("preview_reminders_from_text", {
      text,
      clarification,
      timezone,
      batch_id,
    })
    if (draft.validation_error) throw new Error(draft.validation_error)
    return draft
  },
  previewReminderBatch: async (batch: ReminderBatch) => {
    const preview = await command<
      ReminderPreview & { validation_error?: string }
    >("preview_reminder_batch", { batch })
    if (preview.validation_error) throw new Error(preview.validation_error)
    return preview
  },
  createReminderBatch: (batch: ReminderBatch) =>
    command<ReminderPlan[]>("create_reminder_batch", { batch }),
  updateReminderPlan: async (
    id: string,
    plan: ReminderInput,
    revision: number
  ) => {
    const result = await command<ReminderPlan & { validation_error?: string }>(
      "update_reminder_plan",
      { id, plan, revision }
    )
    if (result.validation_error) throw new Error(result.validation_error)
    return result
  },
  reminderPlanAction: (id: string, action: "pause" | "resume" | "cancel") =>
    command<ReminderPlan>("reminder_plan_action", { id, action }),
  reminders: () => command<Job[]>("get_reminders"),
  createReminder: (text: string, at: number) =>
    command<Job>("create_reminder", { text, at }),
  speak: (text: string) => command<Job>("submit_speech", { text }),
  job: (id: string, action: JobAction) =>
    command<void>("job_action", { id, action }),
  player: (action: "pause" | "resume" | "stop" | "skip") =>
    command<void>("player_action", { action }),
  presence: (action: PresenceAction) =>
    command<unknown>("presence_action", { action }),
  test: (kind: string, source_id: string | null = null) =>
    command<string>("test_connection", { kind, source_id }),
  automation: (rule: AutomationRule) =>
    command<AutomationRule>("save_automation", { rule }),
  deleteAutomation: (id: string, revision?: number) =>
    command<void>("delete_automation", { id, revision }),
  clearHistory: () => command<void>("clear_history"),
  saveSmsTopics: (source_id: string, topics: string[], revision?: number) =>
    command<Source>("save_sms_topics", { source_id, topics, revision }),
  pasteIntoKeyField: () => command<void>("paste_into_key_field"),
  openExternalLink: (url: string) =>
    command<void>("open_external_link", { url }),
  openMinimaxConsole: () => command<void>("open_minimax_console"),
  voices: (refresh = false) =>
    command<Voice[]>(
      "get_available_voices",
      refresh ? { refresh: true } : undefined
    ),
  outputDevices: () =>
    desktopAvailable()
      ? command<OutputDevice[]>("get_output_devices")
      : Promise.resolve([]),
  onChanged: (callback: (change?: ResourceChange) => void) =>
    desktopAvailable()
      ? listen<ResourceChange>("oris:changed", (event) =>
          callback(event.payload)
        )
      : Promise.resolve(() => {}),
}
