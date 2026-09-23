# ORIS Desktop: return checkpoint

Recorded on 2026-09-23. Work is paused for a roughly 12-day trip; expected return
around 2026-10-05. Resume from this document and the current Git history.

## Workspace and repository

- Local checkout: `/Users/jlung-wang/self/tools/oris-desktop`
- Private repository: https://github.com/c-jayden/oris-desktop
- Stack: Tauri 2, React/TypeScript, Tailwind CSS 4, shadcn/ui, Rust, and thin Swift/C++ bridges.
- macOS/Apple Silicon first; local OpenCV 4.14 is currently configured.

## Implemented checkpoint

- Persistent shared message queue, source-isolated local HTTP API, MiniMax speech,
  OpenAI-compatible summaries, IMAP, notification capture adapters, fixed scripts.
- Local identity enrollment, multiple pose samples, low-light detection fallback,
  device selection and preview, expiring identity cache, lock/sleep revocation.
- Foreground/menu interaction requests an identity check when needed; event bursts
  coalesce and valid owner caches are reused.
- Quiet Keychain reads, cached access results, explicit recovery buttons, and a
  stable signing wrapper for development and packaged builds.
- Menu-bar pending indicator, configurable Dock visibility, compact history,
  independent settings scrolling, adjustable salutation, clean numeric fields.
- App icons, explicit Chinese app localization, English aliases, pinyin/initials search.
- Setup order: identity, voice, sources, audition. Setup-origin configuration visits
  return to the guide after completion; manual navigation stays in place. Token
  reveal dialogs close before auto-return.
- Selected-session Codex Stop integration installed locally. See CODEX_HOOK.md.
  The hook is NOT trusted automatically; installation is not live acceptance.

## First actions after returning

1. Read `git status` and this document; preserve existing uncommitted changes.
2. `pnpm install --frozen-lockfile`, then `pnpm tauri dev` (use the project script,
   not `pnpm exec tauri`, to retain stable signing).
3. Check permissions and recover Keychain access if requested. Do not delete and
   recreate the owner profile merely because Keychain access is temporarily blocked.
4. In Codex Hooks settings, inspect and trust the installed ORIS command. Review
   `~/Library/Application Support/com.jaydenh.oris/codex-hook.json` locally to check
   the selected session and endpoint; never paste its token into a conversation.
5. Restart the updated ORIS app to create the dedicated Codex source. Confirm it is
   enabled in Connections. Complete a turn in the selected Codex session and verify
   one queued event, with no duplicate event for the same session/turn.
6. Verify Dock visibility both immediately and after restarting; the menu-bar icon
   must remain usable while the Dock icon is hidden.
7. Perform the real-device acceptance flow in ACCEPTANCE.md, including departure,
   return, camera ownership/low light, private playback, and actual notifications.

## Known gaps and boundaries

- The new hook has only been tested with synthetic events and a temporary loopback
  server. User trust review and real Codex-to-ORIS acceptance remain pending.
- Stop means the end of a turn, not proof that a business task succeeded. Already-
  continued Stop events are ignored; failed deliveries do not have an offline outbox.
- Legacy onboarding checks were tightened without migrating all old completion
  evidence. Old arbitrary playback does not seed the new audition milestone.
  Separate historical completion from current readiness before a wider release.
- Camera gender inference was not implemented. Salutation is user-entered and may
  be empty; do not add appearance-based gender classification when resuming.
- Native notification coverage varies by macOS version/application. Do not claim
  full delivery coverage from database access or unit tests alone.
- Real low-light/low-camera-angle recognition quality and all permissions/device
  combinations still require user acceptance. Do not weaken identity thresholds.
- No new notarized public release or final release DMG was produced at this checkpoint.
- Existing warnings: unused AudioPlayer::play method and imap-proto future compatibility.

## Verified at this checkpoint

TypeScript and ESLint passed. Frontend: 76 tests; Rust library: 41 tests;
Codex hook: 4 isolated tests; signing runner: 3 stub-based tests. No real hook
notification or Dock toggle acceptance was performed by the agent.

## Verification commands

```sh
pnpm typecheck
pnpm lint
pnpm test
pnpm test:signing
python3 -m unittest discover -s scripts/hooks -p 'test_*.py'
cargo test --manifest-path src-tauri/Cargo.toml --lib --offline
```

Also see ONBOARDING_REVIEW.md, UX_REVIEW.md, ARCHITECTURE.md, and CODEX_HOOK.md.
Do not commit `.env`, `codex-hook.json`, Keychain exports, camera images, or build outputs.
