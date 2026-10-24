# Action migration register

The imported working tree, not HEAD alone, is the behavioral baseline. Every existing Tauri action must retain its contract unless a row explicitly records an approved retirement. Status is implementation evidence, not a promise of runtime acceptance.

| Existing action | Target | Status |
|---|---|---|
| `set_muted` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `check_and_speak` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `configure_history_password` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `unlock_history` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `lock_history` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `unlock_history_face` | Service platform interaction | Preserved; GUI bridge forwards to Service |
| `get_snapshot` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `get_permissions` | Service platform interaction | Preserved; GUI bridge forwards to Service |
| `update_settings` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `save_secret` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `remove_secret` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `create_source` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `save_source` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `rotate_source_token` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `delete_source` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `submit_speech` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `job_action` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `player_action` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `presence_action` | Service platform interaction | Preserved; GUI bridge forwards to Service |
| `test_connection` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `save_automation` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `delete_automation` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `clear_history` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `get_output_devices` | Service platform interaction | Preserved; GUI bridge forwards to Service |
| `get_available_voices` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `get_camera_devices` | Service platform interaction | Preserved; GUI bridge forwards to Service |
| `start_camera_preview` | Service platform interaction | Preserved; GUI bridge forwards to Service |
| `get_camera_frame` | Service platform interaction | Preserved; GUI bridge forwards to Service |
| `stop_camera_preview` | Service platform interaction | Preserved; GUI bridge forwards to Service |
| `get_notification_apps` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `submit_sample` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `authorize_secret` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `choose_script` | GUI local navigation/file selection | Preserved locally |
| `open_logs_folder` | GUI local navigation/file selection | Preserved locally |
| `open_config_folder` | GUI local navigation/file selection | Preserved locally |
| `clear_environment_override` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `adopt_legacy_theme` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `migrate_legacy_credentials` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `save_notification_apps` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `recheck_notifications` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `get_automation_runs` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `mail_setup` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `plan_mail_review` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `start_mail_review` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `get_mail_reviews` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `get_mail_review_items` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `cancel_mail_review` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `get_mail_review_body` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `enqueue_mail_review_summary` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `replay_mail_review_summary` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `reuse_mail_review_results` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `recheck_sms` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `save_sms_topics` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `open_minimax_console` | GUI local navigation/file selection | Preserved locally |
| `open_external_link` | GUI local navigation/file selection | Preserved locally |
| `get_mail_original` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `recover_mail_summary` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `retry_full_translation` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `get_summary_evidence` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |
| `prepare_reading_points` | Shared application service / CLI | Preserved; GUI bridge forwards to Service |

| `report_operation_failure` | GUI redacted diagnostic adapter | Preserved |

## Additional service contracts

- Explicit lifecycle: start, status, stop, restart; no query-triggered restart after an explicit stop.
- Messages: server-side filtering, stable cursor pages, on-demand originals and content.
- Operations and invalidations: durable operation lookup; bounded subscription with boot identity and sequence.
- Diagnostics: capability/degraded state, installation identity, recovery gate and redacted export.
- One connection owns each history authorization and GUI/preview lease.

Imported async action count: 60; additionally `report_operation_failure` is a synchronous, redacted GUI diagnostic adapter.

## Paged GUI query adapters

The original Tauri `get_snapshot` name now forwards to `workspace.get` for the
updated GUI, returning metadata plus `query_contract: paged-v1`. The legacy local
control `get_snapshot` remains an explicit compatibility read; it is not polled
by the GUI. Added Tauri adapters are `get_messages`, `get_message_detail`,
`get_message_events`, `get_message_text` and `get_automation_run`.

Content member/range continuations carry the selected record's revision. Large
explicit replies use bounded interleaved response chunks. List rows never carry
full originals, speech parts or fact/evidence arrays; `detail_loaded: false`
prevents them being mistaken for selected detail payloads.

## Operation lifecycle additions

