# Installation and identity contract

For the reviewable macOS command sequence and stop conditions, see
[MAC_CUTOVER.md](MAC_CUTOVER.md). This contract does not authorize real-user cutover.

## macOS layout decision

The primary installed `ORIS.app` becomes the native user-session Service host.
Retain `com.jaydenh.oris.release` for that primary app, keeping the existing app
path, source HTTP port/configuration and credential service names. The GUI lives
at `ORIS.app/Contents/Helpers/ORISClient.app` under the distinct
`com.jaydenh.oris.release.client` identifier. The CLI is
`ORIS.app/Contents/MacOS/oris`; the primary executable is `oris-service`.

This preserves the installed host identity as far as the OS permits. It does not
prove FDA, accessibility, camera, Keychain, signing or notification permissions
will transfer: validate those against the final signed host, not a QA bundle.

The Service owns `~/.oris` and all business state. Client processes read only
private connection metadata and call its control interface. Provider environment
comes from the explicit Service configuration, never from a launching CLI.
Resources and the client app path are resolved from the installed app layout,
never by scanning cwd. Development entry points continue requiring explicit
absolute paths and cannot enable production execution without the migration gate.

User opening the primary app is an explicit request to start the Service and show
the GUI. Login/supervisor launch uses `--background` and does not show a window.
On macOS, closing the window hides the client and keeps background work running.
Command+Q and the application menu's Quit action stop the bound Service through
the authenticated lifecycle interface, then exit the client. A failed stop keeps
the client open with a retryable error. Reopening a hidden window restores it.
The Service tray also has a **Stop background** action.
CLI `service start/restart` is explicit; status/list/GUI reconnect cannot
start an explicitly stopped Service. When the CLI spawns the Service directly,
it forwards supported ORIS environment overrides to that process. LaunchAgent and
Windows Task Scheduler starts use the supervisor's environment; a temporary
shell override on the CLI does not reach those jobs.

## Supervisor

Use one per-user LaunchAgent, with the complete immutable ProgramArguments and
private bounded log paths. RunAtLoad implements login startup. KeepAlive is
restricted to unsuccessful exit; a normal explicit stop exits zero and must not
immediately relaunch. Startup throttling prevents a crash loop.

Enabling/disabling the login preference changes the specific ORIS agent only;
disabling login startup must not kill the currently running executor. Installation
must identify and remove the exact previous GUI login item before enabling the
new one. Never enumerate-and-delete unrelated ORIS integrations, scheduled
deliveries or reminder automations by loose name matching.

## Cutover and recovery gates

Before any worker starts, take the sole-executor lock and validate the installed
launch configuration, private paths, supported schema and migration marker.
Refuse aliases/symlinks or missing durable state that could create a second
executor or silently rebuild a receipt/claim database. Stop old supervision and
the old executor before publishing the new host.

Use SQLite's consistent backup API with committed WAL state, plus configuration
and credential metadata. Keep current valid credentials and latest business
state during rollback reconciliation; do not restore a stale snapshot and run.
Reconcile the mail/SMS/notification cursors, HTTP receipts, briefing memberships,
playback records and accepted/unknown automation intents listed in PLAN.md.
Unsafe conversion keeps execution stopped with both datasets and diagnostics.

## Windows

Keep a per-user interactive-session native host with the existing notification
package identity. The GUI is a separate client executable. Use current-user ACLs
for the named pipe and connection metadata, and a single executor lock. Adapt
the DPAPI storage contract rather than exporting credentials to clients. Standalone
configuration now uses a dataset-scoped encrypted `.env.dpapi` document through the
shared revision/ownership/lease transaction path. A legacy dataset `.env` is refused
when no encrypted store exists; global legacy values are not imported implicitly.
Windows cutover must implement explicit migration and native validation before
installation is enabled.
The packaging and supervisor implementation must preserve notification identity
and replace only the old GUI startup registration. SMS remains unsupported.

## Current boundary — 2026-10-23

