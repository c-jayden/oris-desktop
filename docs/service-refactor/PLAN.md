# ORIS independent user-session service

Current artifact/evidence: [HANDOFF.md](HANDOFF.md). Deferred follow-up:
[TODO.md](TODO.md). Windows native acceptance was explicitly deferred by Jayden H
on 2026-10-23 until a Windows test environment is available; this does not establish
Windows production readiness or pause the macOS delivery work.

## User-adjusted delivery scope — 2026-10-23

This section supersedes earlier completion/blocking rules for this delivery.
In the directly verified user turn `01a168af-5ed0-7ee0-ac11-8cb976a50755` in
chat `01a163a7-e268-7fe1-876c-6558579bceb4`, Jayden H explicitly asked that currently
unavailable platform/device/public-release checks be consolidated in TODO.md and
not keep this delivery blocked. Login startup is accepted through code review.
An Astra medium read-only review was requested and completed in that chat. It
found one existing SMS unfinished-claim reliability defect to fix before closing;
other reviewed Mac lifecycle/client boundaries had no new definite finding.

The delivery criterion is the Mac Service/CLI/client-GUI refactor, preserved
contracts/data, existing installed acceptance, the bounded SMS reliability fix
with private fault tests, and reviewable installation/recovery instructions.
Deferred requirements retain their untested/unfinished status in TODO.md; they
are not represented as passing tests. The broader cross-platform/public-release
outcome described below is a later stage. No additional environment request,
logout, real-message trigger or public release is required to close this delivery.
The current installed app must not be silently replaced by the source-only fix.

## Approved outcome and boundaries

Deliver one user-session Service that owns business data, credentials, ingestion,
content processing, durable queues, playback, automation and platform workers.
GUI and CLI are clients of the same application interface. GUI exit must not stop
the Service. Preserve existing source HTTP paths, tokens, payloads, idempotency,
mail/SMS rules, content caches, playback semantics and all existing pages.
Playback completion does not mark a message handled or prove medication taken.

No new reminder product, conversational agent, continuous microphone listening,
cloud synchronization or comprehensive MCP adapter belongs in this change.
Do not commit/push/publish, replace `/Applications/ORIS.app`, access live business
data, or modify existing reminder schedules without separate authorization.

## Authorized real-machine checkpoint — 2026-10-23

Jayden H separately authorized real Mac migration and acceptance. The installed
`mac-jVGCQm` Service now owns the prepared authoritative dataset under launchd;
actual data/credential continuity, Full Disk Access, GUI Quit/Finder reopening,
explicit stop/reconnect/start, audible playback and lock/unlock have evidence.
Sleep was requested and the same owner recovered, but system sleep/wake telemetry
is missing; full sleep acceptance remains unverified. Public signing/notarization,
new real source events and Windows native acceptance remain open. This permission
covers the reviewed local cutover, not commits, public distribution or changes to
existing reminder schedules. HANDOFF.md contains the current evidence index.

## Baseline established on 2026-10-22

Both checkouts started at `66519f1f614287e9ef77a5172f44811221ad2067`.
The source checkout had 47 modified tracked files and 70 untracked files,
including newly implemented content, translation, reading and retry modules.
All tracked source and untracked source were copied with hash verification.
Historical runtime captures under `docs/verification-*` remain in the original
checkout and have fingerprint entries in the external baseline manifest.
Credentials, environment files, user databases, dependencies and build output
were excluded. No source checkout file was changed and no commit was created.

An external private baseline directory contains the complete path/hash manifest,
source status, tracked patch and archive of copied source. Its location is in the
task's local artifact directory under `baseline/`. Treat the imported changes as
existing user work, not work authored by this refactor.

## Work packages and dependency gates

| Package | Deliverable | Required evidence | Current status |
|---|---|---|---|
| P0 | Complete source baseline, action register, platform/installation matrix | Original unchanged; all source fingerprints match | Baseline and action register established |
| P1 | Tauri-free application core, caller authorization, execution intent and recovery | Core tests without Tauri; session revocation; durable claims | Source/action audit and shared config/DB guards implemented; full platform acceptance pending |
| P2a | Independent native session host with one executor | Control/storage ready gate; no GUI process required | Mac host verified; Windows native host/CLI implemented in source and typechecked; SDK/runtime pending |
| P2b | Framed local protocol and full CLI | Transport/auth/limits; action coverage; cross-entry equivalence | Mac command/control fixtures verified; Windows host/CLI lifecycle compile; native Windows execution and installed lifecycle pending |
| P3 | All existing workers and platform interactions move to Service | Mail/SMS/notifications/audio/camera/shortcuts/tray; bounded shutdown | Mac installed workers/permissions and audible playback verified; new real source events/optional shortcuts/full session acceptance pending |
| P4 | Client GUI retaining existing pages | No database/worker ownership; pagination and invalidations | Actual installed Mac settings/history, Quit persistence, Finder reopen and explicit-stop reconnect verified; Windows native acceptance pending |
| P5 | Installation, upgrade, migration and rollback tooling | Consistent backups; replay prevention; recovery gate before workers | Real Mac in-place migration/data continuity/supervision verified; private compatible rollback/recovery verified; public distribution and Windows pending |
| P6 | Platform acceptance and remove legacy executor path | Real Mac/Windows evidence; explicit unresolved gates | Mac source delivery complete under the updated scope; deferred stage is recorded only in TODO.md |

