# Implementation status — 2026-09-23

## Written

- Chinese UI, onboarding, menu bar, source rules, scripts, settings and playback.
- Database actor, durable jobs/receipts, authenticated source-isolated APIs,
  bounds, keyword rules and recovery independent of UI history pagination.
- MiniMax and summary requests, one audio worker with silent preparation and
  generation cancellation, device selection and privacy gating.
- Read-only IMAP text extraction, new-message cursors and IDLE/polling.
- Native bridge, owner features, OpenCV models, consistent notification
  snapshots, AX supplement and lock/sleep audio cancellation callback.
- Pinned project-local native preparation and model/license/library bundling.
- Blank gitignored .env and committed .env.example; optional Keychain storage.
- Mandatory app-wide four-permission setup backed by live native checks, shared
  runtime gating for background processing/API, and fail-closed revocation.
- Identity scheduling preserves a configurable 30–300-second grant during
  ordinary input; confirmed absence honors the separate away polling interval.
- Actual verification elapsed time is returned and displayed after a check.
  No latency measurements or recognition accuracy claims have been made.
- Selected-camera native preview, shared fresh enrollment frames, device-error
  feedback and preview shutdown on page exit, window hide, lock or lease expiry.
- Chinese identity results and configurable MiniMax pronunciation rules, with
  `ORIS/Oris` as the default.
- Multi-scale detection, low-light luminance enhancement, limited roll fallback,
  up-to-eight-frame sampling and up to five owner pose groups. Owner matching
  still uses the same threshold and rejects any usable non-owner sample.

## Static review

Independent reviews covered native/provider interfaces, source identity,
mailbox cursor namespaces, exact speech, state races and private playback.
Fixes include silent prepare before fresh verification, lock cancellation,
fixed merge windows, summary input-version checks, title-only notifications,
failed-ingestion cursor retention, privacy elevation and preserving handled
state during replay. TypeScript no-emit analysis, linting and syntax/config
parsing are static checks; they do not establish runtime acceptance.
Follow-up review corrected repeated captures after short input pauses and the
15-second retry overriding the away interval. Regression test source covers
these schedules and required-permission gating; execution remains deferred.

## Verification boundary

The initial implementation was source-only. During later user-requested fixes,
Swift type checking, `cargo check --lib`, all 32 Rust library tests, and ten
mocked camera/permission UI tests passed. The camera panel was
also inspected with mock devices in a browser. These checks did not capture
real camera frames, grant permissions, call MiniMax/IMAP/summary accounts or
run configured scripts. Device selection, enrollment accuracy and actual
pronunciation still require the user's real-device acceptance.

A separate native probe used an OpenCV public sample image and synthetic dim/
roll transformations without accessing a camera. One dim tilted case missed by
the previous detector was recovered; the tested single-face cases exceeded the
owner threshold, while a blank image and a duplicated two-face image were not
accepted. This small synthetic check is not a measured recognition rate for the
user's camera or a test of real out-of-plane chin-up views.

## Environment boundary

The user subsequently authorized repairing system OpenCV. Homebrew `opencv@4`
4.14.0 is now active with matching dependencies; the old 4.12.0 keg remains
installed but unlinked. ORIS discovers the versioned prefix automatically and
rejects OpenCV 5.x. The project-local `pnpm native:prepare` remains optional.

System-library verification passed: Homebrew linkage checks for OpenCV,
OpenVINO, Abseil and Protobuf; actual loading of all 65 OpenCV/OpenVINO dynamic
libraries; `opencv_version` and `pkg-config` both report 4.14.0; the project
bundler's read-only ARM64/macOS 26 dependency and model validation. These checks
do not compile or launch ORIS, capture camera frames, or verify recognition.

The dependency upgrade also required matching libheif and PyTorch releases. A
final scan of 198 Homebrew formulae found unresolved references only in the
unlinked old `opencv` 4.12.0 keg; the active `opencv@4` and other formulae passed.
Old installed versions were retained; only successfully installed bottle
archives downloaded for this repair were removed from the download cache.

The first source release targets Apple Silicon and macOS 26. Notification
support and identity matching still require real-device validation. This is
not liveness authentication.
