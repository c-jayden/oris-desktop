# Morning acceptance

## Preparation

1. Fill .env. MiniMax is needed for speech; summary AI and IMAP are optional.
2. Run pnpm install --frozen-lockfile. This machine uses repaired Homebrew
   opencv@4 automatically. On another machine, install opencv@4 or run
   pnpm native:prepare first.
3. Run the static/unit checks in README, then pnpm tauri dev.
4. Confirm the new permission screen/workspace appears, not an old scaffold executable.
5. During development, native library copies and signing files must not trigger
   repeated rebuilds. `src-tauri/.taurignore` excludes generated output; real
   Rust/Swift/C++ source files remain watched. Restart `tauri dev` after changing
   watcher rules. Native staging uses the system temporary directory.

## Required permission setup

Use an app bundle for system permission acceptance. `pnpm tauri dev` starts the
binary through a terminal; macOS may attribute its permission requests to that
terminal instead of ORIS. Stop the dev command and quit any old ORIS instance,
then build a current debug app:

```bash
pnpm tauri build --debug --bundles app
open "src-tauri/target/debug/bundle/macos/ORIS Desktop.app"
```

Launch the `.app` through Finder or `open`, not its `Contents/MacOS` executable.
Check the app name shown by macOS before granting access. Local ad-hoc signing
may require fresh approval after a rebuild; it does not provide a stable release
signing identity. Do not reset unrelated apps' system permissions.

Input monitoring reports effective event-listening access, not the state of an
independent checkbox in System Settings. Accessibility can already provide this
access, so ORIS shows that row as ready without requiring a second grant. The
native preflight must still return true; the UI does not guess access from the
Accessibility switch alone.

- Before the four required access checks pass, no inbox navigation, player or bypass button
  is available. API, automatic camera checks, mail, notification capture and
  summary processing must wait too.
- Grant camera, Accessibility and Full Disk Access as needed. Request Input
  Monitoring only when listening access is still unavailable; returning from
  System Settings refreshes the live checks.
- Unknown or unavailable checks must explain the limitation, not show a false
  grant. An empty notification database must not be treated as denied permission.
- Granting camera access alone does not start capture. No microphone or screen
  recording grant is requested. Reopen ORIS if macOS requires it for a grant.
- Revoke a permission after setup: return to the permission screen and stop
  playback/background processing. Regrant and confirm recovery.

## First voice loop

- Add synthetic exact speech with presence disabled: it must wait with a reason.
- Manually confirm that private task, listen for the selected voice/1.2/-1.
- Pause/resume/stop/replay. Replaying a handled item must leave its original handled.
- Close and reopen the main window; the menu bar and queue remain available.

## Identity and system events

- In Settings > Presence and identity, refresh the camera list and select the
  intended device. Preview must stay off until Test camera is clicked.
- Confirm that the live picture is from that device, then enroll. Preview and
  enrollment share one native camera session; enrollment still takes fresh frames.
- Stop preview, leave the page, hide the window and lock the Mac: preview must
  close. A missing heartbeat also closes it. Device disconnect must clear a
  frozen image and show an actionable error, without selecting another camera.
- An enrollment failure must show a Chinese reason and must not report success.
- Test both normal light and the actual dim desk setup. Capture counts, detected
  faces and usable samples must be reported separately. Missed detections may be
  skipped, but at least three usable frames and a recent face are required.
- Enroll in the everyday sitting posture with the camera in its normal position.
  Add small left/right and chin-up/down variations as separate pose groups.
  Each added group must match the existing owner; reject a stranger and preserve
  the old profile. Check the five-group limit and legacy single-pose loading.
- Check a tilted head separately from a low-mounted camera: 2D rotation is not
  a substitute for real 3D pose acceptance. Extreme/occluded views should explain
  that the face is unusable instead of granting identity.
- Grant camera access and enroll yourself alone. Test owner, absent, stranger,
  multiple people, expired cache and occupied/disconnected camera.
- Ordinary output uses a valid cache; private output requires a fresh check.
- Set a 30-second identity duration. Continuous typing and short pauses must not
  repeatedly open the camera or renew identity; expiry triggers a fresh check.
- Confirm absence uses the configured away interval, not the 15-second error
  retry. Returning input can trigger earlier; synthetic input never grants identity.
- Record the first and later verification durations shown in settings. Compare
  lighting/angles without asserting a measured speed or accuracy in advance.
- Lock/sleep during synthesis and playback: no delayed sound may start.
- During verification, pause/cancel/mark handled/disable the source/enable quiet:
  none may be overridden by the late result.
- Camera failure holds automatic speech. Unlocked manual confirmation releases
  one task only; locking revokes it.
- Scripted movement must never grant identity on its own.

## Pronunciation

- Settings > Voice includes one pronunciation rule per line, in `word/reading`
  form. `ORIS/Oris` is the default. Save before using the speech sample.
- The MiniMax request must contain `pronunciation_dict.tone`; clearing the rules
  must omit that optional field. Saved message originals must remain unchanged.
- Audition the actual voice to confirm the provider applies the desired reading;
  request-shape tests do not establish pronunciation quality.

## API and queue

- Reject missing/disabled tokens; reject querying/cancelling another source's job.
- Same key/body produces one job; changed body conflicts; browser origins reject.
- Restart queued work: preserved. Restart mid-play: interrupted, not completed.
- Normal same-conversation events merge for five seconds with both originals.
- Urgent jobs enqueue immediately without cutting off current sound.
- Keyword exclusions preserve a skipped original; urgent keywords still obey gates.

## Real inputs and recovery

- Send synthetic notifications after granting access and enabling a test source.
- Test title-only, identical repeated notices, AX/DB duplicates, a backlog above
  500 records, unsupported schemas and revoked permissions.
- IMAP starts with a new-mail baseline, never marks read or downloads attachments.
- Reconnect and switch mailboxes: old results cannot overwrite new cursors or IDs.
- Fail summary/TTS/network: preserve the message, show error, allow explicit retry.
- Use harmless scripts to check JSON stdin, timeout, output bounds and exit status.

## Visual and distribution checks

- Inspect light/dark, narrow width, long Chinese text, keyboard navigation, empty
  states, onboarding recovery and audio-device changes.
- Build app/DMG, inspect library/model licenses, and test on a clean supported Mac.
- Every unchecked item remains pending; source review does not replace these checks.

## Foreground identity refresh

With enrollment, permissions, and presence detection enabled, focus the ORIS
window or open its menu-bar menu while identity is unknown, away, or expired.
Verify that one identity check starts without waiting for the away poll interval.
A valid present-owner cache should not reopen the camera. Duplicate activation,
focus, and menu events within three seconds should coalesce; locked state,
missing permissions, blocked Keychain access, and active camera work must not
be bypassed. This path does not infer gender or change the user's salutation.
