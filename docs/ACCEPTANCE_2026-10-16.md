# ORIS history, settings and completion notifications

## Baseline and scope

The running `/Applications/ORIS.app` reported build `mac-review-Q0cVj3`
(version 0.1.0), using `~/.oris` and port 17654. It was not quit, replaced,
or used to trigger real speech/mail processing. Existing uncommitted project
work was preserved. This delivery supersedes the earlier source-only validation
restrictions in PRODUCT.md and DESIGN.md under the current user's authorization.

## Acceptance matrix

| Request | Implementation and evidence |
| --- | --- |
| 1. Merged history | Database history excludes `briefing_members.original_job_id`. Parent originals remain linked and readable. Member text/title search returns one parent and a labeled excerpt. Source filtering also covers original sources. Rust parent/history/receipt regression and frontend search test pass. |
| 2. Handled vs playback | Explicit handling retains the existing stop action; unfinished audio becomes `interrupted`, never `cancelled` or `completed`. Handling is a separate boolean. Completed audio retains completion. Replaying a handled summary creates a separate utterance. A handled job cannot receive a late completion. Rust interrupted-summary test passes. |
| 3. Archive/restore/delete | History has active/archive views and explicit per-record actions. Delete requires a scope-specific dialog. It is a presentation tombstone: database evidence and dedupe receipts remain. Archived and deleted parent/member relationships survive retention. Rust retry-after-delete and frontend cancel/confirm/restore tests pass. |
| 4. API status alignment | Status icon and label share an inline flex row; the settings button stays on the right. |
| 5. Automation tabs | Form-scoped underline tabs, spacing and selected text. Shared Radix styles use `data-state=active`. |
| 6. Mail tabs | Basic identity/policy, connection/credentials, receive/filter sections; inputs remain mounted. Invalid submission selects and focuses the first invalid field. Read-only test and verified save remain distinct. Browser confirmed missing IMAP host focuses Connection. |
| 7. External source policy | Merge, enable, and AI switches are on Basic; wait seconds directly follows merge. Keywords remain on Message filters. |
| 8. Salutation | Unchanged Save salutation label; input and button share a responsive row. |
| 9. Dock | Removed preference control/effect. Show on startup/tray open, hide after actual close/hide, preserve service/tray. Minimize does not invoke close. Tao uses TransformProcessType rather than activation-policy window hiding. A guarded 1.1-second retry handles Tao's one-second hide suppression. Native packaged interactive acceptance remains pending user installation. |
| 10. Codex hook | Installed metadata-only adapter with SQLite per-session/turn dedupe, atomic batch claims, 10-second quiet/60-second maximum per session, fixed text and hashed session identity. `/v1/speak` avoids a second merge/AI delay. Detached workers, bounded network timeout, no transcript reads or credential logs. Other hook definitions and trust were untouched; old script/registration backed up. Eight isolated hook tests pass. |
| 11. Quiet settings order | Meeting protection precedes scheduled quiet; scheduled quiet directly precedes start/end fields. Manual mute and independent rule semantics preserved. |

## Verification

- Frontend suite: 123 passed; after final source-filter and test-type refinements, 27 inbox/connection tests passed.
- Rust isolated-release suite: 117 passed.
- Python hook suite: 8 passed (4 new durable-batch tests plus 4 existing adapter tests).
- TypeScript and ESLint passed; `git diff --check` passed.
- Impeccable mechanical scan: no findings in changed pages/tabs.
- Browser rendering: 1280x720, 1100x760, 820x600; screenshots in
  `docs/verification-2026-10-16`. Dia was unavailable to the automation surface,
  so the in-app browser was used. Screenshots contain synthetic data, not a
  connected production session. No real providers were invoked.
- Bundle signature, dependencies and DMG verification are recorded with the
  delivered artifact after the one frozen-source build.

## Limits

Official [Codex Hooks documentation](https://learn.chatgpt.com/docs/hooks) lists
Stop's turn ID, continuation guard and last assistant message, but does not
establish a reliable voice-mode field. This adapter does not infer voice from
microphone occupancy. Optional `~/.codex/hooks/oris-notification-preferences.json`
can contain `{"excluded_session_ids":["explicit-session-id"]}`. The default
excludes no sessions. It never reads or transmits assistant-message contents.

The local hook state is private SQLite at
`~/.codex/hooks/oris-notifications/state.sqlite`. Claims are at-most-once:
network failure or a worker crash after claiming is recorded or may lose that
notification; there is no offline retry queue. New/changed hook definitions
must be trusted in Codex if it requests review; no trust bypass is used.

Deletion intentionally removes display access rather than erasing content from
SQLite. Archives remain beyond ordinary retention until explicitly restored or
deleted. This is not a privacy-erasure feature. The existing bulk data-reset
operation is outside the new per-record history controls.

The package uses an existing Apple Development identity and is not notarized.
The running installed application remains the previous version until the user
quits and installs the delivered package. Native Dock close/reopen, first launch
and real-provider playback are not claimed as tested on the new installed build.
