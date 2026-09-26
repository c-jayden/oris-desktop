# ORIS Desktop: current handoff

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
