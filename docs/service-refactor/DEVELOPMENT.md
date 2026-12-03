# Isolated service development

Current entry points: [developer checks](../DEVELOPMENT.md),
[delivery evidence](HANDOFF.md), and [deferred work](TODO.md).
The detailed implementation checkpoints below preserve protocol and platform
rationale; dated acceptance statements are historical.

These commands use new fixture data and do not replace the installed application.
Installed execution requires a prepared dataset and a ready, signed package
binding. The current authorized real installation and permission evidence is in
HANDOFF.md; commands in this runbook still require explicit private fixture paths.
macOS native tools
and the existing prepared OpenCV dependency are required.

Build the independent executables without the optional desktop adapter:

```sh
python3 scripts/cargo-low-disk.py build --no-default-features \
  --features isolated-release --bins -j 1
```

Run the automated isolated control/CLI smoke check:

```sh
python3 scripts/test-service-control.py
```

That check creates a private `/tmp/oris-test-*` fixture directory, starts a new
native process with source/device workers disabled, tests authentication and
stable request keys, and explicitly stops it. It removes the synthetic fixture after confirming its owned Service stopped and
writes a redacted evidence summary to the repository. Its
`owner.token` is a local connection credential, not a source/provider token.
Do not add fixture directories, credential files or user databases to Git.

For manual work, create a fresh absolute data directory and pass an absolute
resources directory. Start the service in a separate terminal:

```text
oris-service --data-dir /absolute/fixture --resources /absolute/resources --no-workers
oris --data-dir /absolute/fixture service status
oris --data-dir /absolute/fixture actions
oris --data-dir /absolute/fixture call messages.list --params-stdin
oris --data-dir /absolute/fixture service stop
```

The message query reads JSON such as `{"limit":20,"archived":false}` from stdin.
Mutations require `--request-key` and JSON parameters on stdin. Reuse the same
key and exact intended parameters when a response is lost; do not automatically
retry with a new key. A duplicate can return only operation status, because
sensitive results and one-time source tokens are not persisted for replay.

`--unlock-stdin` accepts one JSON envelope containing `password` and `params`,
unlocks the same connection used by the action and closes it when the command
ends. Never put passwords, source tokens or provider keys in command arguments.
The service loads provider configuration only from its explicit data directory;
client ORIS environment variables do not configure the running service.

The four-byte big-endian frame length excludes the header. Payloads are UTF-8
JSON-RPC 2.0 objects, at most 1 MiB. Authenticate before other calls. Request IDs
correlate responses; request keys deduplicate mutations; operation IDs identify
persisted execution state. They are distinct identifiers.

GUI clients should renew `gui.heartbeat` every five seconds with `visible`,
`focused` and `minimized` booleans. Leases expire after fifteen seconds. Preview
requires a live visible lease, belongs to its connection and is independently
renewed by authorized frame retrieval. Disconnect/hide/expiry/lock release it.
Focus is a verification hint and never replaces native input/session evidence.

Subscribe to invalidations before querying resources. Retain the returned boot
ID and sequence watermark, consume `events.next`, and query again after resource
invalidation. `resync_required` means discard assumptions and subscribe/query
again. Preview frames use a dedicated secondary transport in the GUI Rust bridge;
control requests and heartbeats remain on the primary connection.

Native Service tray/shortcut registration and headless synthetic workers have
development evidence. Installed supervision, real device/source acceptance,
Windows transport and real-user signed upgrade/rollback acceptance remain unfinished. Follow
HANDOFF.md and TODO.md for current acceptance; historical checkpoints below
do not override those records.

## Command families and revisions

`oris --help` lists the implemented `messages`, `playback`, `sources`, `mail`,
`content`, `settings`, `secrets`, `history`, `presence`, `devices`, `voices`,
`automations`, `operations`, `events`, `diagnostics` and `service` verbs. Each
alias maps to a Service method; JSON parameter validation remains server-side.
Raw `call METHOD` remains available for the complete current method catalogue.

Use `settings get` to obtain `revision`, then pass `--expected-revision N` and a
stable `--request-key` to `settings update`. Stale writes return
`configuration_conflict` and do not replace the saved settings. A logical retry
with a different revision is a new intent and requires a new request key.

`events watch` keeps one authenticated connection open, prints its watermark and
subsequent invalidations as JSON lines, and reports overflow as a required resync.
Use `--count N` for a bounded observation. Separate `events.subscribe` and
`events.next` raw calls across separate CLI processes do not share a subscription.

The GUI process now uses a private persistent Rust transport. It does not open
business storage or start workers. Connect a development GUI only by explicitly
providing `ORIS_SERVICE_DATA_DIR` for the fresh fixture directory. Do not point it
at the original production data as a substitute for the pending installer.
It uses paged message queries and on-demand content. Developer native GUI
acceptance is in verification/native-gui.json; installed/device acceptance remains
unfinished.

Explicit original/detail replies may exceed one frame. The Service emits ordered
`chunk` envelopes under the same JSON-RPC request ID, with `index`, `total`, total
`bytes`, `encoding: "hex"` and `data`. Each decoded chunk is at most 256 KiB;
frames stay below 1 MiB. Replies may interleave with other request IDs. The client
assembles at most 16 MiB per reply and 32 MiB across concurrent replies, validates
order/length/ID, and drops partial content after an error or disconnect.

`messages get` uses `messages.detail`; its `events_next`, `original_next` and
`revision` fields are explicit continuation controls. `messages events` and
`messages text` take JSON `id`, `offset` and `revision` parameters. Stale content
revisions require reopening the record. `call messages.get` retains the legacy
single-Job read for compatibility; the GUI does not use that full-body bridge.

`scripts/test-paged-service.py --keep-running --state /absolute/private/qa.json`
creates a synthetic 65-record fixture and leaves its Service running for GUI QA.
It disables native/source workers and never uses real mailboxes, devices or
providers. Its seeding phase stops the executor before editing the fixture SQLite
file. Terminating the fixture driver cleans up its owned process.

## Native lifecycle fixtures

`oris --data-dir ABSOLUTE service start --resources ABSOLUTE` is an explicit
launch. `service restart` first confirms release of the executor lock. `service
open` opens only the configured client bundle, and refuses the legacy executor
identity. Without `--resources`, start reads saved private launch metadata.
Development launch remains blocked for known production data paths.

`scripts/test-native-service.py` exercises a real native host, temporary HTTP
source and fixed local scripts, with speech muted and no model/device credentials.
It checks idempotency, script stdin isolation, shutdown process-group cleanup and
unknown-outcome recovery. Logs stay in its private retained fixture directory.
`--gui-app ABSOLUTE --shortcut-state ABSOLUTE` enables an optional interactive
shortcut-delivery observation window; registration alone is not delivery proof.

A write timeout or cancellation closes the transport; reconnect before querying
an uncertain operation. `operations get` includes content-free `resources` links
where implemented. Source HTTP retries after history clearing/retention return a
minimal cancelled/expired acknowledgement under the original task ID.

Operation lifecycle additions: `operations list` accepts `limit`, `before` cursor
and optional `state`. `operations get`, `operations cancel` and `operations follow`
accept `{"id":"OPERATION_ID"}` on stdin; use `--unlock-stdin` when protected.
Follow prints JSON lines and exits at succeeded/failed/cancelled/outcome_unknown.
Its final summary contains the actual state; terminal does not mean succeeded.
Cancellation is durable and idempotent: accepted work can cancel before execution;
started work may already have effects and is conservatively recorded unknown.
Use linked resource IDs to inspect it, never blindly repeat with a new request key.

## Source and rule draft revisions

Source/rule reads include `revision`. A save carries that opening revision on its
`source`, `draft` or `rule` object (or uses the matching `--expected-revision`).
Token rotation, deletion, SMS-topic updates and existing-notification edits pass
`--expected-revision N` explicitly. New mail drafts use revision zero; new rules
use an empty ID and receive a generated ID/revision. Read a fresh object before
editing. Never replace a stale draft's version silently during a metadata refresh.

A same-key/exact-parameter retry is deduplicated before the current revision is
checked, so a committed write whose response was lost stays inspectable. A new
revision represents a new intended write and needs a new request key. Stale
writes fail before credential replacement; a transaction rechecks after IO.
Source/rule revision metadata is not an authored config.toml field. A deleted
resource's durable clock remains in SQLite to prevent old drafts recreating it.

