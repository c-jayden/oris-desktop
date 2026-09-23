# ORIS Desktop

A macOS menu-bar inbox and voice companion built with Tauri 2, Rust, React,
TypeScript, Tailwind CSS v4, and shadcn/ui. It accepts desktop notifications,
read-only IMAP mail, webhooks, and exact-speech requests. One persistent queue
controls MiniMax synthesis and local playback.

The backend groups app workflows, data types, storage, external integrations,
and system features into separate modules. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
for the folder map and the path a message takes through the code.

**Status:** local acceptance is in progress. Frontend type/lint checks, focused
mocked UI tests, Rust compilation and the pronunciation request test have passed.
The camera preview and enrollment changes still need real-device acceptance;
automated checks do not open a camera or call real accounts. Rebuild the app
after native changes instead of opening an older scaffold binary.

## First use

Requirements: Apple Silicon Mac, macOS 26+, Xcode command-line tools, CMake,
Python 3, Rust 1.95+, Node compatible with Vite 8, and pnpm 12.

1. Fill the already-created, gitignored `.env`. `.env.example` documents the
   settings. MiniMax is sufficient for manual speech; summary AI and IMAP are
   optional. No existing application credentials are copied automatically.
2. Install frontend dependencies, then start:

```bash
pnpm install --frozen-lockfile
pnpm tauri dev
```

The project Tauri wrapper uses an existing signing certificate for macOS dev
executables and packaged builds. It selects the single Apple Development identity,
or a name/hash supplied in the shell through `ORIS_DEV_SIGNING_IDENTITY` or
`APPLE_SIGNING_IDENTITY`. Restart the dev command once after adopting this wrapper.
Background Keychain reads stay silent; use the recovery button in settings if an
existing item needs authorization. See [the interaction review](docs/UX_REVIEW.md)
for signing boundaries and the configuration changes.

This machine now uses Homebrew `opencv@4` 4.14.0. Its native dependency check
passes; a separate native preparation is no longer required here. On another
machine, install `opencv@4`, or run `pnpm native:prepare` to build pinned OpenCV
sources inside the ignored `.native-build/` directory without changing Homebrew.
Build priority is `ORIS_OPENCV_PREFIX`, the prepared project prefix, versioned
`opencv@4`, then an unversioned system prefix. Only OpenCV 4.x installations
whose architecture, minimum OS and full library closure validate are accepted.

3. Complete the required permission screen first: camera, Accessibility, Input
   Monitoring, and Full Disk Access. The main workspace and background services
   remain gated until all four checks pass. Then configure speech and sources,
   enroll one owner profile, and test speech.
4. Closing the window keeps ORIS in the menu bar. Quit stops background work.

For a packaged app, place `.env` at
`~/Library/Application Support/com.jaydenh.oris/.env`, or launch with
`ORIS_ENV_FILE=/absolute/path/to/.env`. Secrets are never bundled. Environment
settings load at startup and take precedence over Keychain. Restart after edits.

## Behavior

- Normal events batch five seconds per source/conversation. Exact speech and
  urgent events enqueue immediately without preempting audio already playing.
- Include/exclude keywords apply before summaries and actions; exclusions win.
  Filtered originals remain visible. Urgent keywords promote selected events.
- Automatic speech requires unlocked presence and a valid owner cache, lasting
  30–300 seconds (default five minutes). Continuous input or short typing pauses
  neither re-open the camera nor extend that deadline. Confirmed absence follows
  the configured away interval (default 60 seconds); returning human input can
  trigger an earlier check. Private speech additionally verifies identity immediately
  before starting prepared, paused audio.
- Lock/sleep callbacks immediately revoke the audio generation. Observed absence,
  other faces or identity failures invalidate grants. Interrupted speech may
  restart from the beginning after the gate is restored.
- Camera failures hold automatic speech. Explicit local manual play grants only
  the chosen task while unlocked; private content requires confirmation. HTTP
  cannot request this bypass, and locking revokes it. Manual play still requires
  the initial system permissions; denied/revoked permissions return to setup.
- Playback completion and user handling are independent. Replaying a handled
  message creates a separate speech request without reopening the original.
- Restarted unfinished playback is interrupted, never automatically replayed.
  API acceptance means persisted, not spoken or heard.

## Integrations

### MiniMax

Defaults: `speech-2.8-hd`, `Chinese (Mandarin)_Gentleman`, speed `1.2`, pitch `-1`.
Voice settings include a pronunciation dictionary, one `word/reading` rule per
line. The default `ORIS/Oris` is sent as MiniMax `pronunciation_dict.tone`.
Save the settings before testing the voice. Clear the field to disable it.
Supply `ORIS_MINIMAX_API_KEY`. The China endpoint is in `.env.example`. MP3,
provider business status and completion are checked before playback. Provider
error bodies and supplied keys are not logged.

### Summary AI

Supply `ORIS_SUMMARY_BASE_URL`, `ORIS_SUMMARY_MODEL`, `ORIS_SUMMARY_API_KEY`.
The URL may end at `/v1` or `/chat/completions`. Enable summaries per source.
Original content is data, and parsed summaries must reference actual input event
IDs. Failed summaries remain visible for retry; there is no unexpected fallback
to reading a whole email aloud.

