// Shared frontend wire types for Service state, paged records and command arguments.
export type SourceKind = "webhook" | "mail" | "notification" | "sms"

export type JobAction =
  | `caption-time:${string}:${string}`
  | "snooze"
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
  | "request_calendar"
  | "request_accessibility"
  | "request_input_monitoring"
  | "open_input_monitoring_settings"
  | "open_camera_settings"
  | "open_calendar_settings"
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
  applied?: boolean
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

export type PronunciationScope = "all" | "zh" | "en"

export interface PronunciationRule {
  word: string
  pronunciation: string
  scope: PronunciationScope
}

export interface SpeechProfile {
  voice_id: string
  speed: number
  pitch: number
}

export type CaptionMode =
  "always" | "when_muted_or_unavailable" | "billing_fallback_only" | "off"

export type SpeechProvider = "minimax" | "openai"

export type SummaryStyle = "concise" | "standard" | "detailed"

export interface UsageDayBucket {
  day: string
  summary_requests: number
  summary_tokens_in: number
  summary_tokens_out: number
  tts_requests: number
  tts_chars: number
  subtitle_only_deliveries: number
}

export interface UsageProviderBreakdown {
  provider: string
  kind: string
  requests: number
  input_chars: number
  tokens_in: number
  tokens_out: number
}

export interface UsageSummary7d {
  summary_requests: number
  summary_fallback_requests: number
  summary_tokens_in: number
  summary_tokens_out: number
  tts_requests: number
  tts_chars: number
  subtitle_only_deliveries: number
  days: UsageDayBucket[]
  providers: UsageProviderBreakdown[]
}

export interface OpenAiVoiceProfile {
  voice_id: string
  speed: number
}

export interface OpenAiSpeechSettings {
  base_url: string
  model: string
  reuse_summary_credentials: boolean
  instructions?: string
  credential_origin?: string | null
  profiles?: Partial<Record<"zh" | "en", OpenAiVoiceProfile>>
}

export interface Settings {
  output_language: "zh" | "en"
  theme: "light" | "dark" | "system"
  show_in_dock: boolean
  salutation: string
  speech: {
    provider?: SpeechProvider
    original_endpoint?: string
    base_url: string
    model: string
    voice_id: string
    speed: number
    pitch: number
    volume: number
    pronunciation_dict: { tone: string[]; rules?: PronunciationRule[] }
    profiles?: Partial<Record<"zh" | "en", SpeechProfile>>
    openai?: Partial<OpenAiSpeechSettings>
  }
  summary: {
    base_url: string
    model: string
    context_tokens?: number
    style?: SummaryStyle
    fallback_enabled?: boolean
    fallback_base_url?: string
    fallback_model?: string
    fallback_reuse_key?: boolean
    credential_origin?: string | null
    fallback_credential_origin?: string | null
  }
  server: { enabled: boolean; host: string; port: number }
  notifications_enabled: boolean
  presence_enabled: boolean
  camera_assist_enabled: boolean
  muted: boolean
  muted_until?: number | null
  shortcuts: {
    check_and_speak: string | null
    toggle_mute: string | null
    toggle_pause?: string | null
    skip_current?: string | null
    replay_last?: string | null
  }
  paused: boolean
  quiet: boolean
  quiet_schedule_enabled: boolean
  quiet_start: string
  quiet_end: string
  pause_during_meetings: boolean
  pause_during_camera?: boolean
  respect_system_focus?: boolean
  require_headphones?: boolean
  calendar_enabled?: boolean
  calendar_ics_url?: string
  calendar_meeting_guard?: boolean
  calendar_pre_meeting_minutes?: number
  morning_briefing_enabled?: boolean
  retention_days: number
  merge_window_seconds: number
  idle_seconds: number
  identity_ttl_seconds: number
  away_poll_seconds: number
  duck_other_audio?: boolean
  caption_mode?: CaptionMode
  output_device: string
  camera_device_id: string
  onboarding_completed: boolean
  autostart: boolean
}

// Partial updates avoid replacing preferences that another editor saved concurrently.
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

// The collected original is separate from the job summary and translated presentation.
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

// A playback unit can refer to several originals and keeps its own preparation and playback state.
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
  summary_mode?:
    | "ai"
    | "original"
    | "fallback"
    | "filtered"
    | "notice"
    | "notification_sender"
    | "timeline"
    | null
  delivery_mode?: "audio" | "subtitle_only" | null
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
  output_muted?: boolean
  output_builtin_speaker?: boolean
  output_device_available?: boolean
  focus_active?: boolean
  focus_status?: string
  calendar_busy?: boolean
  calendar_status?: string
  next_meeting_title?: string | null
  next_meeting_start_ms?: number | null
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

export interface MessageQuery {
  view?: "pending" | "unhandled" | "history" | "all"
  archived?: boolean
  source_id?: string
  search?: string
  before?: [number, string]
  limit?: number
}

// List pages carry summaries and a stable continuation cursor, not full message bodies.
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

// Invalidations identify what became stale; clients fetch the affected state separately.
export interface ResourceChange {
  resource?: string
  resync_required?: boolean
  connection_lost?: boolean
}

// Workspace state is a read model from the Service; React does not own the underlying jobs.
export interface Snapshot {
  caption_time_picker?: [string, string] | null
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
  minimax_credentials?: Record<
    string,
    {
      verified?: boolean
      destination_origin?: string | null
      configured: boolean
      origin: string
      revision: number
    } | null
  >
  secret_status: {
    minimax: boolean
    tts_openai?: boolean
    summary: boolean
    summary_fallback?: boolean
    calendar_ics?: boolean
  }
  secret_revisions?: {
    minimax: number
    tts_openai?: number
    summary: number
    summary_fallback?: number
    calendar_ics?: number
  }
  secret_origins?: {
    minimax: string
    tts_openai?: string
    summary: string
    summary_fallback?: string
    calendar_ics?: string
  }
  calendar_ics_host?: string | null
  tts_billing_blocked?: string | null
  usage_7d?: UsageSummary7d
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