`verification/config-revisions-gui.json` records the native GUI 1 -> 2 conflict
and explicit reviewed revision-3 save against a unique private fixture. Provider secret CAS, effective Settings boot revisions and independent preview
transport are implemented in the subsequent checkpoints below. Production
installation/rollback and platform acceptance remain unfinished.

## Provider key and boot revisions

`secrets status` returns configured/origin/revision metadata only. Use that
credential revision with `secrets set`/`secrets remove` and `--request-key` plus
`--expected-revision`. Parameters remain JSON on stdin; never put a key in args.
The semantic commands return safe status metadata. Raw `call save_secret` and
`call remove_secret` retain the baseline null action value with the same revision
requirement. Empty save leaves a key unchanged; explicit removal saves a private
empty tombstone. Saved values are never fetched into the GUI.

The runtime publishes a new managed provider value after its metadata transaction
commits. A failed commit restores the file and retains the old cached value.
Fingerprints use private `revision.key`; consistent backups must preserve it and
current credential validity, and diagnostics must exclude it. External target
file edits return `configuration_file_changed`: restart the Service and reload
before deciding whether to replace that value.

Settings revisions reconcile at boot across authored file/effective override
changes. `settings clear-override` uses the current Settings revision. An ordinary
restart does not invalidate a draft. Provider key changes do not advance the
unrelated Settings revision. Mail same-reference value generations are implemented below. Windows credential
adapters and installed migration remain separate unfinished work.

## Preview frame channel

The GUI's `preview.start` reply is a private envelope: `session` contains the
baseline camera result and `capability` authorizes exactly one secondary frame
connection. Rust retains the capability and forwards only `session` to WebView.
The secondary authenticated transport calls `preview.frame` with `session_id` and
`capability`; the Service checks the original owner's live/visible/history grant
and epoch before and after capture. It has one bounded frame slot and a separate
response writer. Disconnect, hide, expiry, lock or password change revokes it.
Legacy same-connection camera methods remain available with their existing shapes.

`oris --data-dir ABSOLUTE devices preview --count 2` explicitly holds a console
preview lease and prints session/frame/summary JSON lines. It never prints the
capability. This is a camera action, requires an active authorized user session,
and may be unavailable under the development host's OS permission identity.
`python3 scripts/test-preview-cli.py` tests the real CLI against a synthetic peer;
it does not capture a camera or grant permissions. The desktop transport test in
`app/gui_client.rs` withholds a fake frame and verifies independent control traffic.

Mailbox credential values have private keyed fingerprints too. Changing a value
under the same `secret_env` reference advances its Source revision; read a fresh
Source after restart/import. Native mail remains read-only. Staged editable drafts
retain private credentials until their lifecycle cleanup is safely reconciled.

## Offline data preparation and migration

All paths below must be canonical absolute paths. `/tmp` and `/var` are aliases
on macOS: resolve them first. Stop the sole executor before an offline command.
Preparation and migration never start collectors, models, audio or scripts.

```text
oris --data-dir /absolute/existing-data service backup
oris --data-dir /absolute/existing-data service prepare
oris --data-dir /absolute/existing-data service recovery-status
oris --data-dir /absolute/new-data service migrate --legacy-data-dir /absolute/old-data
oris --data-dir /absolute/existing-data service reconcile
```

`prepare` requires an existing supported ORIS database. It takes a consistent
SQLite backup with committed WAL pages, copies private config/credentials and
fingerprint identity, checks integrity and immutable receipt/claim projections,
and records interrupted execution without replaying unknown effects. Logs,
backups, locks, SQLite transients and the control socket are excluded. Private
backup manifests contain file hashes and must not enter public diagnostics.

A ready receipt and external `control/replay-fence.json` bind a database UUID and
durable revision. Database results are acknowledged only after their durable
revision is checkpointed. An older DB, missing/corrupt fence, identity mismatch or
checkpoint failure stops execution. This protects against accidental partial
rollback; it does not defend against the same user deliberately restoring every
private file together. Never reset/adopt a fence to make an old snapshot run.

`migrate` copies a stopped unmanaged dataset only into a new directory outside
the source, with an existing parent directory owned by the current user. It never merges or overwrites a target and preserves the original
DB/config/credentials. Publication waits for the destination SQLite worker to
close. The migration receipt binds the legacy path; Service startup and offline
maintenance retain that legacy executor lock. A later `reconcile` preserves the
binding. A live legacy owner blocks the new Service before control/workers open.
Managed datasets must be upgraded in place rather than cloned into a second
executor. Fresh installation, installed app replacement and launchd migration
remain separate; production paths are still gated.

`python3 scripts/test-recovery-service.py` exercises disposable process fixtures,
including a test-only stale DB replacement and latest-data restoration. No
production restore command exists: app rollback must preserve the current DB,
credentials, fingerprint keys, cursor/receipt state and operation intents.

## Native Service package assembly

Build the dedicated embedded GUI bundle first, then rebuild Service and CLI with
`--no-default-features`. Tauri builds all executable targets and can otherwise
overwrite the headless roles with desktop-enabled binaries. `release:mac` now
uses that order in its isolated source/cache; it never installs the result.

`scripts/package-service-mac.py` assembles already-built inputs into `ORIS.app`
with the Service as primary executable, the CLI beside it and the dedicated
`.release.client` app under `Contents/Helpers`. It verifies executable role,
contract, matching version/build identity, embedded frontend and native dependency
closure/architecture before signing inner code and the outer host. Publishing
uses an exclusive rename: an existing output is never replaced. Release assembly
requires an explicit signing identity and non-development build identity.

```text
oris service package-check --package /absolute/ORIS.app
oris service package-check --package /absolute/development/ORIS.app --allow-development-package
```

Package inspection opens no business DB and executes no packaged program. It
checks canonical paths, the manifest/layout/contract, bundle identifiers, sealed
resources and nested signatures with a bounded verifier. Default inspection also requires an Apple-anchored signing chain; changing the
manifest and re-signing ad-hoc cannot manufacture production trust. Development
allowance only inspects an explicit fixture; it is not installation acceptance.
Build the disposable package inputs in this order from the worktree root (the
first command runs the normal frontend production build, but does not open UI):

```sh
pnpm exec tauri build --debug --features isolated-release --bundles app --no-sign \
  --config '{"productName":"ORISClient","identifier":"com.jaydenh.oris.release.client"}' -- -j 1
cargo build --manifest-path src-tauri/Cargo.toml --no-default-features \
  --features isolated-release --bin oris-service --bin oris -j 1
python3 scripts/test-service-package.py
```

The script assembles a disposable ad-hoc package from real debug binaries and the
embedded client. It does not launch UI, install an app, register login startup or
grant device permissions. Complete builds before process fixtures: native resource
staging during a concurrent build can temporarily invalidate a running fixture's
library path. Keep original installed release processes outside these fixtures.

## Native installation and supervised lifecycle

The native CLI now implements explicit `service install`, `rollback`,
`installation-status` and `reconcile-install`. Production installation requires
an Apple-anchored signed package, a verified Team ID, supported data/installation
contracts, the account's canonical `~/.oris` and supervision with workers enabled.
The app artifact and target must be separate. An existing app must be the exact
known ORIS host, and a replacement must retain its signing team. The installer
never elevates privileges; ordinary filesystem/GUI-session permissions apply.

Development installation additionally requires an explicit development allowance,
a private data path and a private HOME distinct from the actual account home.
Only fixtures may disable workers or supervision. Do not run these examples
against real data or `/Applications/ORIS.app` without separate authorization.

```text
oris --data-dir /absolute/fixture/home/.oris service install --package /absolute/artifact/ORIS.app --target-app /absolute/fixture/apps/ORIS.app --allow-development-package --no-workers --no-supervisor
oris --data-dir /absolute/fixture/home/.oris service installation-status
oris --data-dir /absolute/fixture/home/.oris service rollback --package /absolute/compatible/ORIS.app --target-app /absolute/fixture/apps/ORIS.app --allow-development-package --no-workers --no-supervisor
oris --data-dir /absolute/fixture/home/.oris service reconcile-install --no-start
```

