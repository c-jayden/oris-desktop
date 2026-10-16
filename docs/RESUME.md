# ORIS Desktop: current handoff

## Latest October 15 follow-up

Delivered a further Mac package with adjacent text toolbar actions and rightmost
mute, shared icon-button hover/focus tooltips (including disabled controls), and
page-scoped error toasts that ignore late errors after navigation. Preserved all
prior storage, migration, mute, source and developer/release isolation changes.

Two imap 2.4.1 panic paths were reproduced in scripted streams and repaired: an
untagged warning in EXAMINE, and LOGOUT after a failed read masking the original
error with a tag assertion. Sanitized stage/category diagnostics now distinguish
network, TLS, authentication refusal, protocol and worker failures. Native TLS
and greeting to the saved Tencent endpoint passed; the diagnostic process was
refused credential access by Keychain, so real-account authentication remains
unverified. No credential export/ACL change or app restart occurred. User next
step: quit the old app, open the new one, and test the existing source once.

Verified: 83 frontend tests, 62 Rust tests, TypeScript, lint, browser layout/focus/
disabled-tooltip checks and cross-page toast clearing. See IMAP_DIAGNOSTICS.md.

## October 15, 2026 — combined UI and data-location update

The latest standalone `ORIS.app` uses `~/.oris` for app-owned configuration,
database, camera binding, optional hook configuration and logs. It migrates the
previous standalone directory only on the user's next launch, with both instance
locks held, a SQLite backup including WAL, an atomic no-replace publish and
preserved legacy data. Existing new data is never merged/overwritten. Keychain
services, bundle identifier and port 17654 are unchanged. Development stays on its
original paths. See MAC_RELEASE.md for the upgrade and rollback procedure.

UI updates: equal-height vertically stacked numeric steppers, concise mail setup
with discoverable advanced settings, remembered Connections tabs (notifications
by default, explicit guided routes win), and one manual mute/resume control with
hover/focus tooltips. Schema v3 conservatively maps old paused/quiet flags to mute
and clears the retired flags. Presence logic, scheduled quiet hours, meeting
protection and player pause are preserved.

Validated: 80 frontend tests, 58 Rust tests, TypeScript, ESLint, browser UI at
820x600 and 1100x760 in dark/light themes, app/DMG signatures, DMG integrity and
101 Mach-O dependency closures. No real user-data migration, app installation,
app launch, live providers or native playback verification occurred. The running
user application was left alone. The local development certificate remains
unnotarized. No Git commit/push was performed.

## Earlier October 15, 2026 — isolated Mac release

The user authorized a standalone Mac release build and necessary fixes, with
manual installation/launch afterwards. This supersedes the historical source-only
restriction below for this build session. No Windows build was requested or run.

`pnpm release:mac` now builds an isolated `ORIS.app` and DMG in a unique
`.release-builds/mac-*/` snapshot. See [MAC_RELEASE.md](MAC_RELEASE.md).
The existing dev identity/data/credentials/port remain unchanged. The release
uses `com.jaydenh.oris.release` and port 17654 with independent initial settings.
The display name was subsequently changed to `ORIS` at the user's request;
the bundle identifier and storage isolation stay unchanged. Earlier artifacts
are retained. Install into a separate folder if an `ORIS.app` already exists.
No existing settings, credentials, sources or Codex hooks were migrated.

Fixed the conditional return syntax in the native permissions adapter that
prevented the current macOS source from compiling. Preserved the pre-existing
Cargo.lock changes. No commit/push or application launch was performed.

Verified: optimized Apple Silicon release build, 78 frontend tests, 50 Rust
tests (including the release instance lock), 3 signing-runner tests, 4 hook tests,
TypeScript, ESLint, app/DMG signatures, DMG integrity and 101 Mach-O dependency
closures. The app has no Homebrew/workspace dynamic-library load paths.
Apple Development signing succeeded; notarization was not configured and
Gatekeeper assessment rejected the build. Manual first launch, permissions,
real sources, playback and concurrent dev/release acceptance remain pending.

## Historical September 26 handoff

Updated September 26, 2026. The active checkout for this work is
`D:\develop\oris-desktop` on Windows. Preserve current uncommitted changes.

## Current instruction and next work

The user authorized source edits and static review only. Do not run tests, build,
start ORIS, request camera access or call real accounts/providers in this pass.
Configuration will be supplied later; do not assume a real `.env` exists.

Start with PRODUCT.md and HANDOFF_CONTRACT.md for the current behavior. The
September 26 changes replace the earlier camera-centric product model with:

- activity-based presence and a configurable idle threshold;
- optional camera assistance at that same interval;
- independent optional history password/face unlock;
- mute that preserves reception, recovery briefings and exact assistant speech;
- global check-and-speak/mute shortcuts and per-source refresh;
- Windows input, credentials, camera and notification/identity-package source.

The source and test cases have been edited, but no new test/build/runtime result
is claimed. See IMPLEMENTATION_STATUS.md and the pending ACCEPTANCE.md checklist.
Windows identity-package installation and real camera/notification behavior need
their own later acceptance.

## Historical September 23 checkpoint

The older Mac checkout was `/Users/jlung-wang/self/tools/oris-desktop`; the private
repository is https://github.com/c-jayden/oris-desktop. It used Apple Silicon,
macOS 26, local OpenCV 4.14, Swift/C++ bridges, a signing wrapper and Keychain.

At that checkpoint, recorded results were:

- TypeScript and ESLint passed.
- Frontend: 76 tests; Rust library: 41 tests.
- Codex hook: 4 isolated tests; signing runner: 3 stub-based tests.
- Real Codex hook delivery and Dock-toggle acceptance were not performed.
- Real low-light/camera-angle recognition and permission/device combinations
  remained pending; no new notarized public release or final DMG was produced.

These historical results do not validate the current source revision.

The selected-session Codex Stop hook was installed on that Mac, but trust and
real delivery were still user actions. Its config/token must not be copied into
chat or Git. See CODEX_HOOK.md. No equivalent installation on this Windows host
is claimed.

## Retained boundaries

- A Codex Stop event means a turn ended, not that a business task succeeded.
  Failed hook delivery has no offline outbox.
- Salutation is user-entered. Do not add appearance-based gender classification.
- Notifications are platform-limited; unit tests cannot establish full coverage.
- Preserve stored owner profiles when a credential-store access problem occurs;
  report recovery steps rather than deleting profiles.
- Do not commit `.env`, hook tokens, secret-store exports, camera images or build
  output. Future validation commands are documented in README and are not
  authorization to run them now.


## October 15 file-storage follow-up

The standalone Mac build now uses `~/.oris/config.toml`, `.env`, `security.json`
and `identity/owner.bin`; regular reads do not access Keychain. Migration is a
single noninteractive attempt, followed only by explicit user retries. See
`MAC_RELEASE.md` for precedence, rollback, privacy, and upgrade boundaries.
Authenticated Tencent IMAP LOGIN/EXAMINE succeeded in an explicitly authorized
read-only diagnostic; the exact CAPABILITY trailing-space parser defect is fixed
and covered by fixtures. No new packaged app or actual-data migration was launched
by this development workflow. Delivery verification notes remain authoritative
for the build/test outcome.
