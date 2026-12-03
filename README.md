# ORIS Desktop

A local-first desktop AI message briefing and voice notification assistant built around a single independent Rust Service, a CLI, and a Tauri 2 GUI client.
See [the code map](docs/ARCHITECTURE.md), [developer checks](docs/DEVELOPMENT.md),
[the accepted delivery](docs/service-refactor/HANDOFF.md), and
[remaining platform and release work](docs/service-refactor/TODO.md).

The desktop voice endpoint for Jayden H's personal assistant, ORIS. It accepts
what the assistant wants to say, selected notifications, new IMAP mail and
authenticated external events. One persistent SQLite queue controls AI summarization,
verification-code extraction, MiniMax TTS synthesis, and playback.

Built with Tauri 2, Rust (Axum + SQLite), React, TypeScript, Tailwind CSS v4 and shadcn/ui.
See [PRODUCT.md](PRODUCT.md) for the approved behavior and
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the code map.

For a standalone Mac build that coexists with the existing development install,
use `pnpm release:mac`. See [docs/MAC_RELEASE.md](docs/MAC_RELEASE.md) for isolated
data/credentials under `~/.oris`, the separate API port, safe startup migration,
installation and verification details. The isolated Mac build ignores
`ORIS_ENV_FILE` and reads `~/.oris/.env`; the legacy/default build keeps the
environment lookup described below.

**Platform status:** ORIS officially targets **macOS** and **Windows 10/11 (x64)**. Linux desktop packaging is not officially supported (though the Rust core and pluggable provider/calendar architecture remain portable for community adapters). macOS and Windows share full feature parity across floating non-activating captions, verification-code popups, WASAPI/CoreAudio sensing (mute, built-in speaker vs. headphones, microphone meeting detection, media ducking), camera-in-use & system Focus/DND guards, read-only ICS calendar subscriptions, DPAPI/local credentials, Media Foundation/AVFoundation camera presence, and native notifications.

## Speaking behavior

Choose a mode in Settings:

| Mode | Presence and playback |
| --- | --- |
| Activity | Recent keyboard/mouse activity permits automatic speech; after the configured idle threshold, hold new speech until activity returns. |
| Camera assistance | Activity remains the primary signal. After the idle threshold, a local owner check can confirm continued presence; repeat after the same interval. |
| Manual | Queue messages until an explicit local play or check-and-speak action. |

The default idle threshold is 120 seconds, configurable from 15 to 3,600 seconds.
A camera is optional. Camera failures do not prevent receiving messages or using
activity/manual mode. The former independent identity-cache timeout does not
govern speech.

- Returning or unmuting prepares a briefing of accumulated event messages.
  Original `/v1/speak` requests keep their exact wording.
- Missing or failed summary AI leaves a visible pending item for retry; it never
  causes automatic full-text reading. Original reading is an explicit local action.
- Mute stops sound while reception continues. Lock/sleep also stops sound.
  Quiet schedules and meeting protection can defer automatic speech.
- Global shortcuts and tray actions offer check-and-speak and mute. Checks wake
  current mail/notification collectors; API/webhook sources still await pushes.
- The client history password is optional and independent of speech. A configured
  lock hides message content and protected configuration until password or an
  explicit enrolled-owner camera check succeeds.
- Playback completion does not mean a task was handled or the user heard it.
  Unfinished playback after process restart remains visibly interrupted.

There is no public/private playback distinction or additional cloud-processing
confirmation. Legacy sensitivity fields remain readable for compatibility but
are normalized to `normal`.

## Configuration

`.env.example` documents environment settings. Do not assume a real `.env`
exists in a fresh checkout. MiniMax is sufficient for exact/manual speech;
AI-generated event briefings also require the summary endpoint, model and key.
IMAP accounts are optional. No other application's credentials are copied.

For default/development builds, place configuration in the application's data
directory, or supply `ORIS_ENV_FILE` with an absolute path. On macOS the data
directory is `~/Library/Application Support/com.jaydenh.oris`. Credentials can
also use macOS Keychain or Windows DPAPI-backed local storage. Environment
configuration is loaded at startup and takes precedence; restart after edits.

The standalone Mac release instead uses `~/.oris/config.toml` for ordinary
settings and `~/.oris/.env` for secrets, with GUI saves applied immediately.
Normal use does not access Keychain; legacy release credentials migrate once
with existing authorization, and denied items require explicit retry. Private
files are permission-restricted, not Keychain-encrypted. See
[the standalone release guide](docs/MAC_RELEASE.md).

Permissions are checked by feature. Camera permission belongs to camera
assistance; notification access belongs to collection. No all-permissions screen
blocks the workspace, mail or the API. Closing the main window keeps the tray
process running and locks protected history; Quit stops background work.

## Platform preparation

### macOS