Pass a private HOME to the fixture CLI process. Its existing parent directories
must be canonical and owned by the current user. The installer can initialize a
new empty dataset; an existing directory without a supported database is never
silently rebuilt. Existing legacy release data requires explicit migration first.
It stops a control-enabled owner, requires an old GUI executor to release its
locks, prepares/backups data, and holds both dataset locks plus an app lock while
publishing the cutover journal and replacing applications. Unknown effects are
never replayed. Latest DB, credentials, revision key, receipts/cursors and claims
remain in place during compatible-app rollback.

A signed `installation_contract: 1` is required in the executable roles and
package manifest. Earlier packaging prototypes lack the host's changing-binding
startup gate and cannot be installed/rolled back as compatible executors. The
control protocol and data preparation contracts remain independently versioned.

`control/deployment.json` binds one installation UUID, dataset UUID, canonical
app/home paths, build/version, Team ID and code-signing hash. The host rechecks
the binding under its executor locks before opening Core. A `changing` binding
refuses workers/control startup. The GUI remains a separate client; the primary
app's no-argument launch explicitly starts the bound Service and opens the GUI.
Installed CLI commands resolve the bound `~/.oris`; unbundled development tools
still need an explicit data directory. Ordinary queries never start the Service.

The managed LaunchAgent label includes the durable installation UUID. Its private
cached definition must match exactly; controller calls only bootstrap/kickstart
that UUID and never use `-k`, broad enumeration or diagnostic-output parsing.
Login preference files use the exact bound arguments. Disabling login removes
only that file, leaving the loaded session job and current executor running.
Explicit successful stop exits zero; crash exits are throttled/restarted. The
host requires its supervised process to be a launchd child. Service status exposes
PID/parent PID so an authenticated client can identify the actual owner.

For the old GUI's `ORIS.plist`, only the known three-key one-shot definition with
exact old executable path is removed; its bytes are privately backed up. A
changed label, argument vector, KeepAlive policy or extra launch trigger refuses
migration. The old root `oris-desktop` executable disappears in the native app
layout; an inactive old one-shot registration cannot execute it. Unrelated jobs
and reminder files are never enumerated or removed.

Application cutover uses exclusive rename and a private journal. Interrupted
staging can be copied again from the same verified artifact; an interrupted swap
finishes forward from the verified staged app. Unknown replacement files or
identities stop recovery. `reconcile-install --no-start` confirms the exact
managed UUID unloaded (including an already-unloaded retry) before leaving a
ready binding, so an automatic crash retry cannot override the stop choice.
Repeated completed reconciliation preserves newer authored settings. There is
no business-data restore command or unsafe legacy-executor rollback.

`scripts/test-installed-service.py --package /absolute/fixture/ORIS.app` exercises
private synthetic app/data/HOME fixtures and one temporary UUID in the actual
GUI launchd domain. It never opens GUI or enables source/device/audio/script
workers. It includes a signed inert old-app layout, same-code signed resource
variation for app rollback, interrupted swap, explicit stop, login disable and
crash restart checks, then removes its own job. This is separate from real signed
installation, older GUI runtime, permissions or physical device acceptance.

Latest evidence: `verification/installed-service.json` covers actual temporary
launchd ownership/PID, normal stop past its throttle interval, crash restart,
login-disable-without-stop, current-state app rollback and interrupted/no-start
recovery. `verification/installed-gui.json` records native CUA inspection of the
embedded packaged client and unchanged backend PID across client quit/reopen.
The primary executable used an explicit private HOME; no real installed app,
mailbox/reminder or physical source/device delivery was exercised. Test bundle
registration cleanup uses its exact URL and the public AppKit metadata API; it
never resets Launch Services globally or changes the real app registration.

## Legacy theme and credential boundaries

`adopt_legacy_theme` requires the Settings revision captured when the client read
its initial snapshot, like other Settings writes. The GUI forwards that revision
explicitly; a newer native cache does not rebase it. Existing GUI callers without
an explicit argument can use the native cached revision. CLI raw calls supply
`--expected-revision` and a stable `--request-key`.

Theme adoption commits the authored theme, pending marker, keyed Settings
fingerprint and durable revision together, with file rollback on a failed DB
commit. An explicit theme save (including the same value) closes the import
window. A finished import is a no-op; a stale import cannot replace an explicit
choice. Runtime publication changes only theme and retains immediate safety state.
Settings operations link to the existing `settings/singleton` resource identity.
The desktop identity/startup paths share one generated context, so development
builds no longer emit duplicate embedded Info.plist symbols.

Only a validated ready production binding with supervised workers enables the
one-pass noninteractive Keychain import at startup. Unbound/development fixtures
never enter that system-reader boundary. An attempted or interrupted pass is
recorded before a native read and never repeated by startup/status polling;
explicit retry may ask for authorization and stops at the first denial. Tests
inject readers into the same migration algorithm and never read actual keys.

Existing file/process assignments and intentional empty tombstones win even if
they arrive while a system read is pending. Empty owner-profile tombstones are
also authoritative. Removed mail sources are retired from import; newly declared
or changed references are visible as pending without an automatic retry. Invalid
legacy Hook JSON records a safe error and does not block independent noninteractive
imports. A current Hook assignment suppresses that stale migration warning.

Before workers start, imported custom references reconcile webhook authentication
and mail credential generations, then provider revision metadata. Explicit import
also reconnects affected mail sources. Failed index reconciliation blocks the old
index instead of acknowledging a credential/index mismatch. No plaintext is
stored in revision metadata or operation resources.

Deployment metadata rechecks the login-home ownership/type/canonical path on
read, including symlink rejection. The runtime installation capability is only
advertised for the implemented Mac standalone build; Windows stays unsupported.
Service `installation.bound` describes its binding, while `acceptance=unverified`
and `unverified` enumerate production/platform gates. Storage/control readiness
is not signed-host or physical device acceptance.

`python3 scripts/test-config-migration.py` checks disposable CLI/Service fixtures,
revision-required/stale theme rejection, same-key deduplication, explicit same-
value theme choice, pending-marker/revision persistence and resource linkage.
Source/device workers are disabled, and no system credential reader is called.

## Mail draft credential ownership and collection

Every saving mail probe now has a durable setup UUID and increasing source-local
sequence, registered before a private credential write. Later save intent fences
older probes even if that later write fails before publication. Only the selected
latest draft can activate; an older completion cannot replace its metadata or the
active connection. Test-only probes retain their no-persistence behavior.

The latest failed/interrupted draft retains its configuration and private
credential reference. It can be retried with an empty password using that exact
saved reference; normal blank edits still retain the active credential. No query
returns an authorization code. Owner clients can inspect and explicitly discard:

```text
oris --data-dir /absolute/fixture mail drafts
oris --data-dir /absolute/fixture mail discard-draft --request-key stable-key --params-stdin
```

Discard accepts JSON `{"id":"SETUP-UUID"}` on stdin. It removes only that setup's
selected draft, so discarding an old result cannot erase a newer draft. It does
not promise immediate cancellation of a blocking IMAP call. A running probe or
mail session keeps its credential protected until it ends; source activation is
refused after discard/supersession.

Managed credentials have durable name/variable/source ownership and a keyed value
fingerprint. Collection requires no source secret/token reference, no selected
draft, no staging/testing attempt and no live credential lease. All authenticated
IMAP session paths hold leases through logout/drop, including polling, IDLE,
manual reads, historical reads and connection tests. Read-only draft resolution
also holds a lease without adding persistent records. Untracked environment
assignments are not scanned/deleted. Existing active managed bindings can be
recognized only by their exact source/credential/variable contract; reference
mode remains externally owned.

Cleanup removes only a matching owned value. External/process changes are retained,
and an environment-file/DB failure restores the prior file and active cache.
Source deletion no longer blindly clears a shared credential by name. Cleanup
runs after setup/deletion, during startup recovery and on a bounded 60-second
maintenance pass so a released session lease is eventually collected. Each pass
checks at most 64 entries and persists a rotating cursor so protected old entries
do not starve later candidates. A cleanup
failure is reported as pending; it does not misreport a committed activation as
failed. Interrupted futures enqueue their marker on the existing DB worker.

Startup marks interrupted attempts without replaying mailbox probes, retains the
latest editable draft and collects unselected staging. Earlier source-keyed draft
markers gain setup identities so they remain inspectable/discardable. The replay
fence and offline conservation audit include these ownership/sequence identities.
Windows now compiles these same ownership/reference/lease guards against its
encrypted dataset store. Actual Windows collection, rollback and session execution
still require native runtime evidence before support is enabled.

