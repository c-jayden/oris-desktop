# Desktop interaction review

## Current product direction

ORIS is an assistant voice endpoint. The primary flow is receiving information
and speaking when the user is present, with history available for review and
recovery. Settings should explain why speech is waiting and let the user resume
it without forcing unrelated setup.

| Surface | Current contract |
| --- | --- |
| First run | Voice and one useful source can be configured without a camera or notification permission |
| Presence | Keyboard/mouse activity is primary; the idle interval is configurable; camera assistance is optional |
| Camera | Device selection, preview, enrollment and verification are explicit feature actions |
| Mute | Stops current sound immediately and retains incoming work for a later briefing |
| Return/unmute | Event backlog becomes a persisted briefing; exact assistant speech remains separate |
| Summary failure | Keeps the briefing pending and exposes retry; original event playback requires an explicit action |
| History | Optional password or explicit enrolled-owner check unlocks history; reception and speech use independent policy |
| Sources | Filters and summary preferences remain useful; no private/public selector or extra AI disclosure confirmation |
| Permissions | Explain only the affected capability; an unavailable listener or camera does not disable unrelated features |
| Global shortcuts | User-configured refresh-and-speak and mute controls report registration/refresh failures |
| Message actions | Handling stays separate from playback; original playback does not consume pending briefing members |

The UI and backend retain old sensitivity fields only for compatibility. These
fields must not reappear as user-facing speech classes. AI providers may receive
content for the configured summary and speech functions.

## Retained interaction improvements

Earlier source refinements remain relevant:

| Surface | Resolution |
| --- | --- |
| macOS Keychain identity | Cache session reads and errors; expose read failures separately from missing enrollment and provide explicit recovery |
| API and mail credentials | Serialize native credential access; background reads disable interaction and cache results |
| macOS development/build signing | Select a stable existing identity through the project Tauri wrapper |
| Voice settings | Present the default voice by name; show custom IDs and service/model options only when needed |
| Automations | Use a native executable picker, an initial rule name and optional advanced arguments/timeout |
| Automation validation | Keep the timeout limit at 120 seconds and validate the executable when saving |
| Automation triggers | Hide irrelevant source selectors for presence-only triggers |
| Busy buttons | Overlay the spinner in a retained content slot to prevent width changes |
| Mail environment setup | Require the documented `ORIS_` prefix consistently |
| Onboarding and audition | Report observed evidence rather than treating a saved form as a successful connection or playback |

Token creation still uses one-time reveal and explicit rotation; deletion and
script enabling remain deliberate actions. Scripts use configured fixed
executables, never generated commands from message content.

## macOS signing boundary

The existing project wrapper for `pnpm tauri dev` and `pnpm tauri build` selects
the single available Apple Development identity, or an explicit
`ORIS_DEV_SIGNING_IDENTITY` / `APPLE_SIGNING_IDENTITY`. With multiple identities
it stops rather than guessing. Calling `pnpm exec tauri` directly bypasses the
wrapper. An already running process does not acquire a new signer.

No private key is exported and no Keychain ACL is weakened. A first transition
from an ad-hoc binary may require the user's one-time approval for existing
items; certificate-key access can also require approval. Stable signing does
not establish notarization or guarantee every OS permission survives a signing
change.

Historical signing tests used stubs rather than the user's private key. Windows
has a separate intended identity-package workflow described in
[Windows packaging notes](../scripts/windows/README.md).

## Current verification boundary

The September 26 changes received source edits and static review only, as the
user requested. No test, compiler, build, app or browser was run. Previous
mocked UI and signing checks are historical evidence for the earlier version,
not acceptance of the current Windows UI or revised queue behavior.
