# macOS Service package (refactor in progress)

This records the older release workflow. Current Service installation and
acceptance are described in [HANDOFF.md](service-refactor/HANDOFF.md) and
[MAC_CUTOVER.md](service-refactor/MAC_CUTOVER.md).

Run `pnpm release:mac` on this Mac to build an optimized, signed Service `.app`
with a nested embedded GUI client and a separate headless CLI, then create and
verify a DMG and record its SHA-256 in `release-artifact.json`. Native installed
cutover remains a separate, authorized operation.
The command does not install or launch the application. It uses the existing
signing identity selection in `scripts/signing.mjs` and never exports keys.

Each invocation creates a unique `.release-builds/mac-*/` source snapshot and
archives successful bundles under its `artifacts/` directory. Cargo dependencies
reuse `src-tauri/target`, with separate Cargo debug/release profile directories
and a release orchestration lock. The shared build policy enforces one Cargo
worker, disabled incremental builds and at least 12 GiB free before creating a
snapshot. It overrides inherited target/job settings. No separate release cache
is created. Old archived package files are not overwritten. It includes current working source changes but excludes
Git-ignored environment files, user databases, credentials and existing build
outputs. Native libraries and frontend assets are built inside the snapshot;
existing development executables, `dist`, native resources and archived release
bundles are preserved. Completed old build caches may be reclaimed after checking
for active builds/open handles; keep archived bundles, source, and user data. Rust uses release optimization, thin LTO, one codegen unit
and symbol stripping. Tauri builds the embedded client first; the headless
Service/CLI are rebuilt last, then the native package assembler validates roles,
build identities, library closure and inner/outer signatures.

The selected identity may be Apple Development; signing alone does not make this
a Developer ID/notarized public release. This command does not submit anything
to Apple or establish Gatekeeper/permission continuity. The DMG has installation
notes instead of a drag-to-Applications shortcut. Failed image verification
retains the app/snapshot for diagnosis and does not write a success record.
`node --test scripts/release-mac.check.mjs` checks orchestration with disposable
tool stubs; those results are not a signed optimized-build acceptance run.

## Current installation boundary

Production startup requires a prepared dataset and a ready signed installation
binding. Package assembly/read-only inspection do not install the app or load a
supervisor. The native CLI installer/cutover is documented separately and has only
synthetic fixture acceptance; no real installed upgrade was performed. Use the isolated
commands in [the development runbook](service-refactor/DEVELOPMENT.md) and follow
[the installation contract](service-refactor/INSTALLATION.md) for the new layout,
offline data preparation and replay protection. The command-by-command
[cutover runbook](service-refactor/MAC_CUTOVER.md) covers data selection, stopped
publication, forward reconciliation and latest-data compatible rollback. Do not replace the installed app
as a substitute for the pending installer and signed-host acceptance.

The following installation/storage notes describe the **previous GUI-hosted
standalone release**. They are historical compatibility context and are not an
installation procedure for this Service branch.

## Previous GUI-hosted installation and isolation (historical)

Open the DMG and install **ORIS.app**, then launch it manually. If Applications
already contains an `ORIS.app`, keep the new app in a separate folder such as
`~/Applications/ORIS Standalone/ORIS.app`; never replace the existing app.
The application includes its frontend and native OpenCV dependencies and does not
need Vite, Node, Cargo or Homebrew to run. Target: Apple Silicon, macOS 26 or newer.

| Resource | Existing development/default build | Standalone release |
| --- | --- | --- |
| Display name | ORIS Desktop | ORIS |
| Bundle identifier | `com.jaydenh.oris` | `com.jaydenh.oris.release` |
| Data/config directory | `~/Library/Application Support/com.jaydenh.oris` | `~/.oris` |
| Database | `oris.sqlite` in the development directory | Separate `oris.sqlite` in the release directory |
| Default local API port | 17653 | 17654 |
| Credentials | Development Keychain / environment | `~/.oris/.env` (0600) |
| Owner embedding | Development Keychain | `~/.oris/identity/owner.bin` (0600) |
| Default camera binding | Development data directory | Release data directory |
| Autostart name | ORIS Desktop | ORIS |

The release owns `~/.oris` independently of its installation directory:

- `config.toml`: ordinary settings, theme, shortcuts, autostart preferences,
  presence/quiet rules, voice options, retention and nonsecret source configuration.
- `.env`: API keys, mail authorization codes, newly generated raw access tokens,
  and supported environment overrides. GUI saves preserve unrelated assignments
  and comments, encode special characters, atomically replace the file at 0600,
  and update the in-process values. Blank credential input retains the old value.
- `files-initialized`: migration completion marker; missing authoritative files
  after initialization refuse startup instead of restoring stale database values.
- `security.json`: history-password Argon2 hash and token verifiers, including
  legacy tokens whose raw values cannot be recovered. Never plaintext passwords.
- `identity/owner.bin`: bounded owner template; no photographs, no `.env` encoding.
- `oris.sqlite`: runtime messages, queue/history, cursors, retries and rebuildable
  source/auth projections. Existing data is retained.
- `logs/oris.log` and `logs/oris-errors.log`: time, level, component and operation
  stages/categories. Each rotates at 2 MiB and keeps three rotated files. No raw
  credentials, mail bodies, protocol responses or panic payloads are logged.

Precedence is process environment > `.env` > `config.toml` > defaults. Process
values remain separate and cannot be silently replaced by GUI file saves. The
settings UI lists supported active overrides; file overrides can be removed there.
Effective overrides are never copied back into the base TOML settings. Supported
ordinary overrides are enumerated in `storage/config.rs::ENV_FIELDS`. Manual file
edits require restart; GUI key saves affect subsequent requests immediately and
wake IMAP connections. A concurrent external TOML edit refuses a GUI overwrite.