P2b and P3 can progress independently after P2a, within this chat. No delegation
or other chat creation is authorized. Compile/test with limited concurrency.

## Application and transport contracts

- Inject explicit data/resources/environment paths and a narrow platform host;
  core code must not hold a Tauri handle. Native platform dependencies remain.
- Use macOS Unix sockets and Windows named pipes, separated from source HTTP.
  Frame UTF-8 JSON-RPC 2.0 with a four-byte big-endian payload length, initially
  bounded to 1 MiB. Reject invalid/oversized/truncated frames before allocation.
- OS-user access plus private local connection credentials identify first-party
  owner clients. Business credentials never enter WebView. Client-supplied roles
  never grant authority; future agents receive separately provisioned scopes.
  This does not defend against hostile software able to read the same user's
  private files or control their session.
- A history grant belongs to one connection, expires (initially 15 minutes), and
  is revoked by disconnect/hide/system lock/away/password changes. Rate limits
  survive reconnect. Recheck before returning sensitive results.
- Distinguish request ID, stable request key and operation ID. Deduplicate writes
  per principal/key with canonical parameter hashes. Redact stored results.
  Source token create/rotate is delivered once; retry cannot recover a plaintext
  token or rotate again.
- Persist operation intent before side effects. Keep existing Job/PlaybackRun
  and AutomationRun models, linked by IDs. Recover unstarted work; started work
  with unknown external effects becomes `outcome_unknown`, never auto-replayed.
  Cancellation request does not imply completed cancellation.
- Persist automation event/rule/version claims and running state before scripts.
  Model retries do not promise exactly-once execution or billing.
- Stable cursor queries and detail reads replace full content snapshots. Use
  configuration revisions and asynchronous operation queries.
- Bounded invalidation events contain resource/state identifiers, no message
  body. Include boot ID and sequence; subscribe before queries, resync on gap or
  overflow. Keep preview frames off the control response queue.
- GUI visibility/focus/minimized is a connection lease (initial heartbeat 5s,
  expiry 15s), used only as a verification hint, never proof of presence. Preview
  has its own lease, latest-frame delivery, device exclusion and lock revocation.

## Lifecycle and installation matrix

| Concern | macOS | Windows |
|---|---|---|
| Host | Signed user-session app host; AppKit main loop, no required main WebView | User-session native host with message loop and notification package identity |
| Transport | Private Unix socket directory, same-user verification | Logon-restricted named pipe and current-user DPAPI/private-file code typechecked; runtime unverified |
| Supervisor | LaunchAgent, one service login item | Per-user startup/supervision; replace legacy GUI startup item |
| Platform gates | FDA for SMS/notification database, accessibility, camera, audio, signing identity | Notification authorization/package identity, input/session signals, camera/audio |
| SMS | Existing read-only Rust adapter and decoding | Explicitly unsupported |
| Validation here | Private fixtures plus separately authorized real in-place installation/permission/UI/audio acceptance | Build/static tests where possible; real device unavailable until demonstrated |

The final signed host identity and bundle layout must be established before real
permission acceptance. Ready requires control plane and storage; device/source
failure means degraded state. Explicit stop disables immediate supervisor
restart. Logout terminates the session host. Session inactivity blocks playback,
camera and popup delivery. Never scan arbitrary working directories for `.env`
or inherit CLI provider configuration implicitly.

## Migration and rollback hard requirements

Prefer additive, backward-compatible schema. Stop old supervision/executor before
cutover, take a consistent SQLite backup including WAL plus configuration and
credential metadata, preserve latest data and current valid credentials. Do not
restore an old snapshot and restart workers by default.

Before worker startup, reconcile mail UIDVALIDITY/cursors/ledger, SMS database
identity/watermarks/claims, notification deduplication, HTTP receipts/batches,
briefing/playback membership and automation intent/unknown outcomes. Old revoked
tokens must not become valid on rollback. Implement only necessary conversion
for an actually incompatible supported previous version. If conversion is unsafe,
keep execution stopped, retain both datasets and diagnostics, and repair forward.

## Verification gates

Core tests without Tauri; action coverage; equivalent CLI/GUI behavior; local
authentication and per-connection history tests; conflict/idempotency/recovery;
pagination and subscription overflow; GUI fully exited while workers operate;
GUI reconnect without duplicate listeners; mute/lock/session protections; device
release; crash outcomes; installation/upgrade/rollback replay prevention.

Signing/notarization and deferred platform/device requirements still require
direct evidence before those later capabilities are accepted. Their single
remaining-work register is TODO.md. Under the user-adjusted scope above, these
deferred items do not block this Mac refactor delivery or turn code review into
a claim of real execution.