Target: Apple Silicon, macOS 26+, Xcode command-line tools, CMake, Python 3,
Rust 1.95+, a Node version compatible with Vite 8, and pnpm 12.

Use OpenCV 4.x through `ORIS_OPENCV_PREFIX`, the prepared project prefix,
Homebrew `opencv@4`, or the accepted unversioned prefix. The historical Mac
installation used OpenCV 4.14.0; that is not a statement about this Windows host.
`pnpm native:prepare` provides the optional project-local preparation path.

The project Tauri wrapper signs macOS development and packaged binaries with an
existing Apple Development identity, or the explicit `ORIS_DEV_SIGNING_IDENTITY`
/ `APPLE_SIGNING_IDENTITY` value. It does not create certificates or grant
Keychain/system permissions. See [docs/UX_REVIEW.md](docs/UX_REVIEW.md).

### Windows

Target: Windows 11 x64, Visual Studio C++ build tools, Windows SDK with C++/WinRT,
Rust MSVC, CMake, Node and pnpm. Source includes Windows input/session sensing,
DPAPI credentials, native Media Foundation camera capture and notification
adapters (pending on-device acceptance).

API, mail, speech, input sensing and camera code do not require notification
package identity. Windows notification listening additionally needs the signed
external-location identity package and OS consent; an unpackaged launch reports
`package_identity_required`. See
[scripts/windows/README.md](scripts/windows/README.md) for native preparation,
identity packaging and remaining installer acceptance.

## Integrations

### MiniMax and summaries

MiniMax defaults: `speech-2.8-hd`, `Chinese (Mandarin)_Gentleman`, speed `1.2`,
pitch `-1`. Pronunciation uses one `word/reading` rule per line; `ORIS/Oris`
is the default. Original messages are not rewritten by pronunciation rules.

MiniMax credentials are scoped to the destination origin (scheme, host, and
port). Save a key in Voice Settings for each gateway. Changing paths on the
same origin keeps the key, and switching back to a saved origin restores its
credential. Official regional slots migrate to their fixed origins. A legacy
general or custom key migrates only when its saved connection proof matches;
otherwise enter the key for the destination shown in Settings.

For a temporary custom gateway, set `ORIS_MINIMAX_BASE_URL`,
`ORIS_MINIMAX_API_KEY` and `ORIS_MINIMAX_API_KEY_ORIGIN` in the service launch
environment. Set the last variable to the intended gateway origin. Changing
the base URL alone cannot authorize a key for a different host.

Summary AI accepts a compatible base URL ending at `/v1` or
`/chat/completions`. Per-source summaries apply to ordinary events, while
return briefings combine claimed event originals. Responses must cite actual
event IDs; briefing responses must cover every claimed event. A logical briefing
can have multiple bounded segments. Failures preserve originals for retry.

### IMAP and notifications

IMAP uses implicit TLS, EXAMINE and BODY.PEEK. First connection establishes a
new-mail baseline; attachments are not downloaded and unread flags are preserved.
Cursors include the mailbox fingerprint, UIDVALIDITY and UID. Refresh wakes the
single existing worker by interrupting its IDLE socket, not by starting a second
cursor writer.

macOS collection uses supported notification database snapshots and Accessibility
banners. Windows uses notifications retained by the OS listener. Unsupported
adapters, missing permissions and package identity limitations remain visible.
Neither route promises every application's messages or internal chat history.
Avoid enabling both IMAP and the same mail client's notification source if they
produce duplicate alerts.

YuNet/SFace owner comparison runs locally. Preview and enrollment use the selected
camera, do not store raw images, and stop when their session ends. A regular camera
is not Face ID, Windows Hello or a liveness guarantee.

### Reminders and audible playback

The Reminders page manages one-time, daily multi-time and interval plans. Create
manually in the side panel or describe the plan in natural language to the
configured AI. Missing details prompt clarification, and a readable preview
precedes creation. Plans support occurrence counts, end
times, pause/resume and cancellation of future reminders. Each occurrence remains
independently snoozable and completable; speech never establishes task completion.

Schedules and occurrence creation are transactional and survive restarts.
Daily plans retain their IANA timezone; intervals retain their original anchor.
Missed slots do not create a burst of historical speech. Existing external plans
are not imported or changed. Voice replies are not part of this interface.
See [reminder plans and the batch API](docs/REMINDER_PLANS.md) for the shared JSON
contract, including unresolved relative-time anchors and source-scoped deduplication.

On macOS, the default output's mute/zero-volume state blocks automatic and manual
speech, as does zero ORIS speech volume. Muting during playback requeues the
unfinished segment. ORIS never changes system volume. Restoring sound still
respects presence, lock, meeting and quiet-hour rules.

### Fixed scripts

Optional rules select a fixed executable and arguments for `message.received`,
`summary.ready`, `speech.completed` or `presence.returned`. Message text is
JSON on stdin, never an executable command. Runs have time/output limits and
visible results. These hooks are not a durable assistant execution engine.