Native package assembly, signed inspection, WAL-aware backup/preparation,
replay-fence startup, migration, installed supervision and compatible rollback
have private fixture evidence. Real authorized installation of `mac-jVGCQm` is
complete at `/Applications/ORIS.app`; the genuine historical GUI was stopped and
preserved. All original complete job documents/source identities and credential,
security and owner files were conserved at cutover. Both current and standard
legacy executor guards are held by the real Service. See HANDOFF.md for retained
backup/previous-app locations and verification/mac-real-acceptance.json.

Actual permissions, installed GUI loading/Quit/Finder reopen, explicit stop and
reconnect behavior, and audible playback passed. A genuine lock/unlock transition
was observed. The same Service survived the user's sleep/wake operation, but OS
power telemetry did not establish a full system sleep/wake pair; that gate stays
open. New real source events, optional physical shortcuts, actual login behavior
and public Developer ID/notarization remain unverified. Existing source-token
health/job reads passed against the installed source HTTP listener without adding
messages or changing tokens/schedules.

Windows source implementation has no native runtime evidence. Production remains
refused at runtime contract `0`; Jayden H deferred native Windows testing until an
environment is available. Data preparation is not installed-package readiness.

## Data preparation implementation

`service prepare` and `service reconcile` require an existing supported database
and no executor. They take a private consistent backup before schema/recovery
work, preserve existing receipt/claim/cursor identities, and mark started unknown
effects without replay. `service migrate --legacy-data-dir` publishes a prepared
copy only at a new canonical target. The original dataset remains preserved.
New Service starts retain both current and recorded legacy executor locks.

The preparation receipt `control/installation.json` has phase `preparing` or
`ready`, database UUID, contract, backup location and optional legacy lock path.
It does not assert that an app, launchd job, permissions or login item is installed.
`control/replay-fence.json` advances before acknowledged durable DB results. A
partial DB rollback cannot start against a newer fence. Keep current valid
credentials, the private fingerprint key and all current business state during
app rollback. Missing/corrupt fences require forward repair with execution stopped;
no automatic reset or old-snapshot restore is provided.

## Package implementation

The build-time assembler seals `Contents/Resources/service-package.json` with the
outer app signature. It records the fixed layout, role contract, build/version,
client identifier and supported DB schemas. Matching embedded-client and headless
Service/CLI identities are checked before signing; native libraries must resolve
inside each bundle or to system libraries and share the executable architecture.
An exclusive final rename never replaces an existing package output.

`service package-check --package` validates this signed contract without touching
business storage or running packaged programs. Explicit development inspection
can accept an ad-hoc fixture; default inspection rejects development packages.
Default production inspection requires an Apple-anchored certificate chain;
explicit ad-hoc fixture inspection cannot claim production trust by changing a
manifest flag. Installed signer/team continuity remains an installer gate.
Code signing verification is not notarization, Gatekeeper or permission-transfer
acceptance. The current local build is Apple Development signed and installed; Developer ID/notarization and public distribution are not accepted.

## Native installer implementation checkpoint

The native installer and installation journal have passed isolated process
verification; see verification/installed-service.json and installed-gui.json. `service install`/`rollback` use a separate
validated artifact and explicit target, retain the exact prior app as an artifact,
and keep latest business data in place. `service reconcile-install` resumes
verified staging/app publication forward. A preparation receipt alone cannot
activate a package; the ready deployment binding also records installation UUID,
package path, signer team and code hash. The host validates it under both locks.

Supervision uses `com.jaydenh.oris.release.service.<installation UUID>` so a
registered job cannot be confused with another installation or a loosely named
ORIS integration. The cached definition is immutable outside offline cutover;
startup uses bootstrap and non-killing kickstart. Login file removal does not
bootout the active owner. Cutover unloads only the bound UUID, and no-start
recovery confirms it unloaded before enabling a ready binding. No diagnostic
launchctl output format is parsed as a production API.

The package's signed installation contract is separate from its control/data
contracts. Compatible app rollback requires this startup/recovery contract;
previous packaging prototypes and GUI executors are refused as rollback targets.
Real local app/data migration and current same-team signing, permissions, GUI
and audio have evidence in HANDOFF.md. Developer ID/notarization, remaining real
source/session acceptance and compatible rollback on real data remain separate
gates. Windows production installation remains gated;
the later Windows development-binding section describes its current boundary.

