# Implementation status — 2026-09-26

## Current source changes

ORIS Desktop is the speech endpoint for a personal assistant. Its durable queue
receives assistant speech, API/webhook events, mail and supported OS
notifications. User activity drives presence; optional camera assistance can
extend presence after the configured idle interval. Camera enrollment and OS
notification access are feature-specific capabilities, not prerequisites for
receiving API events or speaking.

The current source includes:

- Keyboard/mouse presence with a configurable idle threshold, optional camera
  checks at that threshold, and lock/sleep cancellation.
- A mute state independent of reception and the optional history password.
  Old public/private classifications no longer change playback or AI routing.
- Persistent recovery briefings with transactional membership, bounded event
  batches, exact event coverage, cancellation/invalidation and crash recovery.
  Exact `/v1/speak` requests stay separate and retain their text.
- Pending retry when a recovery summary is missing or fails. Only an explicit
  `play_original` action creates independent original speech for an event.
- Global refresh-and-speak and mute shortcuts; refresh joins each existing
  source worker, interrupts an IMAP IDLE wait, and preserves cursor ownership.
- Optional history password hashing, history-session locking and explicit
  enrolled-owner camera unlock. History locking does not stop ingestion.
- Versioned SQLite migration with a pre-migration backup, compatibility fields,
  sensitivity normalization and preservation of explicit legacy preferences.
- Windows input/session sensing, protected local secrets, native Media
  Foundation/OpenCV camera paths, notification listener code and an optional
  external-location package identity/NSIS integration.
- Updated Chinese settings, onboarding, history and source controls.

These are implementation claims based on source inspection. The user authorized
code edits and static review only for this pass. No tests, compiler, build,
application, camera, real account or live service was run.

## Current acceptance boundary

The revised presence, mute, briefing, history and shortcut behavior has not had
runtime acceptance. Test source was added or updated where appropriate, but was
not executed. Static inspection cannot establish Rust/TypeScript compilation,
native linking, timing behavior or device support.

Windows 11 x64 support remains unvalidated. In particular, native camera device
selection/capture, notification consent and source identity, package identity
registration, DLL staging, installer lifecycle, suspension and global shortcuts
need later acceptance. A normal unpackaged application can use independent
features; notification listening additionally requires the configured identity
package and OS permission. No signing certificate or trust store was changed.

Use [ACCEPTANCE.md](ACCEPTANCE.md) for the later validation checklist and
[Windows packaging notes](../scripts/windows/README.md) for the intended build
procedure. These commands must not be interpreted as having run in this pass.

## Historical implementation and validation

The following evidence belongs to earlier macOS work and does not validate the
September 26 redesign or Windows implementation.

The original source included the Chinese desktop UI, durable database jobs and
receipts, source-isolated API, MiniMax/summary services, read-only IMAP cursors,
macOS native notification/camera integration, local model bundling and Keychain
storage. Its earlier mandatory permission and identity-cache policy has been
superseded by the current product contract.

The initial implementation was source-only. During later user-requested fixes,
Swift type checking, `cargo check --lib`, 32 Rust library tests and ten mocked
camera/permission UI tests passed. A camera panel was inspected with mock
devices in a browser. These checks did not capture real camera frames, grant
permissions, call MiniMax/IMAP/summary accounts or run configured scripts.

A separate native probe used an OpenCV public sample image with synthetic dim/
roll transformations, without opening a camera. One dim tilted case missed by
the previous detector was recovered; tested single-face cases exceeded the
owner threshold, while blank and duplicated two-face samples were rejected.
This small synthetic check is not a measured recognition rate or acceptance of
real out-of-plane poses.

A later September 23 handoff recorded TypeScript/ESLint success, 76 frontend
tests, 41 Rust tests, four isolated Codex-hook tests and three signing-wrapper
stub tests. This was a separate historical checkpoint, not an additional
execution in the current pass. Real hooks, signing authorization, camera
accuracy and final distribution were not accepted by those automated checks.

## Historical macOS environment

On the previous macOS development machine, the user authorized a system OpenCV
repair. Homebrew `opencv@4` 4.14.0 became active with matching dependencies; the
old 4.12.0 keg remained installed but unlinked. ORIS discovers the versioned
prefix and rejects OpenCV 5.x; project-local native preparation remains an
alternative.

Historical verification covered Homebrew linkage for OpenCV, OpenVINO, Abseil
and Protobuf; loading 65 OpenCV/OpenVINO dynamic libraries; matching 4.14.0
reports from `opencv_version` and `pkg-config`; and read-only ARM64/macOS 26
dependency/model checks. These did not compile or launch ORIS or verify a
camera. The dependency repair included matching libheif and PyTorch releases;
a scan of 198 formulae found unresolved references only in the unlinked old
OpenCV keg. Old installed versions were retained.

These machine-specific results do not describe the current Windows machine.
Camera owner matching is not liveness authentication.
