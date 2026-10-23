# Completion audit — 2026-10-23

**Historical delivery checkpoint.** Subsequent maintenance on 2026-10-23 formatted
the source, removed unused paths and updated fixture cleanup. Test counts and
source fingerprints below describe the pre-maintenance checkpoint. See
[developer checks](../DEVELOPMENT.md) for the current maintenance verification.
The installed package was not replaced by maintenance.

**The current Mac refactor source delivery is complete under the explicit user
scope adjustment recorded in PLAN.md.** The original broader platform/public
release remains a later stage, with one follow-up register: [TODO.md](TODO.md).
Deferred items are not counted as passed. Login startup code review is accepted
for this delivery; actual logout/login was not performed.

## Delivery requirements and evidence

| Requirement | Authoritative evidence | Accepted scope |
|---|---|---|
| Preserve original working-tree baseline | External manifest; original-preservation.json, 450 matching fingerprints | Original user work unchanged |
| Preserve GUI actions and complete CLI | ACTIONS.md, action-effects.json, action-coverage.json; 61 baseline entries, 68 wrappers, 58 dispatch entries, 83 CLI routes | Source/API coverage; individual deferred provider effects not implied |
| Tauri-free business Core and client boundaries | Optional desktop feature; service.rs creates Core/workers; desktop.rs creates GuiClient; 387-pass headless suite | Current source compiled/tested without desktop |
| One independent Mac session owner | Actual launchd parent, current/legacy executor guards, GUI Quit/Finder and explicit-stop evidence | Installed mac-jVGCQm |
| Private transport/auth/frame/chunk bounds | isolated-control.json, paged-service.json and protocol/client/server source | Private auth, malformed frame, bounds and interleaving fixtures |
| History grants and GUI/preview leases | Context/history/leases/preview source; isolated-control, preview-transport and preview-cli evidence | Per-connection revocation/lifecycle fixtures; no user password changed |
| Stable keys/revisions/credential privacy | Control, config migration/revision and mail-draft reports | Private conflict/dedup/one-time secret delivery/generation checks |
| Durable intent, unknown outcomes and replay prevention | Recovery/native reports; complete headless suite | Private started/unknown/recovery checks; no destructive real-data fault |
| Paged metadata/detail/invalidation | paged-service.json; GUI client source | Synthetic 65 records/large body; actual settings/history restored |
| Service owns native and source workers | service.rs/scheduler/native host; desktop client source | Ownership/code review plus applicable installed capability readiness |
| Preserve mail/SMS/content/playback rules | Complete headless suite and action-effect register | Source/domain regression; additional real events deferred |
| Correct unfinished SMS claim recovery | mac-sms-recovery.json; 22 focused tests and 3 crash/failure cases | Current source: one notice job/event/receipt, no repeated terminal OTP, no OTP/body in claim storage |
| Installed playback/handled distinction | mac-real-acceptance.json, user confirmation | Real public sample completed and heard; handled stayed false |
| Source HTTP compatibility | Synthetic native ingest/idempotency; actual old-token health/job GET and 401 negatives | Contract/private tests plus retained real auth/read compatibility |
| GUI exit/reconnect semantics | Actual same-owner client Quit; explicit stop removed owner/HTTP; reconnect stayed stopped; start restored config | Installed Mac runtime |
| Signing/package/layout integrity | mac-inherited-legacy-artifact.json and package fixtures | Existing Apple Development package; no public-distribution claim |
| Real migration/current state preservation | 217 conserved durable identity rows; 64 full original jobs; 6 sources; credential/security/owner bytes preserved | Authorized in-place actual historical-GUI cutover |
| Installation/supervision/recovery/latest-data rollback | 13 signed installed fixture checks and real stop/start | Private transactions/recovery plus genuine migration; no real interrupted-data test implied |
| Login startup/termination policy | install.rs, supervisor.rs, supervisor_managed.rs, service.rs, Bridge.swift; Astra review; installed autostart=false/file checks | Code review accepted by user; actual logout/login deferred |
| Session/device guards | Bridge.swift/core.rs/scheduler.rs/speech.rs review plus actual lock/unlock and normal audio | Code review and existing actual evidence; unmeasured device scenarios remain in TODO |
| No unrelated deployment or scheduling | Scoped changes and retained installed-package provenance | Final SMS correction did not replace app, read real SMS or change reminders |

## Provenance and deployment distinction

Installed `mac-jVGCQm` has its preserved 325-input build snapshot. The final SMS
correction changes exactly `app/live_sms.rs` and `storage/db_sms.rs` relative to
that snapshot. `mac-inherited-legacy-source.json` explicitly reports those current
mismatches; old installed fixture results are not relabeled as tests of the patch.
The current corrected source compiled and passed 387 tests, but has not been made
into a new signed app or installed. That explicit later rollout is in TODO.md.

## Deferred stage

The user changed the completion criterion after the earlier blocked audit. All
unfinished platform/public-release work and unexecuted runtime scenarios are
centralized in TODO.md. Windows production remains disabled at contract `0`, and
Windows SMS stays unsupported. No deferred test, unfinished Windows audit or
unnotarized artifact is represented as accepted public/cross-platform delivery.
The existing private review found one definite inherited Mac reliability issue;
it is now corrected and fault-tested. No other new definite P1/P2 was identified
in the reviewed Mac paths. This is bounded review evidence, not a guarantee.