The packaged client was opened through the Service API using the synthetic
installation, displayed both migrated/latest queue records from embedded assets,
quit without changing the backend PID, and reopened through the primary executable
with an explicit private HOME. This does not verify Finder launch against the real
installed identity or production device permissions. Both client and owned job
were stopped; temporary app registration cleanup was checked through AppKit.


Legacy startup import is now derived from the validated binding: ready production,
supervised workers only. Development/unbound datasets do not read system
credentials. Import is noninteractive once, with durable pending markers and
explicit-only retry after denial/interruption. Current credentials/tombstones win;
auth/reference generations reconcile before workers. Tests use injected readers,
so actual Keychain authorization and signed-host compatibility remain unverified.
Login-home metadata is revalidated at read time, including aliases/ownership.


## Windows development boundary after native host implementation

The source now includes a headless native session Service, single-owner dataset
lock, shared config/DB/credential path and explicit CLI lifecycle. Only fresh
explicit development data or its own canonical user/UUID marker is accepted;
known production paths and unmarked existing business data are refused. Developer
start/restart preserves disabled-worker/shell choices and queries never autostart.
This has Rust typecheck evidence, not a native Windows SDK/build/runtime result.

`build-service-dev.py` produces three role-verified executables with matching
build IDs and hashes, GUI assets, native DLLs/models/licenses in a new directory.
It does not install/register/start them. `test-windows-service.py` is the separate
interactive Windows development process check and has not run here. Runtime-role
sidecars are unsigned developer metadata, not certificate continuity, package
identity or a supported production installation contract.

The prior GUI-only Windows installer flow is disabled before certificate/build/
registration work. Windows default Tauri bundling is also disabled. The replacement
must still deliver signed host/client layout, notification package identity, narrow
per-user supervision/legacy startup replacement, explicit credential/identity/data
migration, replay-safe upgrades/rollback and native acceptance. Installation
capability remains zero; no Windows production cutover is authorized or complete.


## Windows package contract before installed activation

Read-only Windows `service package-check` now validates sealed inventory, runtime
role/build lineage and primary identity. A signed catalog covers the manifest and
all files; the sparse MSIX's embedded signature must match that catalog signer.
Unsigned contract-0 previews require explicit developer inspection and do not
become production packages. The existing build still reports Windows installation
contract 0; production assembly refuses it before signing.

The primary sparse package identity now points to the Service executable, with
its resource linked only into headless Service builds. The GUI keeps a separate
manifest/identifier. Actual resource compiler/link, catalog trust, MSIX registration
and consent continuity remain unverified Windows gates. The package inspection
result is not a ready data receipt or installed-owner binding.

The per-user development binding/journal, narrow task supervision and explicit
legacy copy/conversion now exist. Production identity/startup replacement and
native acceptance are still required before enabling production execution. No installed
application, certificate trust or startup registration was changed by this work.


## Windows preparation before installed activation

Managed Windows development datasets can now use the shared offline backup/
prepare/reconcile/status path and startup replay-fence validation. A ready receipt
requires ledger conservation and closed DB handles before publication. This is a
data-preparation gate, not a ready installed binding or an old-GUI migration.
Explicit Windows legacy copy/conversion uses the selected image/data fence;
production startup replacement remains gated. Native backup/ACL/
filesystem failure and power-loss behavior still require Windows evidence.

## Windows development installed binding (native execution pending)

The Windows CLI now supports developer-only `service install`, `rollback`,
`reconcile-install` and `installation-status`. All require an explicit absolute
`--data-dir`; no Windows default-data/no-argument installed launch exists yet.
The dataset must already have a ready preparation receipt. Installation requires
`--allow-development-package --no-workers`, a verified development `--package`
and a new `--target-app` directory. `--no-supervisor` is refused. `--no-start`
publishes a ready binding with its exact UUID task disabled; it starts no worker.
These commands have typecheck evidence only and have not been executed on Windows.

The installer serializes cutover separately from the executor lock, requests a
normal RPC stop, copies into a new immutable package directory, rechecks inventory,
takes a current private data snapshot and writes an installation journal before
publishing changing ownership. The binding records user SID, data/database UUID,
package/build/signer hashes, worker policy and an installation UUID. Neither a
preparation receipt nor an unsigned role sidecar can claim production ownership.

