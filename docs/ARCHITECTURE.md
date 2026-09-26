# Code map

ORIS Desktop is one Rust crate and one React UI sharing a durable queue. The
personal assistant can run elsewhere; this process handles local reception,
availability, synthesis, playback and history.

## Frontend

```text
src/
  App.tsx                 Navigation, history lock and persistent player controls
  pages/                  Inbox, connections, automations and settings
  components/oris/        Camera, shortcut, history-lock and other ORIS controls
  components/ui/          Shared shadcn controls
  lib/                    Commands, snapshot state, permissions and presentation
  index.css               Shared colors and layout
```

React calls `lib/api.ts` and reads Rust snapshots through `lib/workspace.tsx`.
It does not own a second queue. Permission state describes individual features;
history protection controls access to content, not message reception.

## Rust backend

```text
src-tauri/src/
  lib.rs                  Tauri commands, tray, shortcuts and background startup
  app/
    commands.rs           React command entry points
    core.rs               Shared app actions and runtime state
    scheduler.rs          Presence, summary, collection and playback loops
    history.rs            Optional password/face history unlock
    shortcuts.rs          Native global shortcut registration
    gate_tests.rs         Playback-rule test source
  domain/model.rs         Shared wire and persisted data types
  storage/
    db.rs                 Serialized SQLite worker and original queue operations
    db_migrations.rs      Backed-up, versioned schema/settings migration
    db_briefings.rs       Recovery episodes, claims and atomic completion
    config.rs             Settings validation and environment overrides
    secrets.rs            Environment and platform credential storage
  integrations/
    api.rs                Source-authenticated local HTTP endpoints
    mail.rs               Read-only IMAP and interruptible IDLE waits
    services.rs           MiniMax and structured summary responses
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
and HTTP endpoints share Core and the database worker.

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
8. Rust emits `oris:changed`; the UI fetches a new snapshot. A protected history
   snapshot redacts message content independently of background playback.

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
