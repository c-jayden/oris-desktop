# Reminders and delivery reliability

## Behavior

- One-time reminders reuse the durable speech queue. Creation requires content
  and a local date/time; the local control API takes Unix milliseconds.
- Snooze resets only that reminder to ten minutes from now, retaining playback
  history. Completion is explicit, separate from a successful utterance.
- History cleanup preserves reminder records. Retention preserves unhandled
  reminders even after playback. Existing external schedules are unchanged.
- Sleep/shutdown cannot deliver reminders. Overdue reminders remain pending and
  obey presence, mute, lock, meeting protection and quiet hours after resumption.
- macOS reads the default output mute/scalar volume through Core Audio. System
  mute and zero speech volume block manual and automatic delivery. Active speech
  is requeued before completion is recorded when mute is observed. No system
  volume is changed. Fixed-volume digital outputs may not expose volume controls.
- External requests have one Add source entry. Token & examples reads the saved
  credential, verifies its source binding, and never rotates it. This authenticated
  history-protected read is not recorded as a durable operation result. Legacy
  hash-only tokens cannot be recovered and are not automatically replaced.

## SMS failure diagnosis

The live database contained 168 classification failures, two classifications,
226 private/other claims, and one outstanding claim at inspection. Raw messages,
provider outputs and credentials were not added to the report.

The SMS prompt requests an `exclusion` property, but the shared Analysis model
rejects unknown fields. Consequently a conforming SMS response failed parsing
before code delivery. The SMS parser now removes that already-validated envelope
property before using the unchanged strict analysis validator. Both parsers
accept the existing supported JSON code-fence format. Evidence and code expiry
validation remain mandatory. Future failures retain a safe category for the UI;
old counts are preserved and old messages/codes are not replayed.

## Validation

- Headless Rust suite: 438 passed, two opt-in remote tests ignored.
- Desktop all-target Clippy: passed with warnings treated as errors.
- Changed connections, source setup, SMS settings: 30 frontend tests passed.
- Reminder UI: two tests passed.
- Frontend build, lint and translation inventory passed.
- Native code-alert fixture: rendering, clipboard failure/retry, FIFO, dedupe,
  expiry and lock guards passed; real clipboard untouched.
- Browser checks at 1100 × 760 and 820 × 600: reminders and external connections
  checked; no horizontal overflow in the smallest supported window.
- Full frontend suite initially had 277 passes and three failures. Two old label
  expectations were updated and now pass. The remaining pre-existing Inbox test
  expects a manual retry during scheduled AI backoff, contrary to the unchanged
  summary-state policy and its tests. No production retry policy was changed.

Release package and installed acceptance are recorded after packaging. Native
Windows mute detection and physical SMS forwarding are not claimed by these
Mac and synthetic checks.

The delivery claim and the final pre-playback fence recheck `ready_at`. A snooze
that races with queue enumeration cannot authorize playback at the old time.