Supervision uses only `ORIS-Service-<installation UUID>` through native Task
Scheduler COM. It validates the actual principal, direct executable/arguments,
single user logon trigger, dataset marker and restart policy before modification.
It uses the current interactive user's token at least privilege, with no password
or shell. Registration starts disabled. Login preference is separate from task
activation; explicit `service start` enables/runs the verified task after all
offline owner locks have been released. No process-name kill or global task
enumeration is used. Normal stop remains RPC plus confirmed executor-lock release.

`reconcile-install --no-start` resumes forward using the immutable journal. It
accepts only the exact recorded previous owner if a crash occurred before changing
binding publication, or the exact staged/ready next owner afterwards. Other owner
fields or a changed package are refused. `rollback` selects a compatible old
package into another new directory and retains the latest business DB/credentials;
it does not restore a database snapshot. Prior tasks remain disabled, and old
package directories remain retained. Failed pre-binding copies can leave a new
unreferenced package artifact; cleanup/uninstall is not yet a supported command.

Production invocation is refused before stopping or copying. Windows installation
contract remains **0**. Primary sparse identity registration, native accepted old
startup replacement, signed production publication, no-argument/default-directory
launch and native accepted upgrade/rollback remain unfinished. Real Windows SDK/
RC/link, scheduler normalization/restart/logon, image/DPAPI/ACL/identity/consent,
GUI independence and physical device/session acceptance remain unverified.

## Windows exact old Run value control (production gate still closed)

The captured old Tauri/auto-launch implementation writes current-user
`Software\Microsoft\Windows\CurrentVersion\Run`, value `ORIS Desktop`, containing
only its executable path and a trailing space. The new `windows_startup.rs`
controller supports exactly this old product entry, optionally with a quoted
exact path. It refuses arguments, shell fragments, expansion, wrong types,
malformed UTF-16, unterminated data and other executables. It does not enumerate
other startup locations or remove Task Manager's `StartupApproved` overrides.
Other historical startup mechanisms require explicit support before migration.

Future production staging captures the raw value's type/bytes and current user/
held legacy executable/hash in the private installation journal before any
startup mutation. Commit retains that exact image/data fence and uses a bounded
native registry transaction to compare and remove only the captured value. A
different current value is refused; an already absent value is accepted as a
possible earlier successful commit. When no legacy image was selected, an
existing old ORIS Run value prevents adoption rather than being deleted. Ready
publication requires a further absence check. A failed step keeps forward
recovery metadata and never restores an old GUI startup automatically.

