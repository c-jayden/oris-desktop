# ORIS Desktop

The macOS application now has one independent Service, a CLI, and a GUI client.
See [the code map](docs/ARCHITECTURE.md), [developer checks](docs/DEVELOPMENT.md),
[the accepted delivery](docs/service-refactor/HANDOFF.md), and
[remaining platform and release work](docs/service-refactor/TODO.md).
The installed package predates the final SMS recovery patch and this cleanup.


The desktop voice endpoint for Jayden H's personal assistant, ORIS. It accepts
what the assistant wants to say, selected notifications, new IMAP mail and
authenticated external events. One persistent queue controls MiniMax synthesis
and playback on macOS and Windows.

Built with Tauri 2, Rust, React, TypeScript, Tailwind CSS v4 and shadcn/ui.
See [PRODUCT.md](PRODUCT.md) for the approved behavior and
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the code map.

For a standalone Mac build that coexists with the existing development install,
use `pnpm release:mac`. See [docs/MAC_RELEASE.md](docs/MAC_RELEASE.md) for isolated
data/credentials under `~/.oris`, the separate API port, safe startup migration,
installation and verification limits. The isolated Mac build ignores
`ORIS_ENV_FILE` and reads `~/.oris/.env`; the legacy/default build keeps the
environment lookup described below.

**Current verification boundary — September 26, 2026:** this pass is source edits
and static review only. No tests, compilation, app launches, cameras, live accounts
or providers are run. Historical macOS check results do not validate the new
activity, briefing, history-lock or Windows code. Windows capture, notifications
and packaging remain unaccepted on a real device.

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

The commands below are for a later, separately authorized validation session.
They were not run for the September 26 changes.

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
adapters. These additions have not been compiled or exercised in this pass.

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

### Fixed scripts

Optional rules select a fixed executable and arguments for `message.received`,
`summary.ready`, `speech.completed` or `presence.returned`. Message text is
JSON on stdin, never an executable command. Runs have time/output limits and
visible results. These hooks are not a durable assistant execution engine.

## Local API

Default: `http://127.0.0.1:17653`; optional LAN binding is configurable.
Every route requires a source Bearer token. Browser-origin requests are rejected.
Tokens are source-scoped and stored as hashes. Reception continues while muted,
away or history-locked.

```bash
curl http://127.0.0.1:17653/v1/speak \
  -H "Authorization: Bearer YOUR_SOURCE_TOKEN" \
  -H 'Content-Type: application/json' \
  -H 'Idempotency-Key: first-example' \
  -d '{"text":"The deployment is ready.","ttl_seconds":3600}'

curl http://127.0.0.1:17653/v1/events \
  -H "Authorization: Bearer YOUR_SOURCE_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"event_id":"build-123","title":"Deployment update","body":"The preview is ready.","conversation_id":"project-a"}'
```

Both return `202 {"job_id":"...","status":"..."}` after persistence, not after
speech. Query `GET /v1/jobs/{id}` or cancel through
`POST /v1/jobs/{id}/cancel` with the same source token. Same idempotency key/body
returns the original job; changed content conflicts. Text is limited to 10,000
characters, requests to 256 KB. Default expiry is 24 hours, capped at seven days.

## Later validation and distribution

```bash
pnpm install --frozen-lockfile
pnpm lint
pnpm typecheck
pnpm test
cargo test --manifest-path src-tauri/Cargo.toml
pnpm tauri dev
pnpm tauri build
```

Run the relevant platform preparation first. These are future validation steps,
not reported results. Real speech, timing, camera recognition, permissions,
Windows package registration and installer upgrade/removal need device acceptance.
See [docs/ACCEPTANCE.md](docs/ACCEPTANCE.md) and
[current delivery and deferred work](docs/service-refactor/HANDOFF.md).