## Local HTTP API

Default address: `http://127.0.0.1:17653`. Use the actual address shown in
**Connections → External requests**, since an installation can use another port.
The HTTP API is the external integration boundary. GUI/CLI owner commands keep
their existing private local transport; they are not forwarded through HTTP.

### Occasional speech

Use **Add source** to create a reusable integration. **Token & examples** reads
the existing credential without rotating it and can copy a complete speech
example. New external sources start with AI and batching disabled. Enable the
local listener in Connection settings if it is off. Credentials remain private;
legacy hash-only credentials cannot be reconstructed from their hash.

Every route requires a source Bearer token, including health checks.
Browser-origin requests are rejected. Authentication uses token hashes; the
source credential is retained separately in the private local configuration.
No anonymous endpoint is provided. Reception continues while muted, away or
history-locked, but playback still obeys presence, quiet hours and system locks.

```sh
# Set ORIS_HTTP_TOKEN privately; never paste it into a report or repository.
ORIS_HTTP_BASE="http://127.0.0.1:17653"
# Generate once for a NEW logical message. Keep it unchanged when retrying curl.
REQUEST_ID="$(uuidgen)"
curl --fail-with-body "$ORIS_HTTP_BASE/v1/speak" \
  -H "Authorization: Bearer $ORIS_HTTP_TOKEN" \
  -H "Idempotency-Key: $REQUEST_ID" \
  -H 'Content-Type: application/json' \
  --data '{"text":"Code cleanup is complete.","ttl_seconds":3600}'
```

`/v1/speak` preserves the exact text and bypasses event AI/batching. A `202`
response with `job_id` confirms persistence, not audio completion. Query the ID
with the same source token:

```sh
curl --fail-with-body "$ORIS_HTTP_BASE/v1/jobs/$JOB_ID" \
  -H "Authorization: Bearer $ORIS_HTTP_TOKEN"
curl --fail-with-body -X POST "$ORIS_HTTP_BASE/v1/jobs/$JOB_ID/cancel" \
  -H "Authorization: Bearer $ORIS_HTTP_TOKEN"
```

The response retains `job_id`, `status`, `wait_reason`, `error`, `handled`,
`created_at` and `updated_at`, and includes `expires_at`, `playback_completed`,
`completed_at` and `playback_history`. Times are Unix milliseconds.
`playback_completed: true` and `completed_at` report a saved successful playback;
an earlier unknown history is explicitly marked in `playback_history`.
Cancellation covers buffered, preparing and queued work and prevents late AI
results from reviving it. It cannot undo scripts or other effects that already ran.
It cancels the whole returned batch ID when requests
were combined. A completed/expired/skipped job remains terminal; cancellation
returns its actual status and `cancelled: false` instead of rewriting history.
Records can become unavailable after configured history retention.

### Long-term integrations

Create a dedicated source when a tool needs its own credentials, filters or AI
policy. Post structured content to `/v1/events` with a stable `event_id` derived
from the caller's event, and optionally a `conversation_id`. It is queued for
source-controlled organization; disabling AI retains it without automatically
reading the raw body. Newly created sources default to batching off. Explicitly
disabling batching also disables legacy conversation merging. Older sources
with no saved batching flag retain their legacy global merge-window behavior.

Use either `Idempotency-Key` or `event_id` consistently. The header takes
precedence if both are supplied. Retrying the same source, ID and payload returns
the original job; changing content with the same ID returns `409`. Use a new ID
for a new event, not a fixed example ID for every request. An uncertain HTTP
outcome is a retry of the same intent, not a reason to generate another ID.

Text is limited to 10,000 characters and requests to 256 KB. TTL defaults to
24 hours and finite values are capped at seven days; explicit `null` retains
the existing no-expiry behavior. Combined requests use the earliest finite
member expiry, including repeated content. The whole batch expires at that
point, before preparation or playback; originals remain subject to history
retention. A newly arriving request does not revive an expired batch.

See [Codex hook variants](docs/CODEX_HOOK.md) for the distinction between exact
completion notices and integrations that forward content for AI organization.

## Development, testing and distribution

```bash
pnpm install --frozen-lockfile
pnpm check
pnpm lint:rust
python3 scripts/cargo-low-disk.py test --no-default-features --features isolated-release --lib
# Use a disposable Service dataset for GUI development.
ORIS_SERVICE_DATA_DIR=/absolute/fixture pnpm tauri dev --features isolated-release
pnpm tauri build --features isolated-release
```

Run the relevant platform preparation first. Real speech, timing, camera recognition,
permissions, Windows package registration and installer upgrade/removal require
on-device acceptance.
See [docs/ACCEPTANCE.md](docs/ACCEPTANCE.md) and
[current delivery and deferred work](docs/service-refactor/HANDOFF.md).