The transaction uses [`RegOpenKeyTransactedW`](https://learn.microsoft.com/en-us/windows/win32/api/winreg/nf-winreg-regopenkeytransactedw)
and [`CommitTransaction`](https://learn.microsoft.com/en-us/windows/win32/api/ktmw32/nf-ktmw32-committransaction),
with a five-second transaction timeout and no nontransactional deletion fallback.
Microsoft documents that conflicting nontransactional key operations roll back
the transaction. Actual conflict/crash/logon behavior still requires Windows
acceptance. Portable tests cover parsing and exact-value recovery decisions only.
Development installation never reads or changes these real startup entries;
production invocation remains refused before this source path can be activated.

## Windows journaled sparse identity registration (native execution pending)

The new native identity controller is `windows_identity.rs` and its `native.rs`
adapter. It replaces the remove-before-register strategy for the future production
installer; the old PowerShell helper remains historical, not the new installer.
Production invocation is still refused and installation contract remains **0**.
Default launch/cleanup, complete signed orchestration and native acceptance remain
unfinished. No identity deployment or certificate-store operation was run here.

Staging reads this product's registration for the current user and compares native
package identifiers, a bounded OS-read Appx manifest, health/signature state and
effective external location. It refuses multiple product identities, development/
unsigned registrations, other publishers, changed families and unselected owners.
The selected old installed package must still match its binding/catalog/signer;
an initial legacy executable must match the registered external executable and
its trusted Authenticode leaf must equal the target catalog signer. Certificate
rotation or a different legacy publisher requires a separate explicit migration.

The private journal records exact before/next identity, external directory, user,
signer and rollback intent before deployment. Equal versions with different
directories/executables are refused rather than uninstalled and re-registered.
Use a distinct signed identity version for a distinct target. A lower identity
version is accepted only by the explicit compatible `service rollback` path;
current business data/credentials/ledgers stay in place.

Commit uses native current-user `AddPackageByUriAsync` with a local escaped file
URI and verified external directory. Unsigned deployment and forced app shutdown
are disabled. The explicit rollback intent controls
[`ForceUpdateFromAnyVersion`](https://learn.microsoft.com/en-us/uwp/api/windows.management.deployment.addpackageoptions.forceupdatefromanyversion).
Registration/upgrade never removes an identity package; exact journaled uninstall
is described below. No certificate import or other-user action is provided. Registration success requires exact zero extended
result and a fresh observation of the exact target identity/directory.

The `identity-registering` phase is durable before the native request. Observation
is bounded at 120 seconds; a timeout requests cancellation but retains unknown
outcome, never a ready owner. `reconcile-install` first observes the real identity:
an exact ready target can finish; an unknown earlier request or a previously
successful target now reverted to the old identity cannot be reissued by default.
After native completion has independently been checked, an explicit
`--retry-identity-registration` permits another request for that same verified
target. A known terminal failure records `identity-failed` and is retryable by
explicit reconciliation. Other identity states are refused even with the flag.

Ready production metadata also rechecks current registration; before opening Core,
the Service requires its actual process package identity/family/external directory
to match the bound package. A successful registration alone does not prove the
executable received identity or retained notification consent. Those, rollback/
upgrade consent, timeout/crash recovery, ACL/signing and actual SDK/link remain
required Windows acceptance gates. Developer fixtures bypass real identity reads/
deployment, and there is no auto-retry from a normal client query.

## Windows installed default and primary launch (native execution pending)

Future production commit now publishes a per-user default index under the
system-resolved LocalAppData `ORISService\installation\default.json`. The path
comes from [`SHGetKnownFolderPath`](https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shgetknownfolderpath)
for the current user, without an environment-variable default or legacy directory
search. Reparse/foreign-owner/non-local paths remain refused by the private file
policy. No missing folder/index is created by default lookup. Developer installs
never inspect or publish this user-wide default and retain explicit `--data-dir`.

The index records the current user, installation/database UUIDs, data/package
directories and manifest/signer fingerprints. Default resolution checks the ready
data binding, real registered identity, verified package and exact executing role
path (`oris-service.exe`, `oris.exe`, `oris-desktop.exe`). Stale packages and
changing/mismatched owners are refused; no profile/data is automatically adopted.
CLI queries resolve metadata and connect only. The GUI's default launch resolves
the same index and connects only; an explicit installed data override must still
name that package's actual GUI, and an explicit developer connection needs an
already owned development dataset.

An explicit no-argument primary Service app launch resolves its installed owner,
starts or connects through its exact task, waits for the Service's session observer
to become active, checks the session is not blocked, then requests `service.open_gui`
once through the existing authenticated interface. The launcher does not open the
business DB or directly rely on its own uninitialized session observer. A lost GUI
request result remains unknown and is not automatically repeated. A primary launch
failure displays a fixed diagnostic; background task failures never open that dialog.

Future production install/reconcile holds a user-wide index guard before its data
installation lock, serializing identity/default publication across datasets. The
guard retains the exact resolved directory and is required by staging/publication.
The journal records before/next index identity. Only the recorded old/new index or
a missing index can be reconciled under offline ownership and verified identity;
an unrelated default is never overwritten. The index is published while data is
still changing, then the ready data binding is published last. A crash between
them leaves an index that all default/explicit start paths refuse until recovery.

Source and portable policy tests cover identity/role matching, stale/changing
states, foreign-owner refusal and idempotent/missing-index recovery. Actual known
folder/ACL, task/primary shortcut launch, GUI routing, dialog, session readiness,
crash and user-wide lock behavior have not been run on Windows. Production remains
refused with contract **0**; cleanup and complete production orchestration remain
implementation work. This section supersedes earlier statements that Windows
default/no-argument launch source is entirely absent.

## Windows preserved-data uninstall and explicit code cleanup

Windows CLI source now provides `service uninstall`, `reconcile-uninstall` and
`cleanup-package --package ABSOLUTE`. Use explicit `--data-dir` during recovery,
after the default index has been removed, or from a separate installer CLI.
Production remains gated by contract **0**; these paths have source/policy checks,
not Windows native acceptance. Developer installed fixtures can exercise the task/
metadata/code path without real identity/default/trust changes.

Uninstall journals the exact ready binding, native identity and bounded code file
digests, disables only its verified UUID task, requests normal authenticated stop,
and requires the actual owner lock. It retains the legacy image/data fence, checks
the database identity and takes a current WAL-aware snapshot before changing
ownership. The backup manifest/database must exist before removal proceeds.
The exact stopped task is deleted; production identity removal targets only the
journaled package full name for the current user. A different registered owner
is refused. Unknown removal outcome remains pending and is not automatically
reissued. After native completion has been independently checked, explicit
`--retry-identity-removal` is accepted only by `service reconcile-uninstall`.

Microsoft limits [`PreserveApplicationData`](https://learn.microsoft.com/en-us/uwp/api/windows.management.deployment.removaloptions)
to development-mode deployment. The new signed uninstall does not use that flag
or all-user removal. Before invoking current-user removal it refuses overlap
between retained data/backup/legacy data/credentials/executable paths and the
system LocalAppData `Packages` tree. Legacy credential-directory provenance is now
retained in Windows migration receipts; missing provenance on a legacy production
dataset requires reconciliation before identity removal. Package-owned OS state
is not promised to survive uninstall; business data/credentials remain outside it.

After native removal, only the exact default index and matching launch metadata
are removed. A retained binding in phase `uninstalled` blocks ordinary startup
and GUI connection, including development-marker fallback. It remains readable
after code removal. Explicit `service install --package ... --target-app NEW`
can reinstall that same prepared data, retaining database identity, current
credentials, revisions and ledgers. It does not restore a snapshot or legacy GUI
startup. An interrupted install/removal is not silently adopted by another owner.

Code deletion is deliberate and separate. Run `service cleanup-package` from a
CLI outside the selected code directory, with the selected executor stopped.
The target must be the completed uninstall package or the installation journal's
exact retired package. A persistent cleanup proof permits resuming partially
deleted code. Current/default/registered packages, live executable images,
foreign owners, changed digests/types/aliases and unknown files are refused.
All expected executable images are fenced and checked before any code deletion;
other files are size/hash checked and deleted through their opened handles.
Only captured files and their now-empty directories are removed, never a recursive
directory sweep. Busy/unknown contents leave cleanup pending and data untouched.
The old legacy executable and its data/credentials/backups are protected as well.

Windows start now takes the same dataset installation lock, closing the stop-to-
offline-uninstall race. Installation releases its guards after ready publication
and before activation. Explicit stop uses authenticated ownership metadata and
the real owner lock, so changed package content or lost registration does not
prevent normal shutdown. Native sharing/task/stop/crash and OS data behavior still
require actual Windows evidence. The new native development runner in
`scripts/test-windows-installed-dev.py` declares 18 checks and has not run here.

## Windows production preparation and resumable publication source

The install controller now routes both developer and production modes through the
same package-copy/binding/commit path. Production is still rejected because the
actual Windows runtime reports installation contract **0**. No override flag or
fabricated acceptance bypass was added. A verified signed contract-1 package,
supported actual runtime, current schema support and enabled supervised workers
are required before production preparation can begin. Code wiring does not prove
a supported native installation or release.

For first production use, select a new absolute data directory with an existing
owned parent, outside code and OS package storage. With no legacy inputs the
controller initializes schema/config/managed environment through the shared DB
actor, confirms closure, runs normal backup/conservation/recovery/fence preparation
and closes again. It creates a private `windows-preparation.json` with current
user, preparation UUID, signer and prepared database UUID. No Core, native host,
source worker, permission request, model or playback is started by preparation.
Normal execution rejects this state until installed binding publication completes.

For an old GUI dataset, specify all three legacy inputs on first `service install`:
`--legacy-data-dir`, `--legacy-executable`, `--legacy-credentials-dir` (which may be
absent). The existing stopped-image/source lock, WAL-aware copy, explicit DPAPI/
profile/hook conversion and conservation path now also supports production staging.
It publishes a new prepared directory rather than adopting or overwriting old data.
Managed datasets cannot be cloned. Reusing prepared data checks signer/database;
repeated legacy inputs must agree with its recorded original paths. Existing
installed upgrades do not re-import legacy values. Unconfirmed DB close retains
the private stage and reports its path instead of deleting under a worker.

Before code copy, `windows-publication.json` records immutable operation/user/data/
database, source/target, package hashes/signer, build/version and worker/rollback
policy. A pending record prevents normal host/client/start activation. An exact
retry resumes; changed inputs cannot replace the intent. Copy publishes exclusively
to a new owned directory and re-verifies it. If copy completed before its response
or later journal update, reconciliation can use the exact verified target without
the original source. If copy never completed, retain/restore the recorded source
artifact. Recovery is forward-only; no automatic old snapshot restore is offered.

`service reconcile-install --no-start` can now recover even when code publication
preceded creation of a binding journal. It reuses the matching binding journal
after staging, preserving unknown native identity outcomes. Identity/default/task
commit remains the existing exact-owner flow. The outer publication is marked
ready only after binding/default readiness; activation happens after guards drop.
Ready exact retries do not recopy or replace the installed task. Pending removal
cannot be adopted; uninstall/code cleanup refuses active publication.

Install checks canonical paths before creating data, so DOS/verbatim spelling
cannot hide source/code overlap. A retained uninstalled dataset requires a distinct
new code directory. The target manifest must support current prepared schema 6,
including for rollback. The artifact builder now records the three executables'
actual reported installation contract instead of hardcoding a value.

The development native runner now declares **21** checks, including a simulated
binding-ready/outer-publication interruption, blocked ordinary start and recovery
with the same task UUID. A separate ignored native preparation test uses a private
fixture signer and verifies offline data cannot start; it is not signature/trust
acceptance. Neither ran here. Actual SDK/RC/link, signed identity/host/consent,
filesystem/crash, supported user entry points and installed behavior remain gates.

## Windows owned Start menu/Desktop launchers

Production staging now records a bounded launcher plan before mutating user links.
It supports the pinned original NSIS layout: current-user Programs `ORIS Desktop.lnk`,
the known `ORIS Desktop\ORIS Desktop.lnk` folder variant, and an already existing
Desktop `ORIS Desktop.lnk`. A new install creates a Start menu entry; it does not
add an unsolicited Desktop link. Existing links are adopted only when their local
target/no-argument semantics belong to the selected legacy image or exact previous
Service marker. Other/customized targets fail rather than being overwritten.

The new links point to `oris-service.exe` with empty arguments, its verified code
directory and client icon. The primary no-argument launcher remains the only entry
that starts/connects backend and requests GUI. Shell links use native in-memory
IShellLink/IPersistStream serialization without Resolve/search. Conflicting PIDL,
advertised/elevated/expanded/UNC/shim links and unsafe paths are refused. The raw
before/next bytes plus per-install marker are private recovery metadata.

Commit verifies the plan before identity mutation, publishes links after task/
identity readiness and before ready binding. Reconciliation keeps an already
matching next link and refuses changed captured old bytes. Writes/deletes use
exclusive owned file handles, preserve inherited folder/file ACLs and attempt
restoration on write failure. They never turn the user's Desktop/Programs into a
private business directory. The install journal's shared read/write bound is now
4 MiB for the bounded link snapshots. Uninstall removes only still-owned links;
a valid link retargeted by the user is preserved.

The repository's historical PowerShell helper now refuses GUI-only registration
and any independent-Service package. Legacy unregister requires exact metadata
version, native effective external directory, and a single legacy GUI manifest
application before selecting that exact full name. No name/publisher sweep or
same-version remove-before-register remains in this source helper. An older copy
already installed on another machine is unchanged by this repository edit; safe
handoff of that helper, old Add/Remove Programs entries and a finished distributable
remain required work. Do not claim this source edit protects existing installations.

These paths have portable policy/typecheck evidence only. No real Start menu,
Desktop, shortcut activation, PowerShell runtime, legacy uninstall or permissions
was changed/tested here. Aliased/redirected folders and customized legacy layouts
must be validated explicitly. Production contract remains zero and invocation
remains refused until the complete implementation/native acceptance gates pass.

## Windows exact uninstall entry and deployed-helper handoff source

`windows_programs.rs` now owns only the fixed current-user 64-bit uninstall key
for `ORIS Desktop`, as verified in the pinned original NSIS template. It snapshots
bounded known metadata, refuses subkeys/unknown values, and accepts only an exact
previous managed entry or the selected legacy root/main binary/uninstall command/
publisher. The selected legacy image's signer must match the target. Display name
alone never authorizes takeover. Current data/install/manifest IDs are included in
the new entry. Publication/removal uses a bounded registry transaction and exact
before/next comparison; conflicts/foreign state fail without a plain-write fallback.

The new entry calls the primary `oris-service.exe --uninstall`. That explicit user
entry asks for removal confirmation, verifies/copies only the sealed CLI/runtime
DLLs into a private recovery-helper directory, then exits. The un-packaged helper
waits for the exact primary image/process to exit before invoking current-user
identity removal, avoiding self-termination of the packaged launcher. It displays
data-preserving result/retry UI and separates pending code cleanup from success.
Its diagnostics are private under the selected data logs. The helper cache is
retained as a recovery artifact; it is not business data purge or a claim that
every cache byte disappears. All UI/process behavior remains unverified here.

`windows_legacy_helper.rs` can now replace an actually selected deployed helper,
not just change a repository script. It accepts only the normalized SHA-256 of the
pinned old helper, the current exact guard, or a prior private approval for that
same user/database/path/legacy image. Unknown customized scripts are refused.
Raw before/next bytes are in the installation journal. Replacement uses exclusive
owned shared-file access, preserving folder ACLs; failures remain recoverable.
The exact old root `uninstall.exe` must be absent or match its captured stopped
image, and is fenced through the offline commit. It is never executed or deleted.

The helper guard and uninstall entry publish before changing the primary identity,
so newly launched normal old uninstall entry points do not sweep a newer package.
Existing already loaded scripts and self-copied NSIS uninstallers are not proven
excluded by the exact-root image fence. Native stopped/loaded-helper/temporary-copy
race acceptance and old-source retirement remain explicit gates. No existing
installed helper or registry entry was changed on this Mac.

Also corrected Windows copied-file flush handles: `FlushFileBuffers` requires
write access, so backup/migration/package/helper flushes now open copied files
read/write on Windows; Unix retains its existing read-open flush. This is an
implementation correction, not proof of filesystem/power-loss durability. Contract
remains **0**, and production execution is refused pending full native acceptance.


## macOS predecessor archives

Successful installation and reconciliation move the predecessor into
`.oris-archives.noindex/ORIS.previous-<uuid>.app` beside the installed `ORIS.app`.
The hidden, private directory is excluded from Spotlight, and the installer
unregisters archived bundles and registers only the current application with
Launch Services. Signed app contents remain unchanged and can be supplied to
`service rollback --package` when their schema/startup contracts are compatible.
Do not launch a historical GUI-hosted predecessor against current Service data.

The schema-1 journal retains the original predecessor location as its immutable
cutover identifier. The archived path is derived from that filename and returned
as `previous_app`. This permits old ready journals to remain readable and lets
reconciliation finish interrupted archive/discovery cleanup without restoring
business data or changing login preferences.

Run `oris service archive-previous` to archive older, correctly named and signed
backups left by previous installers. It verifies the ready binding, signing team,
archive permissions and exclusive destination, refuses active code or aliases,
and can run while the current Service stays active. It does not edit configuration,
credentials, the database, the installation journal, or reminder plans.

Release builds also move their intermediate client bundle into the hidden release
workspace's `client.noindex` directory. The complete app and verified DMG remain
the deliverables; build products are not left in the searchable Cargo bundle path.