- `operations.list` returns stable bounded pages of owner/automation operations,
  with content-free resource links. Other principals are excluded.
- `operations.get` exposes terminal/active state and durable `cancel_requested`.
- `operations.cancel` is idempotent by operation ID. Accepted work may cancel
  before execution. Stopping started work records `outcome_unknown`, preserving
  already saved changes and preventing automatic replay.
- CLI `operations follow` uses the same authenticated session and prints JSON
  lines until a terminal state. Its summary includes that state; terminal does
  not imply success. `--count` may bound observations.
- Core/session authorization lives in `app/context.rs`; transport adapters issue
  the context, and background jobs inherit no client history grant.

## Configuration revision additions

Sources and automation rules expose additive numeric revision metadata. Source
save/mail save/rule save bind the draft's revision; token/delete/SMS-topic and
notification-edit commands accept the selected resource revision. The Service
checks before dispatch and in the committing transaction. The CLI can supply
`--expected-revision`; GUI editors retain the opening value. Config file writes
omit runtime revision metadata, and file bootstrap reconciles source changes.
Notification multi-selection is one configuration/database commit. Source token
reference changes update auth binding and revision together. Settings boot synchronization and provider-secret revisions are implemented in
the later credential sections below; the initial checkpoint is historical.

## Notification speech options

`save_notification_apps` accepts an optional `options` object with
`summary_enabled`, `sender_only`, `debounce_enabled`, and `debounce_seconds`
(1–60). Existing callers may omit it to preserve source policy. The selected
applications and options commit together; edits still require the current source
revision. New UI selections leave AI off until explicitly enabled.

Enabling AI resets unfinished notification preparation so previously collected
pending messages can be organized. Completed, handled, archived, and deleted
history is not re-enqueued. Sender-only mode instead prepares a local application
and sender announcement. It preserves local originals while excluding their
bodies from AI processing, speech, and automation payloads. Policy changes revoke
unfinished narration and stale summary results; original playback and old body
replays cannot override the current source policy. Already admitted provider
requests may finish, but their late results cannot publish narration after the
policy change.

Notification debounce defaults to 30 seconds per source and identifiable sender.
Only a new delivery restarts that sender's timer; another sender has an independent
batch. Existing batch bounds (20 events / 10,000 characters) keep unusually large
bursts in bounded batches without discarding originals. A batch occupies one main
list row, with originals and their notification timestamps stored chronologically.
Notification batches are excluded from cross-source catch-up briefings.

Sender metadata uses `senderName` / `senderDisplayName` when supplied; the WeChat
adapter also recognizes its notification contact/conversation title. Unknown
senders remain separate and sender-only announcements name only the app. This is
limited by the metadata the operating system exposes: it does not identify group
members from private body text or inspect an application's internal chat database.

Enabling the global collector records `notification_enabled_at` together with the
settings transaction. Polling resumes from this boundary rather than from the
later poll time, preserving messages received immediately after enabling capture.

The isolated `scripts/test-notification-policies.py` runner validates the typed
save/revision contract, real 30-second independent timers, backlog organization,
private announcements, replay refusal, and deduplication using a loopback model
stub. It keeps playback muted and uses synthetic notifications only.

## Provider credential adapters

- `secrets.status` and workspace `secret_revisions` expose metadata only.
- `secrets.set`/`secrets.remove` return safe status metadata after a versioned
  commit; semantic CLI verbs use them.
- Baseline `save_secret`/`remove_secret` retain null success values and accept the
  expected credential revision. New GUI `save_secret_revision` and
  `remove_secret_revision` adapters preserve confirmed revisions for local queues.
- `clear_environment_override` requires the current Settings revision. Settings
  boot synchronization rejects drafts based on earlier file/override values.
- Mac file-host credential writes stage/publish with rollback; Windows DPAPI and
  same-reference mail value-generation support remain part of the full goal.

## Preview delegation and mail generations

