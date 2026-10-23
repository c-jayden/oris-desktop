// Typed calls from React to Tauri. The real app state and queue stay in Rust.
import { invoke, isTauri } from "@tauri-apps/api/core"
import { listen } from "@tauri-apps/api/event"

export const MINIMAX_CONSOLE_URL = "https://platform.minimax.cn/console/plan"

export type SourceKind = "webhook" | "mail" | "notification" | "sms"
export type JobAction =
  | "play"
  | "play_original"
  | "pause"
  | "skip"
  | "retry"
  | "replay"
  | "handled"
  | "unhandled"
  | "cancel"
  | "archive"
  | "restore"
  | "delete"
export type PresenceAction =
  | "enroll"
  | "enroll_add"
  | "verify"
  | "forget"
  | "unlock_identity"
  | "request_camera"
  | "request_accessibility"
  | "request_input_monitoring"
  | "open_input_monitoring_settings"
  | "open_camera_settings"
  | "open_accessibility_settings"
  | "open_full_disk_settings"
  | "request_notifications"
  | "open_notifications_settings"
export interface NotificationApp {
  aliases?: string[]
  bundle_id: string
  name: string
  icon?: string | null
}
export interface CameraDevice {
  id: string
  name: string
  is_default: boolean
}
export interface CameraPreview {
  session_id: string
  device_id: string
  device_name: string
}
export interface CameraFrame {
  active: boolean
  image: string | null
  sequence: number
  error: string | null
}
export interface FaceResult {
  outcome: string
  detail: string
  enrolled: boolean
  elapsed_ms: number
  captured_frames: number
  detected_frames: number
  usable_frames: number
  enhanced_frames: number
  profile_count: number
}

export interface PermissionReport {
  camera: string
  accessibility: boolean
  input_monitoring: boolean
  full_disk_access: string
  full_disk_detail: string
}
export interface Settings {
  output_language: "zh" | "en"
  theme: "light" | "dark" | "system"
  show_in_dock: boolean
  salutation: string
  speech: {
    base_url: string
    model: string
    voice_id: string
    speed: number
    pitch: number
    volume: number
    pronunciation_dict: { tone: string[] }
  }
  summary: { base_url: string; model: string; context_tokens?: number }
  server: { enabled: boolean; host: string; port: number }
  notifications_enabled: boolean
  presence_enabled: boolean
  camera_assist_enabled: boolean
  muted: boolean
  shortcuts: {
    check_and_speak: string | null
    toggle_mute: string | null
  }
  paused: boolean
  quiet: boolean
  quiet_schedule_enabled: boolean
  quiet_start: string
  quiet_end: string
  pause_during_meetings: boolean
  retention_days: number
  merge_window_seconds: number
  idle_seconds: number
  identity_ttl_seconds: number
  away_poll_seconds: number
  output_device: string
  camera_device_id: string
  onboarding_completed: boolean
  autostart: boolean
}
export type SettingsPatch = Partial<
  Omit<Settings, "speech" | "summary" | "server" | "shortcuts">
> & {
  shortcuts?: Partial<Settings["shortcuts"]>
  speech?: Partial<Settings["speech"]>
  summary?: Partial<Settings["summary"]>
  server?: Partial<Settings["server"]>
}
export interface Source {
  revision?: number
  id: string
  name: string
  kind: SourceKind | "local"
  enabled: boolean
  sensitivity: string
  summary_enabled: boolean
  token_hint: string | null
  config: Record<string, unknown>
  created_at: number
}
export interface EventRecord {
  mail_date?: string | null
  source_kind?: string
  mail_identity?: string | null
  id: string
  source_id: string
  source: string
  title: string
  body: string
  conversation_id: string
  priority: string
  sensitivity: string
  created_at: number
  handled: boolean
}
export interface MailOriginal {
  uid: number
  subject: string
  from: string
  date: string
  body: string
}
export interface MailPresentation {
  event_id?: string
  title: string
  sender: string
  body: string
}
export interface ContentFact {
  event_id: string
  start: number
  end: number
  quote: string
  text: string
  kind: string
}
export interface ReadingPoint {
  topic: string
  summary: string
  evidence: number[]
}
export interface ReadingDerivation {
  version: string
  key: string
  language: string
  state: string
  error?: string | null
  points: ReadingPoint[]
}
export interface ContentState {
  reading?: ReadingDerivation
  input_key: string
  stage: string
  stage_started_at?: number | null
  completed_steps: number
  coverage: {
    event_id: string
    total_bytes: number
    ranges: [number, number][]
    complete: boolean
    notes: string[]
  }[]
  facts: ContentFact[]
  extended: boolean
  translation_state: string
  translation_done: number
  translation_total: number
  translation_error?: string | null
}
export interface Job {
  detail_loaded?: boolean
  member_count?: number
  search_excerpt?: string | null
  original_available?: boolean
  presentation_count?: number
  replay_of?: string | null
  playback_history?: {
    successes: number
    earlier_unknown: boolean
    last_success: number | null
    completed_times: number[]
    active_state?: string | null
    active_error?: string | null
  }

