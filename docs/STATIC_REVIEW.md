# Source review — 2026-09-26

This pass implemented the approved ORIS redesign and reviewed source only. The
user explicitly prohibited running the application or project checks on this
machine. No tests, type checking, lint, compilation, build, migration, camera,
notification, mail account or speech service was executed. Test changes are
unexecuted source, not evidence of passing behavior.

## Reviewed flows

- Reception remains independent of camera capability and history protection.
  Source tokens, idempotency receipts, mail cursors and push-only API behavior
  remain in the existing ingestion path.
- Keyboard/mouse activity controls presence. Camera checks use the same idle
  interval and reject results superseded by input, system locking or changed
  settings. A completion also compares native idle snapshots to cover input
  not yet seen by the periodic sampler.
- Mute reaches the audio barrier before settings persistence. The latest mute
  intent serializes with an unmute commit. The audio worker checks both mute
  and request generation before preparing or resuming audio.
- History protection uses an optional Argon2id hash. Backend snapshots redact
  message content and configuration while locked; sensitive UI panels unmount.
  A failed refresh cannot leave protected content visible. Password changes,
  profile changes, source settings and automation mutations require an unlocked
  history session; playback and refresh controls remain available.
- Backlog briefings claim original jobs transactionally, freeze their input,
  require exact event coverage, and mark both briefing and originals completed
  only after successful playback. Summary errors retain work for retry.
- Refresh completion belongs to one epoch. A batch is frozen only after that
  refresh finishes or reaches its visible deadline. IMAP IDLE is interrupted
  through the existing worker's socket; error-backoff wakeups are registered
  before their final epoch check.
- Cancellation, expiration, source changes and history clearing maintain
  briefing membership. Crash recovery exposes interrupted work without
  automatically playing it. An unfinished briefing replay retains its original
  job ID; an explicit event-original read creates separate speech.
- Default camera selection is pinned across restarts. Device disappearance
  fails explicitly instead of selecting another camera. Windows preview accepts
  PNG as well as the existing macOS JPEG format.

## Issues corrected during review

The review corrected stale refresh completion, lost refresh wakeups, old unmute
saves overriding new mute requests, late audio preparation after mute, loss of
pause while synthesizing, unfinished briefing replay orphaning members, missing
history guards on automation commands, retained UI contents after a failed
snapshot, accelerator modifier loss and the Windows preview MIME mismatch.

No further definite issue was identified in the final focused pass over those
paths. Source review does not establish compilation, race-free execution or
hardware compatibility.

## Deferred execution and acceptance

Cargo.lock has not been resolved for the new dependencies. Resolve and review
it when execution is authorized, then perform the checks in
[ACCEPTANCE.md](ACCEPTANCE.md). Both frontend and Rust checks remain pending.

Windows 11 x64 native linking, Media Foundation capture, DPAPI storage, session
events and signed NSIS/identity-package installation require real acceptance.
Notification listening must be tested with registered package identity and
explicit OS consent; unpackaged development must continue to report it as
unavailable. No certificate or trust store was changed. Windows meeting
detection is explicitly unsupported and does not block speech. The retained
macOS implementation also needs regression checks for this redesign.
