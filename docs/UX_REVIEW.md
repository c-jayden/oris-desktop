# Desktop interaction review

## Changes

| Surface | Finding | Resolution |
| --- | --- | --- |
| Keychain identity | Background checks reread decrypted data every second and mapped errors to no enrollment | Session cache includes errors; read failures have a separate state and an explicit recovery action |
| API and mail credentials | Status refresh could trigger legacy Keychain authorization | All local Keychain calls use one serialized native bridge; background reads disable interaction and cache results |
| Development builds | Ad-hoc identity changes on every rebuild | The project Tauri wrapper signs the executable with an existing development certificate and a stable identifier before launch |
| Packaged builds | Build signing was optional | The same wrapper selects an existing identity for Tauri build; an explicit identity can override it |
| Voice settings | Users saw a raw ID even for the standard voice | Default voice is a named choice; a custom ID is shown only when selected; service/model fields are advanced |
| Automations | Users had to type an absolute executable path | Native file chooser with automatic initial rule name; optional manual path/arguments/timeout remain in advanced settings |
| Automations | UI accepted 300 seconds but backend accepted 120 | Both now use 120; saving also checks that the file exists and is executable |
| Automations | Source selection was shown for a presence-only trigger | Irrelevant source control is hidden |
| Busy buttons | Adding a spinner changed button width | Spinner overlays a retained content slot; labels remain accessible |
| Mail environment setup | Frontend accepted names rejected by backend | Variable names require the documented ORIS_ prefix |
| Notifications, onboarding, audition | Prior review found technical inputs and false completion | See ONBOARDING_REVIEW.md for the implemented app picker and evidence-based checks |

## Reviewed and retained

- Inbox/history: per-action progress, private-message confirmation, handling separate from playback.
- Source editors: explicit opt-in for cloud summaries; privacy controls and filters remain optional.
- Access tokens: one-time reveal, copy, and rotation confirmation are necessary. Tokens are not shown later.
- Camera: choose device, test preview, enrollment and verification are separate actions.
- Quiet hours/presence intervals: values are user preferences and cannot be inferred reliably.
- Summary service: custom base URL/model are required by the supported compatible API workflow.
- Permissions: the gate, refresh, and system settings links are necessary OS interactions.
- Data removal and script enabling: explicit user control is retained because these have consequences.

## Signing and acceptance

Restart the dev command once with `pnpm tauri dev` to adopt the wrapper. A running old process does not acquire the new signer automatically. `pnpm tauri build` also uses the wrapper. Calling `pnpm exec tauri` directly bypasses it.

The wrapper uses the single available Apple Development identity, or the certificate name/hash from the shell variable `ORIS_DEV_SIGNING_IDENTITY` / `APPLE_SIGNING_IDENTITY`. With multiple identities it stops instead of guessing. No private key is exported and no Keychain ACL is weakened.

The first transition from the old ad-hoc binary to the signed binary can require a one-time approval for existing items. Use the explicit recovery button, then approve the system prompt personally. Certificate private-key access may also require the user's approval on the first signing run. Stable signing does not guarantee that every unrelated OS permission survives a signing-channel change.

Signing workflow tests use stub executables, not the user's private key. Real signing and system authorization are left to the user's next launch. Local developer signing is not notarization or a public release pipeline.