`python3 scripts/test-mail-draft-lifecycle.py` uses only a loopback peer that closes
TLS and synthetic authorization codes. It covers query redaction, failed probe,
newer draft replacement, request-key deduplication, restart/retry and stale/current
discard. No real mailbox or user credential is used. Storage tests separately
cover concurrency, live leases, external changes and failed-commit restoration.

## Windows pipe transport implementation / current gate

`control/windows_pipe.rs` implements an interactive-logon pipe boundary. Its
protected DACL grants the current logon SID; network clients are rejected. Endpoint
names incorporate user/logon/session/dataset identity, and the first instance is
reserved exclusively. A successor is reserved before handing out a connection.
Both ends inspect the actual peer process token and reject another user/logon or
session before the ordinary owner-token protocol handshake. The client keeps
Tokio's identification-only security QoS; asynchronous handlers do not impersonate.

This follows Microsoft's [pipe security guidance](https://learn.microsoft.com/en-us/windows/win32/ipc/named-pipe-security-and-access-rights),
[client process identity API](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getnamedpipeclientprocessid)
and [server process identity API](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-getnamedpipeserverprocessid).
Default pipe descriptors are not used. This is an implementation statement;
other-user denial, remote rejection and actual runtime still need Windows evidence.

The shared CLI client and GUI multiplexer now use the same platform stream and
framing/writer. Windows connection tokens go through the shared Rust DPAPI adapter
in the explicit dataset at `control/owner.dpapi`, with a separate payload purpose/version. The first auth handshake has a separate
three-second bound, so unready peers cannot use the long business-operation
budget to hold startup/reconnect. All ordinary queries still avoid automatic start.

```sh
python3 scripts/check-windows-transport.py --output /absolute/verification.json
```

The script includes the actual transport/framing/client sources in a temporary
Windows-target Cargo harness and checks library/tests with limited concurrency.
It includes the actual Rust token/ACL/file/DPAPI modules; no declaration-only DPAPI replacement remains. It is still not a successful encryption/storage test.
The real interactive pipe roundtrip test is explicitly ignored until invoked on
Windows. Unix socket fixtures are compiled only on Unix; they are not disguised
Windows runtime checks. No production native-build stub is added to bypass SDKs.

Windows development Service/CLI lifecycle now has the source implementation described below. Native verification of that host and the shared DPAPI/config/DB path, installed supervision, legacy migration and packaging remain incomplete. Installation capability remains disabled;
Mac and cross-typecheck evidence must not be labeled Windows runtime acceptance.


## Windows private files and staged DPAPI / runtime gate

`platform/windows_security.rs` shares token/user/logon inspection and owned native
security descriptors between pipe and file adapters. `windows_files.rs` accepts
only normalized local-drive paths. It rejects network/device/alternate-stream
paths, reserved names, reparse points and files with multiple hard links. Ancestor
directory handles deny delete sharing while an operation uses that path. Existing
files must belong to the current user before applying a protected user-only DACL;
new managed directories/files receive it at creation. Profile ancestors are only
inspected, never assigned a different owner or narrowed by this adapter.

Writes use exclusive temporary creation, bounded reads, content comparison and
file flush before same-directory publication. Creation never replaces an existing
file. Replacement uses the temporary file's protected ACL rather than merging
legacy ACLs. Deletion marks the inspected file handle, not a newly resolved path.
These are source-level guarantees and require Windows execution, including sharing,
ACL denial and filesystem failure cases. They do not defend against a hostile
process that controls this same user. File comparison is not an OS-wide transaction
with arbitrary external editors; the Service's single writer and DB revision
contract must still serialize authored changes.

`windows_credentials.rs` directly calls current-user DPAPI with UI forbidden and
without machine-wide encryption or optional entropy, retaining the earlier blob
format/name mapping. The legacy Windows platform functions forward to this module;
clients need no C++ initialization to read their owner token. Queries do not create
a missing credential directory. New writes restrict only managed product/store
folders. Returned DPAPI native allocations are cleared and freed.

`stage_protected` compares the caller's expected value before mutation, retains
only ciphertext for restoration, and holds the credential writer lock through a
future caller's DB commit. `publish` releases it; rollback/drop restores only the
matching staged ciphertext and refuses externally changed content. Callers must
check durable ownership, source/draft references and live leases before collection,
and must block writes on a failed rollback. This per-name API remains separate
from the Service configuration pipeline. That pipeline now uses the shared EnvStore
transaction over one encrypted dataset document, preserving its staged-cache and
ownership/lease checks. Existing legacy name-based delete remains a legacy API,
never authorization to use it for Service collection.

Implementation references: Microsoft's [file open/sharing API](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew),
[replacement metadata and ACL semantics](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-replacefilew)
and [current-user DPAPI contract](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata).

The Windows-target harness compiles the actual modules and their test bodies.
Interactive pipe, file/ACL and DPAPI tests are explicitly ignored until run in an
isolated Windows logon. The staged-credential test uses only a temporary synthetic
LOCALAPPDATA and restores the environment even on unwind; invoke it alone with
one test thread. Cross-typecheck does not verify older C++ ciphertext in practice,
ACL protection, crash durability or any native device behavior. No Windows product
capability or installation contract is enabled by this checkpoint.


## Shared Windows configuration/DB transaction and encrypted environment

Standalone Mac and Windows builds now use the same ConfigFiles, provider/source
revision, mail generation, setup ownership, active-credential lease and guarded
collection code. Database worker failures still restore authored files before
publishing a value; a failed explicit restoration blocks further DB writes.
Settings CAS, theme adoption, notification multi-save, source-token alias rebinding
and replay-fence acknowledgement compile on Windows through these same modules.
Mac offline preparation/installation remains platform-specific.

EnvStore has one disk encoding boundary. Mac keeps its private `.env`; Windows
uses the explicit dataset's `.env.dpapi`. The Windows document is current-user
DPAPI ciphertext with a versioned inner marker. Plaintext is limited to 1 MiB and
ciphertext to 2 MiB. Empty documents keep their marker. A malformed/undecryptable
or unversioned document cannot be treated as empty or overwritten. All staged undo
records retain the exact original bytes, so Windows rollback restores ciphertext
without generating a second version. Only a successful DB commit publishes the
new active cache. Key fingerprints depend on values/origin, not randomized DPAPI
bytes. The public `env_file` origin keeps its managed-file meaning on both platforms.

Windows standalone secret reads/writes now use this dataset store, not an implicit
fallback to globally named legacy credentials. Reference mode has the same
missing-reference failure and IMAP leases as Mac. Startup does not scan APPDATA or
cwd for a plaintext environment. If `.env.dpapi` is absent and a dataset `.env`
exists, opening the store refuses it pending explicit migration; no plaintext is
imported. Asking Core to import legacy Windows credentials also fails before DB
open until the migration adapter exists. Do not mistake these gates for a finished
legacy migration, native Service host or executable Windows release.

Verification:

```sh
python3 scripts/check-windows-storage.py --core --output /absolute/verification.json
```

The checker includes the complete current headless Rust library and test bodies
under Windows configuration, including actual Core/actions/workers/control,
platform Rust adapters, configuration, DB, DPAPI and mailbox code. It rewrites only
module paths into a temporary harness. No successful native behavior stub is used.
SQLite's C/link phase and the provider TLS backend are excluded here; C++/Windows
SDK compilation/linking, GUI/Tauri, installation and runtime remain outside this
check. This does not replace the product build or native Windows acceptance.
Without `--core` the checker targets storage/mail/config modules only.

Mac-executed tests use an explicitly labeled reversible encoding fixture to check
shared ciphertext transaction mechanics; it is not DPAPI or encryption evidence.
They cover exact-byte restoration, unpublished cache visibility, corrupt document
refusal, provider deferred-commit failure, and mail collection blocked by a live
lease with rollback after a deferred-commit failure. Existing file mutation tests
now use the selected platform encoding rather than assuming every store is a
plaintext `.env`. Interactive Windows DPAPI/file/pipe tests still need real execution.


## Windows native development host and CLI lifecycle

