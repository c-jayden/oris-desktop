# SMS source implementation checklist

- [x] Preserve the approved native code alert design and real clipboard-result states.
- [x] Commit the previously delivered baseline separately from the approved visual change.
- [x] Verify the platform boundary: Apple provides no public macOS SMS-reading API. Local metadata-only probing was denied by system authorization; no message bodies or sender IDs were queried.
- [x] Add an explicitly enabled, read-only Messages database adapter with schema/permission diagnostics and a current-watermark baseline.
- [x] Exclude outgoing messages, iMessage, old sync backfill, unsupported services/formats and private-message candidates before AI.
- [x] Add durable per-message claims, conservative service classification, exact-evidence code validation and no-code speech routing.
- [x] Apply user exclusions before AI or any notification/clipboard side effect; default exclusions remain empty.
- [x] Add SMS settings, permissions/settings entry, clear service coverage, read status and source enable/disable controls.
- [x] Explain Messages-notification duplication without fuzzy deletion or automatically enabling capture.
- [x] Verify isolated SQLite fixtures, policy/service mocks, queue/clipboard boundaries and browser/native rendering.
- [x] Commit each complete, verified feature separately, without push, credentials or user messages.
- [ ] Freeze and build one combined Mac delivery; verify signatures, dependencies, disk image, logo and source identity; clean only unused caches.

Reference: https://developer.apple.com/forums/thread/804040 . The implementation uses an undocumented local storage format, not an official stable API. Users must grant Full Disk Access to the installed ORIS application and separately configure SMS forwarding/iCloud Messages. Development-host access does not prove installed-app access.

Adapter verification: five isolated tests passed, including Foundation-generated attributed-string archives (immutable/mutable, Unicode and long length prefixes), read-only enforcement, watermark resets and pagination. The decoder accepts a bounded known typedstream grammar; unsupported variants are counted rather than heuristically extracted. Ordinary notices are not limited by the five-minute OTP freshness window.

Classification verification: 149 backend tests passed. The synthetic SQLite → mock classifier → durable claim → native payload fixture creates no speech job for codes. Native fake-clipboard tests pass, including SMS cancellation without affecting email, source-policy gating, lock clearing and manual retry. Voice mute/pause/meeting settings intentionally do not suppress visual codes; ordinary service speech retains the existing shared delivery gates.

UI verification: 137 frontend tests passed, including explicit enable/create controls, empty default exclusions, user-word persistence, permission settings entry, and notification overlap handling only after a user action. Browser fixtures verified wide and 820×600 layouts, saved filters, compatibility disclosure and bottom scrolling without horizontal overflow. UI copy describes observable behavior rather than the internal watermark. No real settings or clipboard were changed.
