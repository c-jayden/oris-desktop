# SMS and native code alerts — acceptance

## Implemented behavior

| Requirement | Implementation and evidence |
| --- | --- |
| Approved code alert | Existing ORIS pixel-ring asset, 384×192-point baseline, centered purpose/code/copy group, truthful success/failure, manual retry and close. Native fixture covers 4–10 characters, long sources, narrow geometry, FIFO and lock clearing. |
| Read-only Mac source | Fixed local Messages path, read-only SQLite connection and query-only enforcement. Metadata/schema diagnostics distinguish denied permission, absent storage, unsupported schema and read errors. No writes to Messages, read-state changes, sends, AppleScript scraping or TCC bypass. |
| New messages only | Initial enable/re-enable establishes a current row boundary. The last fully drained observation suppresses older sync backfill, with ten minutes of forwarding-latency tolerance, while preserving messages received during sleep. Pagination retains its floor until drained. Database replacement/reset establishes a fresh baseline. |
| SMS/MMS/RCS scope | Only incoming rows with exact SMS or RCS service values are candidates; SMS may represent the text portion of a carrier MMS. A literal MMS/unknown service is not assumed equivalent. iMessage, outgoing records and pre-boundary bodies are not fetched. |
| Modern body representations | Plain text and bounded known NSAttributedString/NSMutableAttributedString typedstream root-string encodings are supported. Foundation-generated synthetic fixtures verify Unicode, long byte-length prefixes and mutable strings. Unknown classes, malformed data and attachment placeholders fail closed and increment unsupported counts. No unsafe Objective-C object deserialization or printable-text guessing. |
| Service candidates | Short numeric service numbers, 106-prefix service numbers, bounded alphanumeric carrier sender IDs, or literal bracketed signatures. Ordinary unsigned personal numbers are skipped before AI. Sender IDs/signatures are unverified source evidence, never authenticated brand identity. |
| Explicit user exclusions | Empty by default. Any configured word matching the body, sender number/ID or literal signature wins before AI, queue, panel or clipboard. Case-insensitive text matching. Final source-policy recheck and serialized source changes reject late results. |
| Independent SMS classification | Separate conservative SMS prompt, exact body evidence, no raw-text speech fallback on failure. Useful service/account status or action notices enter the existing speech queue. Useful original text and its summary follow existing history retention/protection; rejected messages and codes create no original-message history entry. |
| Code safety | Reuses exact-source identity, ambiguous/order-number rejection, five-minute freshness, explicit expiry, native FIFO, lock checks and at-most-once durable claims. Codes never enter speech jobs. Business notices are not subject to the five-minute OTP window. |
| Voice versus visual policy | Voice mute, pause, quiet hours and meeting protection still gate service speech. They do not suppress visual code alerts. Lock, source disable, exclusion changes and unavailable reading permission prevent new SMS code effects; source changes also clear queued SMS alerts without affecting email alerts. |
| Duplicate sources | Stable SMS GUID claims prevent repeat SMS effects across polling/restarts. Messages notifications cannot reliably be linked to SMS GUIDs, so there is no fuzzy cross-source deletion. UI explains overlap and provides an explicit button to disable the Messages notification source; capture is never silently enabled. |
| User controls | SMS tab with read status, Full Disk Access settings entry, enable/disable, user exclusions, counts, AI requirement, sync instructions and expandable coverage limitations. Browser tests include filter saving, duplicate-source action, full/narrow layouts and bottom scrolling. |

## Verification boundaries

Final backend regression: 151 tests passed. Frontend regression: 137 tests passed; type checking and lint passed. Native synthetic integration passed. These checks do not establish actual Messages sync or installed-app permission.

The development-host metadata-only probe returned `DatabaseError: authorization denied`. No real chat body or sender identifier was queried or exported. No Full Disk Access permission was granted. The installed ORIS app has its own permission identity and must be authorized by the user; enabling iPhone forwarding/iCloud Messages and receiving an actual carrier message remain manual acceptance steps.

The executable pipeline fixture uses an isolated Messages-shaped SQLite database, a synthetic structured AI response, the actual validator and durable-claim database, and a payload passed to the real AppKit view with a fake clipboard. It verifies no speech job for a code, zero AI calls for exclusions/private candidates, restart duplicate protection, useful-service queue behavior, and truthful failure/retry rendering. No provider request, real clipboard write, forced speech, installed-app launch or installation was used.

Classification/provider failures are counted and do not fall back to reading raw SMS aloud. Durable claims prefer at-most-once code delivery: interruption after claiming can lose that reminder rather than replay a stale code. The database has no reliable public import/new-delivery marker: timestamp-based backfill suppression cannot distinguish an imported row from a genuinely delayed message with the same timestamp. This is separate from the five-minute code expiry limit. Storage formats outside the bounded decoder are explicitly unsupported; this is not complete support for every Messages representation. Physical multi-screen movement, real lock notifications, provider classification quality and OS clipboard behavior still require user acceptance.

## Platform evidence

Apple DTS states that macOS has no public SMS-reading API: [Apple Developer Forums](https://developer.apple.com/forums/thread/804040). Modern attributed-body storage was checked against the primary [imessage-exporter body module](https://github.com/ReagentX/imessage-exporter/blob/develop/imessage-database/src/tables/messages/body.rs) and independently generated Foundation archives. This implementation adds no third-party archive-parser dependency and does not claim an official or stable Apple integration.

## Delivery evidence

Fresh test logs, native/browser screenshots, the frozen source manifest, commit list, package signature/dependency checks and mounted-image checks are delivered under `~/Downloads/ORIS-2026-10-16-sms/verification` and `screenshots`. The release checks are performed after the source freeze and recorded outside the source snapshot. Apple Development signing is not notarization; Gatekeeper approval is reported separately. Build caches are removed only after checking open files and mounted images. User data, installed apps and old mounted disk images are preserved.
