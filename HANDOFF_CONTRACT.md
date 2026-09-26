# ORIS implementation contract

Current instruction: finish source edits and static review only. Do not run
tests, compilers, builds or the application, open cameras, inspect real mail or
notifications, or call live providers. Credentials will be supplied later.
Earlier check results apply only to their recorded historical revisions.

Wire fields and Tauri argument names use snake_case. Times are Unix milliseconds.
Rust owns persisted state; React refreshes `get_snapshot` on `oris:changed`.

## Product rules

- Reception, permission availability, history access and permission to make sound
  are separate decisions. Camera and notification permissions never globally gate
  ingestion or the workspace.
- Activity is the default presence signal. `idle_seconds` defaults to 120
  (15–3,600 allowed). Without camera assistance, input-idle means away.
- Optional camera assistance checks at that threshold and repeats at the same
  interval while input remains idle. An owner observation can maintain presence.
  Recent input does not require verification. Failure falls back to activity.
- `presence_enabled=false` selects manual delivery. Camera assistance uses
  `camera_assist_enabled`; it is not a mandatory identity gate.
- There is no sensitivity-based speech policy. Legacy sensitivity and
  `confirm_private` fields remain compatibility inputs only.
- Mute stops sound and preserves unfinished messages; lock/sleep also revokes
  audio. Returning or unmuting can prepare one fixed recovery batch.
- Return briefings summarize event originals only. Exact `speak` jobs are never
  rewritten. A briefing may have multiple bounded segments.
- Missing/failed summaries remain pending and retry. No automatic original-text
  fallback. Original reading is a separate explicit local action.
- Optional password protection hides history/configuration and does not block
  reception or speech. Password hashes are local; they are never in snapshots.

## Commands

Existing source, voice, camera and automation commands retain their names.

- `get_snapshot {}`: settings, presence, playback, sources, jobs, events,
  automation data, diagnostics and current capabilities. When history is locked,
  message/source/automation collections are redacted.
- `get_permissions {}`: platform-specific capability checks; not a global gate.
- `update_settings {patch}`: validated deep merge; protected configuration
  requires unlocked history when a history password has been configured.
- `set_muted {muted}`: update the sound barrier independently of history access.
- `check_and_speak {}`: refresh enabled collectors and capture an explicit local
  playback batch. It does not unmute or reset collection cursors.
- `configure_history_password {password}`: set/change a password; empty removes
  it after existing history protection is unlocked.
- `unlock_history {password}`, `lock_history {}`,
  `unlock_history_face {}`: local client-history controls.
- `save_secret {name,value}`: minimax, summary or mail:<source_id>. Empty removes
  the platform-store override; environment credentials remain available.
- `create_source {name,kind}`, `save_source {source}`,
  `rotate_source_token {id}`, `delete_source {id}`: existing source management.
- `submit_speech {text}`, `submit_sample {text}`: exact local speech.
- `job_action {id,action,confirm_private?}`: play, pause, skip, retry, replay,
  handled, unhandled, cancel, and `play_original`. The latter is an explicit
  event-only action that creates separate exact speech without consuming a
  pending briefing. The legacy confirmation argument has no sensitivity effect.
- `player_action {action}`: pause/resume/stop/skip.
- `presence_action {action}`: enroll/enroll_add/verify/forget, profile recovery,
  feature-specific permission requests and system-settings links.
- `test_connection {kind,source_id?}`: minimax/summary/mail.
- `save_automation {rule}`, `delete_automation {id}`, `clear_history {}`,
  `get_output_devices {}`: existing management commands.

## Data and compatibility

Settings add `camera_assist_enabled:boolean=false`, `muted:boolean=false`,
and `shortcuts:{check_and_speak:string|null,toggle_mute:string|null}`.
New installations default `presence_enabled=true`; migration preserves an
explicit old value. Existing voice, summary, server, notification, quiet schedule,
retention, merge window, device, onboarding, salutation and autostart settings
remain. Old `identity_ttl_seconds` and `away_poll_seconds` fields are retained
for deserialization compatibility and do not drive the new presence schedule.

Snapshot adds `history_lock:{enabled,locked}`, `refresh:{running,results}`,
`shortcut_error`, `capabilities`, and `presence.basis`. Secrets and password
hashes are excluded. Runtime mute is reported even if a persistence error occurred.

Source kinds remain webhook/mail/notification, plus the internal local source.
Wire `sensitivity` is accepted but persisted as `normal`; the UI does not
expose public/private tiers. `summary_enabled` controls ordinary source-event
summaries, not whether exact speech is rewritten.

Jobs retain their original IDs, source IDs, event IDs, text, originals, priority,
expiry, handling and status fields. `kind=briefing` adds a derived speech job.
`status=briefing_member` means the original is claimed by a briefing and cannot
also enter the ordinary summary/playback queue. Completing speech never sets
business `handled=true`.

## Database and scheduling

Schema v2 is applied in a transaction after a SQLite backup including committed
WAL data. It normalizes legacy sensitivity and maps old paused/quiet state into
`muted` only when the new field is missing, then clears the old duplicate flags.
Do not overwrite explicit user choices or expose password hashes.

Persistent backlog metadata records a pending recovery episode. A transaction
creates briefing jobs and `briefing_members` relations, locking original event
jobs against further merging or playback. Each segment includes at most 50 events.
New arrivals after the claim remain separate. `speak` is always excluded.

The database checks summary input IDs and membership before accepting a result.
Briefing summaries must cover the complete expected event-ID set. Successful
playback atomically completes the segment and its members. Source disablement,
expiry and member cancellation invalidate stale drafts; remaining originals are
eligible for a replacement. Explicit skip/cancel of a briefing applies to its
members and must not immediately recreate it.

Failed briefings do not block ready exact-speech jobs. Retention preserves
unfinished work, its originals and retry receipts. Restarted in-flight audio is
interrupted, not assumed heard. Replaying an unfinished briefing must finish its
original members; replaying completed history must not reopen completed work.

Before sound, recheck job state, source state, system lock, mute and the audio
generation. Late synthesis/preparation results cannot undo mute, skip or pause.
History unlocking does not grant speech; manual job/batch grants remain bounded
to the selected IDs and are revoked on system lock.

## Refresh and integrations

Mail has one worker per source and one cursor writer. A refresh epoch plus
registered IDLE sockets wakes the existing worker; dropping a blocking task
future is not cancellation. Complete refresh results must belong to the observed
epoch. Refresh waits are bounded and individual errors remain visible.

IMAP establishes a new-only baseline and uses EXAMINE/BODY.PEEK. Notifications use
platform capabilities independently. API/webhook endpoints accept pushes and
cannot fetch arbitrary upstream messages. Idempotency remains source-scoped.

Windows source includes input/session events, DPAPI credentials, native camera
capture and a notification listener. The listener additionally needs the signed
external-location identity package, capability declaration and OS consent.
Unpackaged operation leaves other features available. Build and device acceptance
for these paths are pending.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and
[docs/ACCEPTANCE.md](docs/ACCEPTANCE.md). Commands listed for future validation are
not authorization to run them during the current source-only pass.