  content?: ContentState
  speech?: {
    key: string
    parts: { text: string; welcome: boolean }[]
    next: number
  }

  summary_retry?: {
    attempts: number
    attempt_id?: string | null
    started_at?: number | null
    failure_kind?: string | null
    mail_reload_id?: string | null
    mail_reload_error?: string | null
  }
  mail_presentations?: MailPresentation[]
  output_language?: "zh" | "en" | ""
  summary_mode?: "ai" | "original" | "fallback" | "filtered" | "notice" | null
  archived?: boolean
  deleted?: boolean
  id: string
  source_id: string
  source_name: string
  kind: string
  title: string
  text: string
  original_text: string
  event_ids: string[]
  status: string
  wait_reason: string | null
  error: string | null
  priority: string
  sensitivity: string
  created_at: number
  updated_at: number
  ready_at: number
  expires_at: number | null
  handled: boolean
}
export interface AutomationRule {
  revision?: number
  id: string
  name: string
  trigger: string
  source_id: string | null
  enabled: boolean
  executable: string
  args: string[]
  timeout_seconds: number
}
export interface AutomationRun {
  operation_id?: string | null
  state?: string
  event_id?: string | null
  rule_version?: string | null
  id: string
  rule_id: string
  rule_name: string
  event: string
  started_at: number
  finished_at: number | null
  success: boolean
  output: string
  error: string | null
}
export interface Presence {
  state: string
  identity_valid: boolean
  identity_expires_at: number | null
  last_verified_at: number | null
  last_verification_ms?: number | null
  reason: string
  locked: boolean
  idle_seconds: number
  camera_permission: string
  camera_busy: boolean
  accessibility: boolean
  input_monitoring: boolean
  enrolled: boolean
  identity_storage_error?: string | null
  identity_samples?: number
}
export interface Voice {
  id: string
  name: string
  description: string[]
  kind: "system" | "cloning" | "generation"
  language: "zh" | "en"
}

export interface OutputDevice {
  id: string
  name: string
  is_default: boolean
}
// One complete view of backend state used to render the app.
export interface MessageQuery {
  view?: "pending" | "unhandled" | "history" | "all"
  archived?: boolean
  source_id?: string
  search?: string
  before?: [number, string]
  limit?: number
}
export interface MessagePage {
  items: Job[]
  next: [number, string] | null
}
export interface MessageDetail {
  job: Job
  events: EventRecord[]
  events_next: number | null
  original_next: number | null
  revision: number
}
export interface EventPage {
  events: EventRecord[]
  presentations: MailPresentation[]
  next: number | null
}
export interface ResourceChange {
  resource?: string
  resync_required?: boolean
  connection_lost?: boolean
}

