# Code map

ORIS is one Rust crate with three executable roles and one React UI. The Service
solely owns reception, business storage, credentials, scheduling and playback.
The CLI and GUI use the authenticated local control protocol. Closing the macOS
window keeps the Service running; explicit Quit (Command+Q or the application
menu) gracefully stops the Service before exiting the client. A client crash
does not stop the Service. Source integrations retain their separate HTTP API.

## Frontend

```text
src/
  App.tsx                 Providers and the workspace entry
  components/workspace/   Shell, navigation, header, content, speech dialog and player
  pages/                  Inbox, connections, automations and settings
  components/oris/        Feature forms, message detail, mail review and native controls
  components/ui/          Shared shadcn controls
  lib/                    Commands, snapshot state, permissions and presentation
  index.css               Shared colors and layout
```

React calls `lib/api.ts` through the GUI Rust bridge. `lib/workspace.tsx` maintains
metadata and invalidation state; `lib/message-pages.ts` loads paged message rows
and content is fetched on demand.
It does not own a second queue. Permission state describes individual features;
history protection controls access to content, not message reception.

## Rust backend

```text
src-tauri/src/
  lib.rs                  Optional desktop feature and executable exports
  service.rs              Independent Service startup and shutdown
  desktop.rs              GUI window lifecycle and client bridge
  cli.rs                  CLI parsing and protocol adapter
  control/                Authentication, revisions, leases, framing and events
  app/
    commands.rs           GUI-only command wrappers
    actions.rs            Shared Service action entry points
    gui_client.rs         Persistent GUI-to-Service connections
    context.rs            Per-connection authority and request context
    core.rs               Core construction, lifetime and refresh coordination
    core/                 Settings, sources, read models, presence and playback
    scheduler.rs          One worker group and shared failure helpers
    scheduler/            Presence, delivery, summary, translation and source loops
    history.rs            Optional password/face history unlock
    shortcuts.rs          Native global shortcut registration
    gate_tests.rs         Playback-rule test source
  domain/model.rs         Shared wire and persisted data types
  storage/
    db.rs                 Serialized SQLite worker and shared storage primitives
    db_jobs.rs            Message queries, ingestion and job mutations
    db_sources.rs         Source persistence and authentication
    db_retention.rs       History clearing and retention
    db_migrations.rs      Backed-up, versioned schema/settings migration
    db_briefings.rs       Recovery episodes, claims and atomic completion
    config.rs             Settings validation and environment overrides
    secrets.rs            Environment and platform credential storage
  integrations/
    api.rs                Source-authenticated local HTTP endpoints
    mail.rs               Read-only IMAP connection and interruptible IDLE waits
    mail/                 MIME decoding, explicit history reads and tests
    services.rs           Summary contracts and shared content requests
    services/             HTTP transport, speech, classification and tests
    automation.rs         Fixed user-configured script hooks
    codex_hook.rs         Dedicated hook-source bootstrap
  platform/
    native.rs             Platform dispatch and shared capability reporting
    camera.rs             Camera preview command lifecycle
    face.rs               Local owner matching
    notifications.rs      macOS notification adapters and platform dispatch
    windows.rs            Windows input, session and credential integration
    windows_camera.rs     Windows camera capture and preview
    windows_notifications.rs  Windows notification listener
    speech.rs             One local audio worker
    tray.rs               Compact state and pending indicators
```

`pub(crate)` exposes modules inside the app, not as network APIs. Both the UI
and CLI call the Service; only the Service and its HTTP endpoints own Core and
the database worker.

## Follow a message

1. A UI command, HTTP source, mail worker or notification adapter submits input.
2. SQLite atomically saves the original event, speech job and retry receipt.
3. Ordinary event batches can request source summaries. Exact speech bypasses
   summarization and preserves its wording.
4. After a blocked interval, the database claims pending event jobs into fixed
   briefing segments. Original jobs remain linked and cannot also play.
5. The summary service returns text plus covered event IDs. A briefing requires
   complete coverage and unchanged membership before its result is committed.
6. The scheduler selects ready work without allowing a failed summary to block
   unrelated exact speech. Presence, mute, system state and bounded manual
   permissions decide whether sound is allowed.
7. Audio preparation is silent. The scheduler rechecks state and generation
   before sound. Completion atomically finishes a briefing and its members.
8. The Service emits bounded resource invalidations; clients refresh metadata
   and visible pages. History grants are connection-bound and revoked on lock,
   disconnect or expiry, independently of background ingestion.

The single database worker and SQL transactions serialize claims with incoming
merges, cancellation, expiry and completion. No timestamp-only cutoff or in-memory
list substitutes for persistent briefing membership.

## Platform boundaries

macOS uses `native/Bridge.swift`, `Camera.swift` and `FaceBridge.cpp`.
Windows Rust adapters live under `platform/windows*.rs`, with native
`WindowsBridge.cpp`, `WindowsCamera.cpp`, `WindowsNotifications.cpp` and
`WindowsSupport.h`. Local face inference shares the C++ bridge/models.
`build.rs` chooses platform build paths.

Windows notification listening requires package identity in addition to runtime
consent. Identity manifests and NSIS hooks live under `native/windows`; build
and signing helpers live under `scripts/windows`. Missing notification identity
does not disable the API, mail, activity sensing or voice.

Mail refresh signals the existing per-source worker and shuts down its registered
IDLE socket. The caller awaits the blocking wait's exit before another poll;
ordinary polls keep ownership of their cursor until persistence succeeds.

## Verification boundary

Tests are kept beside the behavior they describe. New test source is not a
passing result: this implementation pass permits source edits and static review
only. New Windows/native/packaging paths and cross-platform playback behavior
remain uncompiled and unaccepted on devices.

## Maintenance hotspots

Core keeps one owner and one runtime lock. Its feature implementations live in
`app/core/`; camera and refresh state are grouped inside Runtime without adding
workers, storage or synchronization. The page modules compose the existing feature forms and message/review views
from `components/oris/`. Their local state stays inside each original component;
there is no additional controller layer or shared form framework. Action names currently appear in several adapter tables;
`scripts/audit-action-contracts.py` checks their coverage.

Windows installation and native modules remain gated at runtime contract zero.
See [RELEASE_CHECKLIST.md](RELEASE_CHECKLIST.md) for the remaining native
acceptance items before enabling production execution.

Large regression modules are stored beside their implementation behind the same
`cfg(test)` boundaries. Moving them does not reduce the test suite. Request guards
and database transactions retain their internal order; long declarative action
tables are not split into extra dispatch layers solely to meet a line limit.