`preview.start` adds a native-bridge-only envelope around the existing preview
startup result. `preview.frame` uses a dedicated connection/slot/writer, bound by
a private capability to the original live visible history grant. Baseline camera
RPC shapes remain unchanged, and the GUI strips the capability before WebView.
CLI `devices preview` is the long-lived counterpart for an explicit console lease.
Mailbox same-reference credential changes now advance Source revisions at
preflight/commit/boot, including provider variables referenced by a mailbox.

## Offline Service maintenance and package inspection

The CLI handles `service backup`, `prepare`, `reconcile`, `recovery-status` and
`migrate --legacy-data-dir` before opening a control connection. They require the
sole executor stopped; migration additionally excludes the old executor and
publishes only at a new target. These are explicit maintenance actions, not
client-side business execution. No workers or old-data restoration are started.

`service package-check --package` is read-only and does not require `--data-dir`.
It checks the fixed signed Service/client/CLI layout and contract without executing
the package or opening any business DB. `--allow-development-package` applies
only to explicit development inspection. Neither action claims installation,
launchd loading, permission transfer or executable app rollback acceptance.

## Installed CLI lifecycle additions

`service install --package --target-app` explicitly publishes a validated app and
private binding. `service rollback` uses the same compatible-app transaction and
preserves current DB/credentials. `service installation-status` reads binding
metadata; it does not start the executor. `service reconcile-install --no-start`
finishes a stopped interrupted app swap forward and confirms the bound job
unloaded. Installation does not inherit client provider variables.

Bundled CLI defaults to the bound `~/.oris`; unbundled development commands need
`--data-dir`. The primary Service app's no-argument launch is an explicit start
and GUI-open action. GUI reconnect and ordinary CLI queries remain read-only
clients of a stopped/running owner. `--no-workers`/`--no-supervisor` installation
policies require explicit development mode and private fixture HOME/data paths.

## Versioned legacy adoption

`adopt_legacy_theme` retains its null success value and requires the opening
Settings revision. Native GUI forwarding accepts an optional `expected_revision`,
with its cached revision as the compatibility fallback. The backend commits the
pending marker/theme/revision together and uses `settings/singleton`, matching
normal Settings operation resources. Explicit theme choice closes adoption.

Legacy system import is a separate one-pass startup or explicit authorization
boundary, never a status-query side effect. Startup permission is derived from a
validated production binding; fixture/development starts do not read system
credentials. Source/auth index and mail/provider generations reconcile after
imports, including custom environment references. Security/history, owner identity
mutation and bulk credential migration have explicit target resource identities.

## Mail draft lifecycle actions

`mail.drafts.list` returns the latest saved/interrupted draft per source, with a
setup UUID and nonsecret Source configuration. It requires owner authentication
and a live history grant. `mail.drafts.discard` accepts that exact setup `id`, a
stable request key, and links the operation to `mail_setup`. It never discards a
newer setup merely because both share a source ID. CLI aliases are `mail drafts`
and `mail discard-draft`; no existing GUI command was removed.

Saving `mail_setup` keeps its existing Outcome fields. It registers setup intent
before credential persistence, applies latest-intent/source-revision checks at
activation, and retains the newest failed draft. Its credential can be reused by
an exact saved-draft retry with no plaintext retrieval. Discard/supersession does
not claim that a blocking probe has already stopped; in-use leases delay value
collection. Source removal uses ownership/reference guards instead of unconditional
credential-name deletion. The source-level action/effect register below now covers all dispatch entries; physical provider and device acceptance remains separate.

## Action/effect audit and resource recovery

`action-effects.json` classifies every current Service dispatch entry explicitly,
plus all imported GUI-local navigation/diagnostic entries. The baseline contains
61 retained entry names; current GUI has 68 wrappers. The coverage script checks
that no dispatch entry falls through an unaudited default. This is a manual source
register with a coverage guard, not physical acceptance of every provider/device.