### IMAP

Fill `.env` IMAP values and set `ORIS_IMAP_ENABLED=true`, or add an account in
Connections. Implicit TLS only (usually port 993). The first connection establishes
a new-mail baseline, without announcing old mail. Later polls use a connection /
mailbox fingerprint, UIDVALIDITY and UID. IDLE wakes polling early when supported;
otherwise the interval is 60 seconds.

EXAMINE and BODY.PEEK preserve unread flags. Attachments are not downloaded and
only bounded text parts are parsed. UIDVALIDITY changes establish a new baseline
with a warning. Disable duplicate email-client notification sources if necessary.

### Notifications and camera

Notifications use read-only consistent SQLite snapshots plus visible Accessibility
banners. Full coverage normally needs Full Disk Access and Accessibility. Enable
individual application sources separately. Unknown schemas and unavailable
permissions show actual errors. Unidentifiable AX sources are marked unknown.
Universal cross-app coverage is not promised.

YuNet and SFace run locally on CPU. A capture collects up to eight fresh frames,
with at least three usable samples and a usable face near the end of the burst.
All usable identity samples must match an enrolled owner pose. Multiple faces
stop the check. Owner features are stored in Keychain; raw images are not saved
or uploaded.
Presence settings include a camera selector and an explicit Test camera button.
The live preview and enrollment share the selected native camera session. Closing
the preview/page/window, locking, or losing its heartbeat stops preview. A missing
selected device fails visibly instead of switching to another camera.
Detection tries smaller/full-scale views, luminance enhancement and limited
in-plane rotation fallback. Detection confidence and owner similarity remain
separate; the owner threshold is not reduced. Each face is aligned before feature
extraction. These steps cannot recover facial detail hidden by darkness or an
extreme viewing angle.
Enroll in the usual camera position and sitting posture. The presence page can
then add up to five pose groups, including the everyday view from a low-mounted
camera. Hold one pose per capture. A new pose must still match the saved owner;
old single-pose profiles remain readable. Models are cached in the process.
Settings show actual verification duration. The six-second frame wait does not
include camera startup or model inference, so it is not an end-to-end timeout.
This is a convenience presence signal, not Face ID, liveness authentication, or
an anti-spoofing guarantee. Input timing alone cannot reliably distinguish human,
software-generated and hardware-generated activity.

Permissions are checked from the running app. Full Disk Access has no public
general status API, so ORIS verifies read-only access to protected storage without
reading its contents. An unknown result remains on setup with an explanation;
missing notification files or unsupported schemas do not prove permission denial.
Camera capture only starts on an explicit enrollment/check or enabled presence
schedule, not as a side effect of granting camera permission.

### Fixed scripts

Rules select an absolute executable, fixed arguments, optional source and event:
`message.received`, `summary.ready`, `speech.completed`, `presence.returned`.
Input is JSON on stdin, never a shell command. Credentials are not copied to
child environments. Time/output limits and process-group termination bound
execution; at most two scripts run concurrently. Results are recorded.

## Local API

Default: `http://127.0.0.1:17653`. Optional `0.0.0.0` binding is configurable;
HTTPS and remote tunnels are user-managed. Every route, including health,
requires a source Bearer token. Browser-origin requests are rejected in v1.

Create and enable a webhook source in Connections, or set a token of at least
32 characters in `ORIS_LOCAL_API_TOKEN`. Tokens are source-scoped; only hashes
are stored in SQLite. Request content cannot impersonate a source or lower its
privacy policy.

```bash
curl http://127.0.0.1:17653/v1/speak \
  -H "Authorization: Bearer YOUR_SOURCE_TOKEN" \
  -H 'Content-Type: application/json' \
  -H 'Idempotency-Key: first-example' \
  -d '{"text":"先生，部署已完成。","priority":"normal","ttl_seconds":3600}'

curl http://127.0.0.1:17653/v1/events \
  -H "Authorization: Bearer YOUR_SOURCE_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"event_id":"build-123","title":"部署完成","body":"预览环境已更新。","conversation_id":"project-a","sensitivity":"private"}'
```

Both return `202 {"job_id":"...","status":"..."}` after committing. Use
`GET /v1/jobs/{id}` and `POST /v1/jobs/{id}/cancel` with the same source token.
Wrong-source jobs return 404. Same idempotency key/body returns the original job;
changed content returns 409. Text is limited to 10,000 characters and requests
to 256 KB. Automatic expiry defaults to 24 hours, capped at seven days.

## Validation and packaging — run when ready

```bash
pnpm lint
pnpm typecheck
pnpm test
cargo test --manifest-path src-tauri/Cargo.toml
pnpm tauri build
```

The app and DMG bundle models, native libraries and licenses. Runtime does not
require Homebrew. Configure Apple signing credentials before trusted distribution;
notarization and automatic updates are not configured in this source-only delivery.

See [docs/ACCEPTANCE.md](docs/ACCEPTANCE.md) for the morning checklist and
[docs/IMPLEMENTATION_STATUS.md](docs/IMPLEMENTATION_STATUS.md) for verification limits.