`platform/windows_service.rs` is now the independent Windows entry point. It
constructs the same Core, scheduler/source workers and framed Server without a
Tauri/WebView runtime. `--no-workers` disables source/device polling; `--platform-ui`
allows an explicitly requested native shell fixture. A GUI path is optional and
must identify a distinct client build. An ordinary query/connect never starts the
Service. CLI action families, streams, preview leases and start/stop/restart now
use this Windows transport/lifecycle rather than an unconditional platform error.

The shared NativeHost owns tray/shortcut actions on both platforms. The Windows
main thread has a hidden top-level window, a persistent STA apartment and a real
message loop. Posted UI tasks are owned Rust closures in a 256-entry queue; OS
messages contain no pointers. Failed posts remove their task. End-session/close
signals stop the executor; task failure also requests loop exit. UI objects are
released on their creating thread. A shutdown timer observes stop even if the
normal wake fails. The existing C++ session observer remains separate for lock,
input/session/power and device signals. It now fails closed until observer
registration succeeds; this C++ edit still needs the real SDK build/runtime.

The data lock uses an exclusive, non-inherited Windows handle and retains
ancestor handles without delete sharing. It cannot be claimed twice, unlinked,
or bypassed by moving the live directory. Type/hard-link/reparse checks cover
SQLite/config paths without reading their contents. Stop drains/cancels tracked
requests/workers, stops preview/audio and closes the DB after dropping Core owners.
An unconfirmed DB close retains the lock until process exit instead of publishing
a free dataset while a writer may remain. A lost stop response is confirmed from
that owner lock; it is not by itself proof of failure or success.

Until installation/migration is implemented, explicit fresh development datasets
are the only allowed Windows startup path. Known production/legacy roots are
refused. Existing business files without a matching development ownership marker
are not adopted. The marker binds user SID, dataset UUID and canonical path and
remembers disabled-worker/native-shell flags for later start/restart. No Windows
login task or legacy startup entry is changed. This marker is not an installed
binding, backup/replay receipt or supported app migration.

Connection credentials are current-user ciphertext at `control/owner.dpapi`;
biometric profiles/tombstones are ciphertext at `identity/owner.dpapi`. Each has
its own purpose/version, distinct from the encrypted environment document. The
standalone host neither reads nor deletes globally named legacy owner profiles or
hook tokens. Codex hook bootstrap uses the explicit managed environment reference.
Legacy migration remains an explicit unfinished gate.

Development launcher metadata binds executable SHA-256, actual compiled role,
build/version, separate client identity and embedded frontend. A legacy GUI
executor cannot be accidentally selected as the new client. These unsigned
sidecars are not production signature trust and do not defend against hostile
software controlling the same user. See `scripts/windows/README.md` for the real
SDK builder and isolated runtime test commands. Neither has run on Windows here.
Legacy GUI-only installers now fail before building/registering anything, and
Windows default bundling is disabled until a complete Service installer exists.

The full Windows headless Rust/test-body checker covers this actual host, native
loop and CLI code. Reports include a Rust-source digest and reject edits during
checking. The declaration harness still omits C++ SDK/link, product SQLite/TLS
linkage and Tauri GUI. It supports an incremental target cache with one build job.
Six interactive pipe/file/DPAPI/loop/owner-lock test bodies are explicitly ignored;
compiled bodies do not prove they execute successfully. The isolated Windows
process runner covers only the declared development checks, not real GUI quit,
hotkeys, devices, notification identity, installation or session transitions.

Implementation references: Microsoft's [message-loop contract](https://learn.microsoft.com/en-us/windows/win32/winmsg/using-messages-and-message-queues),
[posted window messages](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-postmessagew)
and [file sharing/access contract](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-createfilew).


## Disk budget and compile-time optimization

Use `python3 scripts/cargo-low-disk.py build|check|test ...` (or the Cargo aliases in `src-tauri/.cargo/config.toml`: `cargo check-core`, `cargo test-core`, `cargo clippy-core`, `pnpm build:timings`). The shared policy in `scripts/build_policy.py` enforces one Cargo target directory at `src-tauri/target` and refuses to begin below 12 GiB free:

- **Healthy disk (>= 20 GiB free)**: bounded parallel compilation (`2..=6` jobs based on CPU count, overridable via `ORIS_BUILD_JOBS`), `CARGO_INCREMENTAL=1` for dev/test (release builds always force `CARGO_INCREMENTAL=0`), `line-tables-only` debug symbols for workspace crates, `debug=0` for third-party crates, and automatic `RUSTC_WRAPPER=sccache` when `sccache` is on `PATH` (opt-out via `ORIS_DISABLE_SCCACHE=1`).
- **Low disk (< 20 GiB free or `ORIS_LOW_DISK=1`)**: automatically falls back to conservative concurrency (`1..=2` jobs), `CARGO_INCREMENTAL=0`, and `debug=0`.
- **Workspace isolation**: Swift/C++/OpenCV native compilation lives in `src-tauri/crates/oris-native-sys` (using `-Onone`/`-O0` in debug and `-O`/`-O2` in release) and `scripts/bundle-native.py` caches its manifest fingerprint, so Rust business-logic edits, `desktop` feature toggles, and `ORIS_BUILD_ID` changes never recompile Swift or re-sign OpenCV dylibs.
- **CI cost control**: `.github/workflows/ci.yml` gates the 10x-cost `macos-latest` runner behind changed-path detection, caches Homebrew bottles + `sccache`, and avoids compiling duplicate feature graphs; full release packaging runs only on `v*` tags via `.github/workflows/release.yml`.

Windows checkers no longer leave a target tree in each temporary harness. They
remove the harness on exit, including failure, while saving a bounded `.log` next
to the requested verification JSON. An alternate independent target directory is
rejected. The native Windows development builder rechecks space between phases.
The frequent control/mail-draft runners remove their fresh synthetic datasets
only after confirming their owned executor stopped. An unconfirmed owner keeps its
fixture and reports the exact path; never remove a live DB or kill by loose name.
Before reusing any other package/installed-GUI fixture runner, check its process/
registration cleanup and remove regenerable copies after preserving its report.

Cache deletion does not delete source, staged/uncommitted changes, verification
reports, the external baseline archive, installed applications, real data or
credentials. A clean cache requires rebuilding before later runtime checks; old
verification reports remain historical evidence, not a fresh build result.


## Windows sealed package inspection and primary identity resources

`platform/windows_package.rs` defines a bounded Windows package inventory with
fixed Service/CLI/client roles, matching build/version/contracts and the primary
sparse-package identity. It rejects path escapes, alternate streams/reserved
names, case-colliding directory/file spellings, aliases/hard links, extra/missing
files, hash/size mismatches and changes during inspection. File/total/node/depth
bounds apply before returning a verified content result. Developer contract-0
previews require the explicit development option and cannot claim production.

`oris service package-check --package ABSOLUTE` now has a Windows implementation
which never executes candidate programs, opens business data or starts workers.
The manifest itself and all inventory members must belong to the signed catalog;
production cannot silently fall back to unsigned developer metadata. The reported
`release_payload_verified` concerns sealed content and identity only. It is not an
installation, migration, supervision, permission or native runtime acceptance.

`windows_catalog.rs` loads the system Wintrust provider from System32 and resolves
catalog/helper entry points dynamically. It checks SHA-256 membership, requires
exact-zero Authenticode success, returns the actual leaf certificate SHA-256 and
releases provider/context state on failure as well as success. Verification uses
cache-only URL retrieval and explicit chain revocation policy without trust UI,
root/certificate import or catalog registration. An unavailable/unknown trust
result fails; it does not trigger a weaker verifier or automatic cache refresh.
A release build/signing environment must prepare the normal Windows trust cache.

The sparse MSIX also needs its own trusted embedded signature with the same leaf
as the catalog. `windows_msix.rs` uses the OS Appx reader to check bounded manifest
metadata, package name/publisher/version, neutral/x64 architecture, one application,
AUMID and the primary Service executable. It never registers that package. Actual
signature/timestamp/revocation behavior, SHA-256 catalog interoperability and Appx
reader behavior still need a native Windows environment; type declarations are
not proof of the Windows trust decision.

The GUI executable manifest no longer carries the primary sparse identity. A
separate Service executable manifest retains package `JaydenH.ORIS` / application
`OrisDesktop`. The identity package now targets `oris-service.exe`. The headless
Windows build invokes the real SDK resource compiler and links the identity
resource only into the Service, without a Tauri runtime. No resource compiler or
Windows linker ran here; XML structure/Rust syntax checks are separate evidence.