Read-through getters may populate voice/mail caches but do not admit new speech
or analysis. History/preview authorization is connection-scoped and not replayed.
Durable commands keep request-keyed operation intent; queue admission is separate
from ReviewRun/Job/PlaybackRun completion. Local picker/folder/browser navigation
stays in the GUI after an owner guard and does not open a business DB there.

Source allocation and notification multi-add now persist `intent` resource IDs
before the authored-file transaction. If commit/response is lost, those IDs remain
available without falsely claiming `result`/`created`. Connection tests, credential
authorization, mail planning/recovery and history clearing identify explicit
provider/source/job/event/history targets before effects. Runtime playback links
are labeled `observed_target`, since concurrent playback can move; refresh links
are `requested_target` sources rather than a promise of newly ingested messages.

Background review delivery back-links its queue Job to original review operations.
An existing delivery/replay also associates the returned Job/PlaybackRun with the
new control request, without creating another message. Resource metadata contains
IDs/relations only, never authorization codes, message bodies or model output.

## Windows offline installed ownership

Windows developer install/reconcile/rollback are offline CLI controllers, outside
the business action dispatcher. They serialize on a separate installation lock,
require stopped executor ownership, retain current data and a fresh backup, copy
only to a new package path and persist an exact previous/next ownership journal.
They may register/disable only the validated installation UUID task. A ready
binding is distinct from actual task/process/device acceptance. `--no-start`
keeps the task disabled; explicit lifecycle activation occurs after owner locks
are dropped. Status reads metadata/task state only. Production publication is
refused, and no existing GUI command acquires a new installation effect.

The future Windows production stopped commit now journals exact prior/target
sparse identity before a native per-user deployment request. Unknown outcome or
previous success does not authorize reissue. Explicit reconciliation can observe
the actual target; only an explicit registration retry flag permits a new request
after native completion has been checked. No ordinary query or business action
can invoke deployment, and production publication remains disabled. Identity
deployment is distinct from the primary process actually receiving that identity
and from notification consent; startup verifies the host separately.

Windows default resolution reads protected installation metadata and verifies
running role/build identity; it cannot start or adopt a dataset. Only an explicit
primary no-argument app launch invokes lifecycle start, observes the Service's
session status, then calls the existing `service.open_gui` action once. An unknown
GUI request result is not retried. No new GUI business wrapper/dispatcher effect
is introduced. Index publication is an offline installer effect with a user-wide
guard and an exact journaled transition; ready data ownership is published last.

Windows uninstall is an explicit offline CLI effect outside business dispatch.
It disables/removes only the verified UUID task, confirms normal owner shutdown,
takes a current backup and journals exact current-user identity removal before
unbinding. Unknown removal is not replayed; explicit retry still rejects foreign
identity. Retained data is tombstoned inactive and reused only by explicit install.
Code cleanup is a separate stopped-owner command for captured uninstall/retired
files: live/current/default/registered code, self deletion, unknown paths and changed
digests are refused. It preserves business/legacy/credential/backup paths and
does not recursively purge any directory. Production invocation remains gated.

Windows first-install preparation opens only the shared offline DB/config/env
actor in a new private stage, explicitly converts selected legacy input when
requested, audits/closes it and publishes a non-executable prepared marker.
Ordinary preflight cannot claim that marker as development data. An immutable
publication intent precedes package copy; pending intent blocks normal activation
and must recover forward against its exact artifact/data identity. Mode/schema/
actual-runtime checks precede production preparation. Existing native identity
unknown-outcome records are reused, not restaged or automatically reissued.

Windows uninstall registration now transacts only the exact current-user product
key after full before/next ownership checks. Its primary UI delegates to an
un-packaged, hash-verified helper and waits for the packaged launcher to exit.
Pending code cleanup is reported separately and data remains retained. Deployed
legacy helper replacement accepts only pinned/previously approved exact bytes,
records original/replacement snapshots and holds the captured root uninstaller
fence through commit. It never executes an old uninstaller or overwrites an unknown
script. Loaded-script/self-copy race behavior remains unverified and gated.
