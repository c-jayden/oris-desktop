# Standalone macOS release

Run `pnpm release:mac` on this Mac to build an optimized, signed `.app` and `.dmg`.
The command does not install or launch the application. It uses the existing
signing identity selection in `scripts/signing.mjs` and never exports keys.

Each invocation creates a unique `.release-builds/mac-*/` source snapshot and
archives successful bundles under its `artifacts/` directory. Cargo dependencies
reuse `.release-builds/release-target`, protected by a build lock; this cache is
separate from development. Old archived app/DMG files are not overwritten. It includes current working source changes but excludes
Git-ignored environment files, user databases, credentials and existing build
outputs. Native libraries and frontend assets are built inside the snapshot;
existing development executables, `dist`, native resources and archived release
bundles are preserved. Completed old build caches may be reclaimed after checking
for active builds/open handles; keep archived bundles, source, and user data. Rust uses release optimization, thin LTO, one codegen unit
and symbol stripping. DMG compression is handled by the existing Tauri bundler.

## Installation and isolation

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