Normal standalone operation never falls back to Keychain. On the first startup,
legacy release credentials receive one noninteractive migration attempt using
existing system authorization. Denied items remain pending; explicit UI retry may
ask for system authorization and stops at a denial. Existing file/process values
win, even intentional empty values. Old Keychain entries are never deleted. The
old hook JSON token is imported once only when its new variable is absent.

Directories use 0700 and private files 0600. File credentials are plaintext under
these OS permissions; they are not Keychain-encrypted. Bundled models and native
libraries stay inside the app. WebKit caches, permissions and login-item records
remain OS-managed. Development storage behavior stays unchanged.

## Upgrading from the earlier standalone build

1. Keep the old installation and data until you have verified the new version.
2. Quit the old ORIS using its menu-bar Quit action (closing its window is not
   sufficient). This delivery never quits it for you.
3. Install the new `ORIS.app` in a separate folder and open it manually.
4. On first startup, if `~/.oris` does not exist, ORIS acquires the old process
   lock, copies the old standalone data to a private staging directory, snapshots
   SQLite including committed WAL pages, checks integrity, then atomically
   publishes `~/.oris`. The old Application Support directory remains intact as a
   recoverable pre-upgrade backup. Logs are copied from the previous log directory.
5. Existing `~/.oris/oris.sqlite` is authoritative and is never overwritten or
   merged. If `~/.oris` exists without a database while the old directory has one,
   startup refuses rather than silently discarding either configuration. Back up
   and move that conflicting directory yourself before retrying migration.
6. If the old app is still running, startup shows a message and refuses migration.
   New versions retain both old and new instance locks for their lifetime to
   prevent concurrent writing by old/new standalone binaries. The old lock file
   remains in the legacy directory solely for this compatibility barrier.

After migration, use only the new app. Do not alternate between old and new
standalone binaries: the old directory is a rollback snapshot, not a synchronized
copy. To roll back, quit the new app and preserve both directories first; changes
made since migration exist only in `~/.oris`. No migration or secret read is
performed by the build or fixture tests against your real data. The separately
authorized diagnostic read one credential in memory to identify the IMAP issue.

Fresh installations start with independent settings and sources. Existing
*development* data and secrets are never imported. The supported webhook, IMAP,
notification and manual source capabilities remain. Explicit inherited
`ORIS_*` environment variables still override settings; the standalone Mac build
loads its `.env` only from `~/.oris/.env` and ignores `ORIS_ENV_FILE`. Development
keeps the original environment lookup behavior. Existing development Codex hooks
are not reinstalled or retargeted.

Manual mute controls now share one `muted` state. Database schema v3 maps any
legacy `paused`/`quiet` block to mute (even if old `muted` was false), then clears
the retired flags. Resume cannot be blocked by those hidden legacy switches.
Scheduled quiet hours, meeting protection, presence/lock/camera rules and the
player's pause-current-audio action remain independent.

Database schema v4 also enables AI organization for legacy mail sources once.
The file-backed release records the same one-time upgrade with
`mail_ai_default_migrated` in `config.toml`. Later explicit opt-outs remain saved.
New mail editors enable AI organization by default. Translation and greeting
checks for the October 19 update are recorded in
the historical `verification-2026-10-19/REPORT.md` in the original checkout.

## Verification boundary

Building, tests, code-signature verification, DMG verification and inspection of
bundled dynamic-library dependencies do not constitute interactive acceptance.
First launch, permissions, audio, real mail/notification collection and concurrent
development/release operation must be checked manually by the user. This local
Apple Development-signed build is not a notarized public-distribution release;
Gatekeeper may require explicit user approval.

### Verification record

See the delivery directory's verification notes for the exact build and test
counts. The prior release passed 83 frontend and 62 Rust tests; those counts do
not constitute acceptance of the subsequent file-storage update.

The toolbar groups the two text actions before the rightmost mute icon. Shared
icon tooltips include disabled controls. Error toasts last five seconds, pause on
hover/focus, allow selection/copy, then grant three seconds after leaving; page
navigation suppresses stale and late results without erasing source status.

See [IMAP_DIAGNOSTICS.md](IMAP_DIAGNOSTICS.md) for real authorized protocol
evidence and the remaining packaged-application acceptance boundary.

## Reading and playback schema v6 (October 21)

Schema v6 adds lazy semantic reading-point cache steps and canonical playback
runs. A replay uses a hidden executor linked to its original visible record.
Successful full playback updates the original count and completion times without
changing its business state. Older completed records have an explicit unknown
prior-count baseline. Deleted legacy replay rows are never restored or inferred
from titles. Existing valid signed audio can be reused; missing old caches cannot.

Startup backs up the SQLite database, including committed WAL, before upgrading.
A v5 binary refuses a v6 database. A before-v6 backup is historical recovery
evidence, not permission to restore stale data and resume production: that would
lose newer receipts, cursors, credentials and unknown execution intents. Keep
current business state and use compatible app rollback or forward reconciliation
with execution stopped. Packaging itself does not open or upgrade the installed
database.

The automatic camera resource gate now requires useful foreground or speech-work
context in addition to existing idle/profile/permission/lock rules. Manual camera
verification and preview remain independent. No camera hardware acceptance is
implied by tests or packaging. See
the historical `verification-2026-10-21/replay-reading-v6/REPORT.md` in the original checkout.
