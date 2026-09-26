# Pending acceptance for the activity and briefing redesign

This is a future checklist. The current September 26 instruction permits source
edits and static review only: do not execute these checks, builds, applications,
cameras, account connections or provider requests in this pass. Historical
macOS results are recorded separately and do not count as acceptance here.

## Preparation

- Prepare a test installation with explicit test credentials. MiniMax is needed
  for speech; summary AI is needed for event briefings. IMAP remains optional.
- Follow the relevant macOS or Windows native preparation instructions in README.
- In a later authorized session, run the static/unit checks, then build the
  current app rather than launching an old binary.
- For macOS permission acceptance, use the bundled app so permission attribution
  is attached to the intended app identity. Do not reset unrelated permissions.
- For Windows, separately validate unpackaged operation and the signed identity
  package/installer path documented in scripts/windows/README.md.

## No-camera first run

- Enter the workspace without camera, notification or mailbox permission.
- Configure speech and one API source, submit exact text and confirm playback
  with recent input. Camera absence must not block API acceptance or mail.
- Deny optional camera/notification permission; unrelated features still work.
- Select manual mode and verify incoming messages remain queued until an
  explicit local play or check-and-speak action.
- Confirm no public/private selector or extra sensitive-message confirmation
  remains. Legacy API sensitivity values must not change behavior.

## Presence and camera assistance

- Set idle threshold T, including minimum, default 120 seconds and maximum.
- With camera assistance off, remain idle beyond T: mark away and hold sound.
  New keyboard/mouse activity returns to present and triggers one recovery batch.
- Repeated input while present must not recreate the same briefing.
- Enable camera assistance: recent input does not start repeated camera captures.
  At T, verify the owner; a successful result permits continued presence and
  schedules the next check after the same interval while input remains idle.
- Test absent/other/multiple faces, camera busy, denial and disconnect. Report the
  actual outcome; recent keyboard/mouse input still drives availability.
- A late camera result must not undo a system lock, newer input or changed settings.
- Select a device, preview, enroll and add supported poses. Closing preview,
  hiding the window, locking or losing its lease stops capture.
- Validate normal/dim lighting and actual desk angles without weakening matching
  thresholds or claiming recognition accuracy from synthetic samples.

## Mute, interruption and restoration

- Mute during queued work, summary generation, TTS, audio preparation and playback.
  No late result may start sound; originals and unfinished work remain saved.
- Unmute while present: prepare accumulated events once, preserving exact-speech
  wording. Unmute while away: wait until return.
- Test overlapping blockers: mute plus away, quiet schedule plus lock, and meeting
  protection. Clearing only one blocker must not accidentally start automatic sound.
- Lock/sleep during each asynchronous stage. Resume only after system unlock and
  the selected mode's conditions.
- Pause during TTS and playback. A late result must preserve explicit user pause.
- Restart during claim, summary and playback. Completed jobs do not replay;
  in-flight audio remains visibly interrupted. Retrying an unfinished briefing
  must consume its original members when it finally completes.

## Recovery briefings and exact speech

- Accumulate multiple sources/conversations and more than 50 events. One recovery
  episode may have multiple bounded segments, with every original linked.
- New arrivals during summary generation do not mutate the claimed input.
- Repeated return/unmute/check events do not claim the same original twice.
- Exact `/v1/speak` text never enters a summary or gets rewritten.
- Block/fail a summary while an exact speech job is ready: exact speech still runs
  when its playback conditions permit.
- Missing summary configuration, provider errors, incomplete coverage and network
  failures leave pending retry state; they must not trigger raw-text fallback.
- Explicit `play_original` applies to an original event and creates an independent
  exact-speech job. It does not silently complete the original briefing.
- Cancel a member, disable a source or expire an event during summary/TTS. The
  stale briefing cannot play; valid remaining messages can be regrouped.
- Explicitly skip/cancel a briefing: it and its members must not immediately
  reappear as a new briefing.
- Completing audio does not set business handling. History retention cannot
  remove originals or retry receipts needed by unfinished work.

## Refresh and shortcuts

- Register each shortcut, change it, clear it, and report conflicts without losing
  the previous working binding. Holding a key must not toggle mute repeatedly.
- Check while the window is hidden or history is locked. Refreshing must preserve
  history protection and current mute.
- Repeated checks coalesce. Each source has visible completion or failure;
  unsupported notification access must not silently count as a successful fetch.
- A refresh interrupts real IMAP IDLE, awaits exit, then polls with the existing
  cursor. No second per-source poll/cursor writer is started.
- Refresh during an existing poll schedules the new epoch's check. Old results
  cannot clear the new request's pending state.
- No-IDLE fallback and error backoff respond to refresh. One failed source does
  not block others indefinitely.
- API/webhook sources report that they await pushes; they cannot fetch an
  upstream assistant or application.
- Manual check captures only that batch. Later unrelated messages do not inherit
  a lingering manual speech grant.

## Optional history protection

- With no password configured, there is no mandatory history-unlock step.
- Set a password; close/reopen, leave and system-lock the client. Protected content
  is redacted by Rust, not only covered by a frontend overlay.
- Wrong-password attempts fail; successful unlock restores the client.
- Explicit owner-camera unlock uses a fresh result and rejects a stale result
  after relocking. Password protection has no effect on automatic speech.
- Configure/change/remove a password while an async verification is in progress:
  stale results cannot overwrite a newer lock state.
- No password/hash is returned in snapshots or provider requests.

## Inputs, platform support and distribution

- API rejects missing/disabled tokens and wrong-source queries/cancellation.
  Same idempotency key/body yields one original; changed content conflicts.
- IMAP starts at a new-mail baseline, preserves unread flags, and avoids attachment
  downloads. UIDVALIDITY/mailbox changes remain isolated.
- Test retained notifications, title-only events, duplicate deliveries, revoked
  permissions and unsupported source schemas. Neither platform promises all
  application-internal messages.
- On Windows, test input idle, session lock/unlock, sleep/return, DPAPI credentials,
  selected Media Foundation camera capture and disconnect.
- An unpackaged Windows app reports missing notification identity while API,
  speech and other supported features remain usable. Validate signed package
  registration, capability declaration, consent/denial/revocation, upgrade and
  uninstall on a clean Windows 11 x64 machine.
- Test light/dark layouts, long Chinese text, keyboard focus, waiting/error states,
  audio-device changes and missing WebView2 on Windows.
- Audition actual pronunciation and voice; request-shape tests cannot establish
  sound quality. Confirm licenses and signing on final platform bundles.

Every item remains pending until its result is explicitly recorded. Static
source inspection is not a substitute for compilation or device acceptance.
