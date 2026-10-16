# Mail workflow and code alerts acceptance — 2026-10-16

## Scope and behavior

- A: Text actions have a permanent purple border/tint, while icon controls retain compact styling. Destructive controls remain distinguishable. Button behavior follows the existing shadcn composition: https://ui.shadcn.com/docs/components/radix/button.
- B: Checking availability creates a resumable draft, not a history entry. History requires actual queue/start evidence, a verified legacy analysis, or explicit reuse of complete cached results. Exact account/folder/date/UID scopes are deduplicated. Cached messages and unfinished drafts are retained.
- C: Result rows present title, sender, local timestamp, and summary in a consistent left-aligned hierarchy. Evidence and original messages remain expandable. Placeholder deadlines and repeated playback boilerplate are omitted. Narrow layouts wrap and the last result remains reachable.
- D: Confirmed promotions are excluded from results and spoken summaries. Low priority alone never implies marketing. Substantive account/business notices and uncertainty remain visible. Legacy suppression uses existing classification evidence without additional AI calls. Mixed historical summaries are projected from useful items; original records remain intact. Unreadable legacy classifications remain retryable and cannot block startup or trigger new clipboard activity.
- E: Newly received eligible mail uses the configured AI for classification independently of the ordinary-summary switch. Verified, fresh codes go to a nonactivating native panel. Pure codes do not enter speech; mixed account notices retain a code-scrubbed useful notice. Historical analysis cannot trigger clipboard delivery.

## Code safeguards

Extraction must match an exact source token and nearby authentication semantics. Order/invoice/tracking identifiers, conflicting plausible codes, unsupported expiry evidence, forwarded codes, absent or stale timestamps, and expired codes are declined. Maximum mail age is five minutes with at most 60 seconds of future skew. Explicit shorter expiry wins.

A durable identifier/state claim precedes presentation. Duplicate polling, restarts, and historical cache reuse cannot repeat automatic copying. This deliberately prefers at-most-once delivery: a crash after claiming may lose the alert instead of copying a stale code later. Extracted codes are omitted from serialized analysis and logging; original mail follows its existing storage policy.

Native presentation uses screen work-area coordinates in points, FIFO delivery, expiry and lock guards, manual dismissal, and manual copy/retry. Success is displayed only when the clipboard writer returns success. The panel does not become the key or main window. Pending codes are discarded when blocked instead of resurfacing on unlock.

## Verification

- Frontend: 133 tests passed, type checking and lint passed; targeted presentation/history/button tests also passed.
- Backend: 136 tests passed with `--features isolated-release`; full library regression suite covers history eligibility, scope reuse, promotion pagination and speech projections, legacy migration failures, code identity/ambiguity/expiry, durable claims and restart behavior.
- Synthetic integration: AI-shaped structured response → source validation → database claim → native payload → injected clipboard result. No live AI, email account, or system clipboard was used.
- Native fixture: offscreen AppKit rendering, failed copy and retry, FIFO, deduplication, dismissal, expiry, lock guard, window activation flags, negative display origins, and close-button alignment passed.
- Browser fixture: wide and 820×600 layouts, history selection, category filtering, refresh, evidence expansion, and bottom scrolling passed. Independent layout review found no blockers.

Screenshots are delivered in `~/Downloads/ORIS-2026-10-16-mail-codes/screenshots`. Native screenshots use a fake clipboard and are not evidence of real OS clipboard writes. No installed application was replaced, launched, quit, or forced to speak. Real provider extraction quality, physical multi-monitor transitions, and actual lock/unlock delivery still require user acceptance in the installed application.

The final package is built from a frozen source snapshot. Signature, bundled dependencies, disk-image integrity, and mounted-image equivalence are checked separately. Apple Development signing does not establish notarization or Gatekeeper approval.