`scripts/windows/assemble-service-package.py` stages a new copy of captured SDK
artifacts, rejects aliased/oversized metadata inputs, optionally signs only copied
executables with an explicitly supplied existing certificate, updates their hashes,
creates a SHA-256 catalog outside the scanned tree, timestamps/signs it and invokes
the workspace verifier before exclusive publication. It does not run a program
from the candidate, register an identity/catalog, create/import a certificate,
install or start the Service. Actual contract-0 binaries are rejected for
production before certificate access/signing. Native assembly/signing has not run
in this task; the old GUI-only installer remains disabled.

```text
python3 scripts/check-windows-package.py --output /absolute/package-contract.json
```

This small runner executes six tests against the actual portable contract module
under the shared low-disk policy and removes its harness. Trust/identity callbacks
are explicitly injected simulations for inventory/role/path/tamper tests. They are
never used by production inspection and do not count as Windows certificate or
MSIX validation. Existing full Mac-suite results are not claimed as freshly rerun
for these Windows-only changes.

Primary implementation references: [WinVerifyTrust](https://learn.microsoft.com/en-us/windows/win32/api/wintrust/nf-wintrust-winverifytrust),
[catalog membership data](https://learn.microsoft.com/en-us/windows/win32/api/wintrust/ns-wintrust-wintrust_catalog_info),
[SHA-256 catalog hashing](https://learn.microsoft.com/en-us/windows/win32/api/mscat/nf-mscat-cryptcatadmincalchashfromfilehandle2),
[provider state/revocation flags](https://learn.microsoft.com/en-us/windows/win32/api/wintrust/ns-wintrust-wintrust_data)
and [SHA-256 file catalogs](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.security/new-filecatalog).


## Shared offline recovery on managed Windows data

Windows now uses the same `recovery.rs` preparation, integrity/schema check,
immutable ledger projections, unknown-outcome recovery and external replay-fence
publication as Mac. The Windows CLI exposes `service backup`, `prepare`,
`reconcile` and `recovery-status` for explicitly owned development data. A live
owner prevents offline work. Preparation makes a WAL-aware backup first, publishes
a preparing receipt, opens/reconciles file configuration and credential references,
recovers interrupted work without replaying unknown effects, compares durable
identity/deduplication projections, checkpoints the fence and closes SQLite before
publishing ready. These commands do not run collectors, models, audio or scripts.

Windows metadata checks verify user ownership, local path/type and aliases/hard
links without changing the source ACL. Copied backup files get private ACLs and
file flushes. Unix directory fsync remains Unix-specific: this port does not
pretend that a no-op Windows directory flush proves power-loss durability. Native
Windows filesystem/crash acceptance remains required.

Core startup now validates a present preparation receipt/fence on Windows before
opening the business runtime and enables the DB worker's acknowledgement fence.
An old SQLite snapshot, changed identity or incomplete receipt therefore fails
before worker startup. This does not authorize a production data path: the existing
Windows development ownership restriction and installation contract 0 remain.

Windows legacy migration now has the explicit fenced/copy-once path below.
An old GUI may not honor the new data lock, so the selected old executable and
source fingerprint are additionally retained/checked. Native image-sharing,
credential conversion and original-version behavior remain unverified; production
activation still requires the complete installed owner/startup boundary.

The prospective Windows process runner adds preparation/receipt checks and removes
its synthetic fixture only after confirmed stop. It has not run on Windows. Mac
recovery tests and Windows declarations provide separate, bounded evidence; neither
is a native Windows cutover result.


## Windows explicit legacy copy/conversion path

Windows `service migrate` now requires three explicit old-side inputs:
`--legacy-data-dir`, `--legacy-executable` and `--legacy-credentials-dir` (the
selected credential directory may be absent). The destination must be new,
canonical/local and outside the source; current managed datasets cannot be cloned.
Known production destination paths remain refused until installed binding exists.

`windows_legacy.rs` holds an owned, non-inherited, exclusive-sharing handle on the
selected old executable, then checks existing processes resolving that exact image.
It never kills by name, runs the selected executable or edits startup entries.
This excludes a new launch of that selected image while the fence remains held;
existing mapped processes are checked separately. Actual Windows image-sharing
behavior is not accepted until native tests prove CreateProcess is rejected.
Identification/removal of the exact old registered startup owner remains installer
work; this fence does not discover every possible portable/renamed program.

The orchestrator takes the legacy data lock as well, makes a consistent private
backup, copies into its own staging marker, imports there, prepares/audits/closes
the shared DB and publishes a fresh directory without replacement. No business
worker runs. The migrated receipt binds the exact executable/hash and the old
SQLite/main-WAL fingerprint. Subsequent Service startup, backup and reconciliation
retain that executable/data exclusion and refuse changed old data rather than
silently merging it or replaying stale state. A changed executable/source needs
explicit forward reconciliation; it is not permission to restore an old snapshot.

`windows_import.rs` converts only the staging copy. Current encrypted values and
identity files win; empty assignments/tombstones suppress old reads. Missing named
provider/mail values come only from the explicitly selected old DPAPI directory.
Shared references with conflicting values fail before publication. A legacy hook
maps to the managed variable, while a hook tombstone also invalidates its old
source auth binding. Current/new values are never overwritten by a global fallback.
Biometric bytes are validated before purpose/versioned encryption. No secret is
serialized into the import report. A completed import cannot resurrect a later
removed encrypted environment, and an interrupted journal requires staging repair.
The old plaintext copies are removed only after encrypted replacements exist;
failed application attempts restore matching staged inputs and keep a preparing
marker. The original source/backup is preserved.

Mac tests exercise the actual conversion/planning code with explicitly reversible
fixture encoders; they are not DPAPI/biometric/Windows process evidence. The new
Windows migration runner uses a renamed known CLI as an inert old image, requires
a successful baseline launch, then checks live-image refusal and CreateProcess
exclusion while the new Service owns the migrated data. It uses only synthetic
DB/config, reports completion/stop/cleanup explicitly and has not run here.

This remains a development migration path with installation contract zero. Actual
Windows SDK/image/process/ACL/DPAPI/power-loss and old-version acceptance, narrow
startup replacement, signed production publication and primary identity consent
are still unfinished or unverified gates. The following checkpoint adds the
development binding/journal and supervision source path.

## Windows bound developer installation and forward recovery

`windows_binding.rs` reads private metadata without opening the business DB.
The Service then validates prepared receipt/fence under its executor/legacy locks,
and verifies its own canonical executable, resources, GUI and worker policy
against the ready binding. `launch.rs`, explicit lifecycle and autostart changes
consume this same binding; regular CLI connections never start an executor.

`windows_install.rs` makes an exclusive immutable code copy, revalidates hashes
and serializes install/reconcile with `windows-install.lock`. It keeps the data
directory and latest credentials/ledgers in place. The journal includes the exact
previous/next binding and a current data backup. Its stopped commit registers the
new task disabled, publishes launch metadata/ready binding, then finishes the
journal. Activation is an explicit subsequent step after owner locks are dropped.
Recovery permits the exact old binding only in the initial staged phase, covering
the journal-before-binding crash window without adopting a different owner.

`windows_task.rs` constructs a direct-exec Task Scheduler definition, quotes
Unicode/spaces/trailing slashes and refuses control/environment expansion.
`windows_scheduler.rs` uses COM with an interactive-token, least-privilege user
principal and protected per-user task security descriptor. Each operation verifies
the actual UUID path, identity/data marker, executable, arguments, principal,
single user logon trigger, restart count/interval, unlimited run time and absence
of battery/network/idle/wake conditions. Task definition interfaces are released
before COM apartment cleanup. New tasks start disabled, including when the saved
login preference is enabled; no-start publication cannot trigger them at logon.

Portable tests exercise binding policy, quoting/XML and exact journal recovery.
The Windows headless typecheck includes the actual installer, scheduler COM,
bindings and test bodies. No Task Scheduler operation, Windows SDK/C++/RC/link,
installed process, DPAPI, catalog trust or sparse identity registration has run
here. Contract stays zero and production installation is explicitly refused.

## Windows legacy Run value journal and transaction

`windows_startup.rs` targets only the captured old product's fixed current-user
Run value (`ORIS Desktop`, 64-bit registry view). The dependency source confirms
Tauri derives this name from `productName`, passes `current_exe` without arguments,
and auto-launch 0.5 stores the raw path plus one space. Matching permits this form
or a quoted exact path, not generic command parsing, prefixes or startup args.
REG_EXPAND_SZ, malformed/oversized/unterminated UTF-16 and embedded NUL/control/
expansion are refused. Only ASCII case variations are accepted; unsupported path
spellings fail rather than broadening ownership matching.

Production staging captures a `Snapshot` only while the selected legacy image/
data fence remains held. The installation journal persists raw type/bytes, user
SID and executable/hash before changes. `commit_stopped` validates the snapshot
against the still-held executable fence, uses KTM plus `RegOpenKeyTransactedW`
to compare/delete, and publishes ready only after a subsequent absence check.
Unsupported transactions, conflicts and changed values stop cutover. Closing an
uncommitted transaction releases it without a nontransactional fallback. An
already absent value is forward-idempotent; a newly added value is not adopted.

The optional journal field preserves compatibility with earlier developer
journals. Journal read/write bounds are both 256 KiB to include bounded raw Run
bytes; binding publication now checks its 32 KiB reader bound before writing.
Developer fixtures skip real startup inspection/mutation. This path is wired for
future production publication but remains behind the contract-0/refused-production
gate, pending primary sparse identity registration and native acceptance. No
registry or Windows transaction operation was executed on this Mac.

The old PowerShell identity helper removes the same package version before
re-registering. It is not the new production controller and has no accepted
consent-continuity result. The replacement must inspect the current user's exact
registered identity/external location, bind publisher/signer/version transitions,
and journal installation before mutation. Microsoft documents native per-user
[`AddPackageByUriAsync` with `ExternalLocationUri`](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/grant-identity-to-nonpackaged-apps)
and [`EffectiveExternalLocation`](https://learn.microsoft.com/en-us/uwp/api/windows.applicationmodel.package.effectiveexternallocation)
for this flow. Actual identity migration/rollback and notification consent remain
required evidence; no certificate import or package removal was performed.

## Windows native identity transition and actual-host gate

`windows_identity.rs` defines exact package/registration records and transition
policy. Portable tests cover before/ready state matching, lost/foreign registration
refusal, publisher/family changes, same-version relocation and explicit downgrade.
`windows_identity/native.rs` initializes/releases its own MTA WinRT apartment,
uses current-user PackageManager observations, and reads native identifiers,
signature/development/health status, registered manifest and effective external
location. Other users and generic package removal are outside its interface.

`windows_msix.rs` now shares its bounded OS manifest reader between sealed MSIX
inspection and the already registered manifest. It retains the existing new
Service primary identity checks; old manifest inspection can identify the exact
legacy GUI executable. Strings are bounded UTF-16, manifest size is checked through
the held stream, resource packages/unsupported architecture/extra apps are refused.
Registered manifest identifiers must match PackageManager identifiers before use.

Staging captures the transition under offline ownership. Existing installed code
must still pass its signed package/binding check; legacy migration additionally
requires the held executable's Authenticode signer to match the new catalog leaf.
The optional transition field preserves existing developer journal readability.
Its user/signer/new directory must match the next installed binding.

The journal adds `identity-registering`, `identity-failed`, `identity-ready` phases.
The request is preceded by a durable registering phase. Known terminal failures
remain stopped and may be explicitly reconciled. Unknown outcomes and earlier
success do not authorize an automatic second request; actual target observation
can finish without reissuing. The Windows-only retry flag is limited to explicit
`service reconcile-install`, rejected elsewhere, and still refuses foreign states.
The journal policy has a portable test for no reissue after unknown/success phases.

Deployment uses a properly escaped local file URI, signed-only AddPackageOptions,
no force shutdown, and explicit rollback-only version downgrade. It observes the
same native operation up to 120 seconds; timeout/cancel request is unknown, not
terminal success. Exact zero extended result and a fresh target registration are
required. No raw deployment error text or certificate/private-key data is logged.
All COM/WinRT interfaces are dropped before the apartment is released.

Production binding reads verify actual registration. The Service additionally
checks `Package::Current()` against the bound full identity/family/external path
before Core opens, so a registered MSIX alone cannot claim a working primary host.
Developer fixtures never invoke these production deployment/registration gates.

These are source/typecheck and portable policy results. No actual PackageManager,
identity migration, consent continuity, version downgrade, native timeout/crash,
compiled PE resource/SDK/link or installed GUI/device behavior was executed here.
Production publication stays refused with installation contract zero until the
remaining installed launch/cleanup/orchestration and acceptance work is complete.

## Windows default discovery and primary app launcher

`windows_discovery.rs` has one production per-user index, resolved through the
current user's Known Folder API rather than `LOCALAPPDATA`, `HOME` or the GUI
identifier's data path. Read-only resolution does not create an index/dataset.
The private bounded entry must match a ready binding's user/install/database,
canonical data/package and manifest/signer hashes, plus the executing role path.
`Entry`/`Transition` policy tests cover all three roles, mismatched/changing data,
foreign default refusal, idempotence and explicit offline missing-index repair.

The native `Guard` owns the exact resolved directory and user-wide install lock;
it is required for capture and publication. Production install/reconcile obtains
it before the per-dataset installation lock, preventing two independent datasets
from concurrently taking over the single primary identity/default. Development
does not touch this root. Its optional journal transition preserves old developer
journal readability. Publication installs the index before ready data ownership,
so an interrupted default never enables early explicit-data startup.

The CLI resolves this index only when data is omitted; ordinary actions still do
not start a process. Windows GUI setup uses the same resolver; an explicit installed
override verifies its actual client path. Explicit development data must already
have its owned development marker and passes the existing scope policy.

The primary Service app's no-argument path is an authenticated launcher. It calls
explicit lifecycle start, observes native session readiness through Service health,
then requests the existing GUI action once. It never opens Core itself. Host health
adds Windows-only observer/blocked booleans, without exposing input/message data.
Observation/request waits are bounded; an unknown GUI request is not retried.
Only primary no-argument failure displays a fixed MessageBox; background execution
retains its existing diagnostics without a dialog.

The Windows headless declaration harness covers actual Known Folder allocation/
cleanup, global guard, entry/journal publication, CLI and primary-launch bodies.
Tauri's Windows GUI build and actual GUI setup remain separate native gates;
headless checks do not claim the new GUI route was executed or built with Tauri.
Installation contract remains zero, production invocation stays refused and real
default/shortcut/session/crash behavior is unverified. Deliberate cleanup and
complete production orchestration are the next implementation work.

## Windows uninstall tombstone, identity removal and bounded code cleanup

`windows_uninstall.rs` models exact owner, code digest inventory and uninstall
phase policy. Portable tests cover owner replacement refusal, pending-removal
no-reissue, required backup, subset-only partial cleanup, path escape/unknown file
refusal and retained-storage overlap. `windows_uninstall/native.rs` drives the
current-user/task/metadata sequence while holding global/dataset installation and
offline executor/legacy guards. It takes a latest snapshot after confirmed stop.

Binding phases now include `removing` and `uninstalled`. Operational load still
requires ready; metadata read can describe inactive ownership after code is gone.
Only explicit install uses `preflight_for_install` to reuse an uninstalled prepared
dataset. Signer continuity and database/fence validation still apply. The prior
inactive owner is not treated as a still-registered primary identity during
reinstall. Ordinary clients/executors cannot revive it from the old dev marker.

Windows lifecycle start shares the dataset installation lock. Install/reconcile
drop their guards after publication before calling start, avoiding recursive lock
failure. Normal stop bypasses package hash/OS identity checks while retaining user/
path, owner authentication and actual owner-lock confirmation. No process-name
termination or forced task stop is introduced.

The identity module adds an exact `Removal` record. Registration and removal share
one bounded WinRT operation observer using the already transitive pinned
`windows-future` type. It accepts exact-zero terminal success plus actual state,
keeps timeout/cancel/lost-result outcomes unknown, and never retries them without
explicit intent. Current-user RemovePackageAsync receives the exact recorded
full name; no all-user option, generic identity sweep or certificate import exists.

Retained paths are checked against code and OS package-data storage before removal.
`legacy_credentials_dir` is optional in the shared receipt, omitted on unchanged
Mac receipts, preserved during preparation and recorded by explicit Windows copy
migration. Old production legacy receipts missing this provenance fail before
identity removal. System package state can be removed by OS uninstall; retained
business data/profile/credentials/ledgers/backup are outside its namespace.

Code cleanup uses an immutable private digest plan from the selected completed
uninstall or recorded retired owner. Plans are persisted before deletion to resume
after partial progress. Native helpers open exact owned files with delete access,
hold no-reparse ancestor handles, verify length/digest and delete via the held
handle. All existing primary executables are exclusively fenced and process-image
checked first; preservation fences cannot delete legacy executables. No unknown
file or nonempty directory is recursively removed. A current/default/registered
package or the running cleanup CLI is never its own deletion target.

Completed removal reconciliation rechecks data/task/default/identity absence and
refuses reactivated/foreign ownership rather than trusting a phase string alone.
The native development runner covers task install/no-start/uninstall, unknown-file/
self-delete refusal, exact cleanup, retained-data reinstall and task cleanup.
It uses only a fresh synthetic fixture, sealed contract-0 package and workers
disabled; it has syntax validation only. Windows SDK/link/filesystem/deployment/
GUI/consent/crash behavior remains unverified, and production stays disabled.

## Windows shared production data and publication orchestration

`windows_preparation.rs` adds a purpose-specific offline marker separate from
development ownership. Fresh data uses DB/ConfigFiles/EnvStore directly, closes
the actor, then uses shared recovery/conservation/fence preparation and closes
again. Legacy conversion reuses `windows_migrate` with a production marker and
exclusive destination publication. It retains the exact original executable/data/
credential paths and hashes. Existing managed data cannot be silently cloned.
The marker's user/canonical directory/signer/database must agree before install.

Shared Windows offline preparation recognizes this marker while operational
preflight refuses it. An inactive binding is reused only by explicit install.
Fresh initialization failures retain and identify the private stage. Legacy copy
cleanup runs only when closure is confirmed; a failed preparation actor is not
deleted underneath. No business worker or Core is constructed during seeding.

`windows_publication.rs` models package/mode/schema policy and immutable outer
intent. Runtime contract zero cannot claim production even with developer flags.
The native installer now uses actual requested mode/worker policy, supports
first fresh/explicit legacy preparation, and copies signed code through the same
pipeline as developer fixtures. Paths are canonicalized before side effects.
Actual roles still report Windows installation contract zero; source completion
of this pipeline is not native acceptance and does not enable production.

The publication journal precedes code copy. Normal host/client activation reads
and rejects a pending intent. Offline installer recovery bypasses that operational
barrier only under installation/owner guards. It checks exact source/target/hash/
signer/build/database/worker/rollback identity, adopts only the already verified
target after a lost copy result, and stages a binding only when no competing
binding intent exists. Existing matching native identity journals retain their
unknown-outcome/no-auto-reissue semantics. Ready publication precedes activation.

The developer runner adds real metadata fault injection at the binding-ready/
outer-not-ready window and expects the same task UUID on reconciliation. It now
declares 21 checks and remains unexecuted. The ignored native preparation primitive
test uses a non-trust fixture signer only; it cannot prove signed install trust.
Portable tests cover preparation scope/readiness, current runtime/mode/schema
policy, immutable retry identity and path overlap; native bodies are typechecked.
Windows Tauri/SDK/link/identity/consent/crash and user entry-point integration remain
separate requirements. No protocol/acceptance force flag was introduced.

## Windows launcher link snapshots and shared-directory safety

`windows_shortcuts.rs` binds launcher slots/specification to user/install/database/
manifest identity. Native capture records only supported product paths belonging
to the selected legacy executable or previous Service marker, creates the mandatory
Programs entry when absent, and preserves the existing Desktop preference. New
targets are the primary Service with no arguments and verified working directory.
The data binding stores optional shortcut plans for developer-journal compatibility;
production requires that plan before any external commit and publishes it before
ready. Uninstall removes only exact still-owned semantic targets.

The native adapter serializes through ShellLink/IPersistStream memory streams,
reads bounded metadata without Resolve, validates local PIDL/path agreement and
refuses advertised, elevated, shim, expansion and UNC policies. Matching next
semantics tolerate normal Shell serialization changes during idempotent recovery;
changed captured previous bytes are not silently adopted. Portable tests cover
exact launcher identity, no extra arguments, interrupted publication and foreign/
missing previous state refusal. The ignored native roundtrip test writes only a
private temporary folder and has not run here.

`windows_files` adds owned shared-metadata operations with no ancestor ACL rewrite.
They retain no-reparse parent handles, preserve inherited ACLs, hold exclusive
file identity while comparing/writing/deleting, and attempt same-handle old-byte
restoration on failure. A failed restoration remains an explicit journal repair,
not successful publication. No broad shortcut enumeration or user-folder cleanup
is introduced. Launcher journal size uses one shared 4 MiB bound.

The legacy helper's future source unregistration is narrowed by version/external
location/legacy manifest role and current-user native package selection; Register
and independent-Service folders are refused. This Mac has no PowerShell parser,
so it has source review only. Existing deployed helper copies and ARP entries are
not patched by this change. The pinned Tauri template confirms Programs/Desktop
paths and the product-name uninstall key; finish exact old-install handoff rather
than relying on the new helper source as evidence about a deployed version.

## Windows uninstall registry owner and deployed guard transaction

`windows_programs.rs` models bounded known registry values and compares immutable
before/next state. Native code only addresses the fixed HKCU product key in the
64-bit view; it does not enumerate product uninstall entries or touch HKLM. The
legacy proof includes root/main binary/uninstall path and publisher plus held
image signer; previous managed state must match its exact metadata. Subkeys and
unknown metadata are refused. KTM transacts the complete value replacement or
exact key deletion, with no nontransactional fallback.

The entry points to a primary no-argument-data uninstall mode, not the old NSIS
uninstaller. A private hash-verified CLI/DLL helper runs outside the installed code
directory, waits on the exact launcher process/image, then uses existing uninstall
and code-cleanup controllers. Fixed confirmation/result/retry UI keeps raw internal
errors in private diagnostics. Code cleanup cancellation reports pending rather
than complete file removal. The private helper cache remains for recovery.

`windows_legacy_helper.rs` captures exact old script bytes and current guard bytes,
pins the normalized old template hash, or uses a prior same-dataset/image approval.
It refuses arbitrary scripts despite matching filenames. A captured old uninstaller
image is checked/fenced and held through offline commit; it is never invoked.
The guard and exact uninstall entry publish before native primary identity change.
The private approval record permits later exact known guard upgrades without
silently trusting a modified script. Raw journal snapshots permit forward repair.

This does not prove exclusion of an NSIS temporary self-copy or a PowerShell script
already loaded before fencing. Those races, legitimate old-source deletion after
handoff, Windows user UI, helper lifecycle/cache cleanup and signed distribution
must be reviewed/executed before enabling production. No native acceptance or
already installed artifact update occurred here.

Copied-file sync now uses a write-capable Windows handle, including shared recovery
backup and native package/migration/helper paths. Unix behavior remains unchanged.
Microsoft documents this requirement in
[FlushFileBuffers](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-flushfilebuffers).
The actual Windows flush/share behavior still needs the native preparation and
installed runners; a Rust source check cannot prove it.

References: [pinned Tauri 2.11.5 NSIS template](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.11.5/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi),
[Microsoft Shell Links](https://learn.microsoft.com/en-us/windows/win32/shell/links).


## Signed optimized candidate regression

The test runners can inspect a separately built package without replacing the
real app. For Apple Development signed input, pass the same existing certificate
identity so the inert predecessor and resource variant retain the signing team:

```sh
python3 scripts/test-installed-service.py --package /absolute/ORIS.app \
  --signing-identity EXISTING_CERTIFICATE_HASH
python3 scripts/test-native-service.py --package /absolute/ORIS.app
```

The native runner uses a private HOME and synthetic dataset. It seeds unique test
shortcuts offline before native workers start, keeps playback muted, disables
camera/notification collection, and uses only a loopback webhook and fixed test
scripts. No physical shortcut chord is sent unless explicitly using the separate
interactive shortcut mode. A null delivery check means it was not exercised.
These checks do not accept real sources, devices, permissions or installed-user
migration. See HANDOFF.md for the current candidate and actual evidence.