export interface Snapshot {
  query_contract?: "paged-v1"
  settings_revision?: number
  counts?: { unspoken: number; queued: number; total: number }
  summary_readiness?: { ready: boolean; missing: string[] }
  configuration?: {
    store: "files"
    config_path: string
    env_path: string
    log_path: string
    client_theme_pending: boolean
    overrides: { field: string; variable: string; origin: string }[]
    legacy_migration: { attempted: boolean; pending: number; error?: string }
  }
  history_lock: { enabled: boolean; locked: boolean; error?: string | null }
  capabilities?: Record<string, unknown>
  shortcut_error?: string | null
  refresh: {
    id?: string
    completed_at?: number | null
    errors?: string[]
    running: boolean
    results: Record<string, string>
  }
  onboarding?: {
    voice_tested: boolean
    mail_tested: Record<string, boolean>
    sample_completed: boolean
    sample_job_id: string | null
  }
  settings: Settings
  secret_status: { minimax: boolean; summary: boolean }
  secret_revisions?: { minimax: number; summary: number }
  secret_origins?: { minimax: string; summary: string }
  presence: Presence
  sources: Source[]
  jobs: Job[]
  events: EventRecord[]
  automations: AutomationRule[]
  automation_runs: AutomationRun[]
  playback: {
    job_id: string | null
    status: string
    elapsed_ms: number
    duration_ms: number | null
  }
  diagnostics: {
    api_bound?: Settings["server"] | null
    api_addresses?: {
      interface: string
      address: string
      url: string
      private: boolean
    }[]
    api_running: boolean
    api_error: string | null
    sms?: Record<string, unknown>
    notification_access: Record<string, unknown>
    mail: Record<string, string>
    env_loaded: boolean
    env_path: string | null
  }
}
export const desktopAvailable = () => isTauri()
export const defaultSettings: Settings = {
  output_language: "zh",
  theme: "system",
  show_in_dock: true,
  salutation: "先生",
  speech: {
    base_url: "https://api.minimaxi.com/v1/t2a_v2",
    model: "speech-2.8-hd",
    voice_id: "Chinese (Mandarin)_Gentleman",
    speed: 1.2,
    pitch: -1,
    volume: 1,
    pronunciation_dict: { tone: ["ORIS/Oris"] },
  },
  summary: { base_url: "https://api.openai.com/v1", model: "" },
  server: { enabled: true, host: "127.0.0.1", port: 17653 },
  notifications_enabled: false,
  presence_enabled: true,
  camera_assist_enabled: false,
  muted: false,
  shortcuts: { check_and_speak: null, toggle_mute: null },
  paused: false,
  quiet: false,
  quiet_schedule_enabled: false,
  quiet_start: "23:00",
  quiet_end: "08:00",
  pause_during_meetings: true,
  retention_days: 7,
  merge_window_seconds: 5,
  idle_seconds: 120,
  identity_ttl_seconds: 300,
  away_poll_seconds: 60,
  output_device: "default",
  camera_device_id: "default",
  onboarding_completed: false,
  autostart: false,
}
// Empty preview data for a browser; it does not claim real device access.
export const previewSnapshot: Snapshot = {
  history_lock: { enabled: false, locked: false },
  refresh: { running: false, results: {} },
  settings: defaultSettings,
  secret_status: { minimax: false, summary: false },
  secret_origins: { minimax: "missing", summary: "missing" },
  presence: {
    state: "unknown",
    identity_valid: false,
    identity_expires_at: null,
    last_verified_at: null,
    reason: "浏览器预览不连接本机服务",
    locked: false,
    idle_seconds: 0,
    camera_permission: "unknown",
    camera_busy: false,
    accessibility: false,
    input_monitoring: false,
    enrolled: false,
  },
  sources: [],
  jobs: [],
  events: [],
  automations: [],
  automation_runs: [],
  playback: { job_id: null, status: "idle", elapsed_ms: 0, duration_ms: null },
  diagnostics: {
    api_running: false,
    api_error: null,
    notification_access: {},
    mail: {},
    env_loaded: false,
    env_path: null,
  },
}
// Keep Tauri calls in one place so pages do not depend on the native transport.
async function command<T>(
  name: string,
  args?: Record<string, unknown>
): Promise<T> {
  if (!desktopAvailable())
    throw new Error("当前为界面预览。请在 ORIS 桌面应用中执行此操作。")
  return invoke<T>(name, args)
}
// Small UI-facing methods map to Rust command names and argument shapes.
export interface MailReviewRun {
  scope_id?: string
  analysis_started?: boolean
  attempt?: string
  reused?: boolean
  can_summarize?: boolean
  updated_at?: number
  summary_job?: string | null
  summary_status?: string | null
  header_only?: number
  id: string
  source_id: string
  source_name: string
  account_label?: string
  from: string
  through: string
  mailbox: string
  uid_validity: number
  state: string
  total: number
  completed: number
  failed: number
  error: string | null
  created_at: number
  model: string
}
export interface MailReviewItem {
  key: string
  uid: number
  state: string
  message: {
    uid: number
    subject: string
    from: string
    date: string
    body: string
  } | null
  header?: {
    uid: number
    subject: string
    from: string
    date: string
    body: string
  } | null
  body_state?: string
  body_error?: string | null
  analysis: {
    presentation?: MailPresentation | null
    purpose?: {
      kind: string
      evidence: string
      substantive_notice: boolean
    } | null
    basis?: string
    fallback_reason?: string | null
    category: "action" | "important" | "low"
    summary: string
    reason: string
    evidence: string
    deadline: string | null
  } | null
  error: string | null
  summary_owner: string | null
  notification_job: string | null
  reminded_at: number | null
}
function messageRow(row: Job): Job {
  return row.detail_loaded === false
    ? { ...row, original_text: "", event_ids: [] }
    : row
}

export const api = {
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
    revision?: number
  ) =>
    command<void>("save_notification_apps", {
      bundle_ids,
      source_id,
      revision,
    }),
  recheckNotifications: () => command<void>("recheck_notifications"),
  removeSecret: (name: string, revision = 0) =>
    command<{ configured: boolean; origin: string; revision: number } | void>(
      "remove_secret_revision",
      { name, revision }
    ),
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
  secret: (name: string, value: string, revision = 0) =>
    command<{ configured: boolean; origin: string; revision: number } | void>(
      "save_secret_revision",
      { name, value, revision }
    ),
  createSource: (name: string, kind: SourceKind) =>
    command<{ source: Source; token: string | null }>("create_source", {
      name,
      kind,
    }),
  saveSource: (source: Source) => command<Source>("save_source", { source }),
  rotateToken: (id: string, revision?: number) =>
    command<{ token: string }>("rotate_source_token", { id, revision }),
  deleteSource: (id: string, revision?: number) =>
    command<void>("delete_source", { id, revision }),
  recheckSms: () => command<void>("recheck_sms"),
  notificationApps: () => command<NotificationApp[]>("get_notification_apps"),
  sample: (text: string) => command<Job>("submit_sample", { text }),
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
