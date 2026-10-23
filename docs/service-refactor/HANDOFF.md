# Mac Service refactor delivery — 2026-10-23

**Historical delivery checkpoint.** Subsequent maintenance on 2026-10-23 formatted
the source, removed unused paths and updated fixture cleanup. Test counts and
source fingerprints below describe the pre-maintenance checkpoint. See
[developer checks](../DEVELOPMENT.md) for the current maintenance verification.
The installed package was not replaced by maintenance.

**This delivery is complete under Jayden H's updated scope in PLAN.md.** It covers
the Mac independent Service, full CLI, client GUI, preserved contracts/data,
installation/recovery tooling, existing installed acceptance and the final SMS
reliability correction. Deferred follow-up has one register: [TODO.md](TODO.md).
Completion does not claim cross-platform/public-release acceptance.

## Final SMS source correction and rollout boundary

Read-only review found an inherited defect: an unfinished `claimed` SMS could be
skipped permanently after interruption or failed queue insertion. No actual user
message loss was established. `db_sms.rs` now resumes only unfinished claims and
uses the existing stable event receipt to recognize an already committed notice.
That recovery closes its claim without a second classification or queue entry.
Terminal codes/other outcomes remain deduplicated; claim storage contains only
hash/state/timestamp, with no SMS body or verification code. No schema change or
historical backfill was introduced.

- SMS-focused tests: **22 passed**.
- Full Tauri-free backend suite: **387 passed, 2 ignored**.
- New private fault cases: claim interruption, actual SQLite ingest failure,
  committed enqueue before finish/checkpoint, plus terminal-state preservation.
  Ordinary notice ends with one job/event/receipt; completed code is not repeated.
- Evidence: `verification/mac-sms-recovery.json`. Classifiers are local stubs;
  no real SMS/event, provider call or installed-data mutation was used.

**The final correction is source-only.** The running installed `mac-jVGCQm` package
predates it. Its provenance report records exactly the two changed source inputs.
A new package and separately arranged installation are needed to apply this last
fix; the current app was deliberately left untouched. This rollout boundary is
explicitly retained in TODO.md rather than represented as installed acceptance.

## Existing installed acceptance

Authorized real cutover quit/preserved the historical GUI, consistently backed up
and prepared authoritative `~/.oris` in place, and installed the same-team signed
`mac-jVGCQm` at `/Applications/ORIS.app`. All 64 original complete job documents,
6 source IDs and the credential/security/owner files were conserved at cutover.
No old snapshot was merged over the authoritative dataset. Both current and
standard legacy executor locks are retained by the independent launchd owner.

Direct evidence in `verification/mac-real-acceptance.json` includes:

- Actual FDA/camera/accessibility/input monitoring; all applicable capabilities
  ready; 2 cameras and 5 audio outputs enumerated without exposing credentials.
- Original settings/history loaded, client Quit left the same backend alive,
  Finder reopened the client against it, and explicit stop/reconnect did not
  restart the owner. Explicit start restored settings and permissions.
- Existing source-token health/history-job HTTP reads succeeded; missing/invalid
  tokens returned 401. Tokens and reminder schedules were not changed.
- Fixed public speech completed once, Jayden H heard normal sound, and the message
  stayed unhandled. Genuine lock/unlock and normal restoration were observed.
- Original login-start preference remains disabled, old/new persistent login
  files absent, and the cached UUID supervisor matches background/failure-only
  restart policy. Login implementation is accepted by code review for this round;
  no actual logout/login is claimed.

## Review and regression evidence

| Evidence | Result | Scope |
|---|---|---|
| Final headless backend | 387 passed, 2 ignored | Current SMS correction included; Mac test profile |
| Action register | 4 checks; all 61 baseline entries retained | 68 GUI wrappers, 58 dispatch entries; 83 CLI routes |
| CLI/control | 39 malformed values; 22 control checks | Private auth/revision/dedup/lifecycle fixtures |
| Relative-runtime packaging | 10 checks | Complete bundled library layout |
| Signed installed/native fixtures | 13 / 14 checks | mac-jVGCQm; private rollback/recovery/workers |
| Frontend | 259 tests / 52 files | Last single-worker result; frontend unchanged |
| Original checkout | 450 fingerprints unchanged | Existing user work preserved |
| Astra medium read-only review | SMS finding corrected; no other definite new Mac P1/P2 identified | Code review, not device/native execution |

Review source: chat `01a168af-bb0c-7d90-902b-06d3d8b31f40`. Reviewed login/install/
supervisor, session locks/termination, GUI ownership, sleep/device gates,
notification cursor retry, platform/package trust boundaries. Review is bounded;
it does not guarantee every deferred behavior. [COMPLETION_AUDIT.md](COMPLETION_AUDIT.md)
separates code review, private tests and real installed evidence.

## Retained installed package and recovery material

- Stable DMG: `/Users/jlung-wang/.codex/visualizations/2026/10/22/01a163eb-223b-7101-82e7-bc36360f4791/mac-candidate-jVGCQm.dmg`.
- SHA-256: `fe5917da237178717071be6802001b527250731801788c46052f76ca424cf3f9`.
- Matching stable app: adjacent `mac-candidate-jVGCQm/ORIS.app`.
- First backup: `/Users/jlung-wang/.oris/backups/before-service-5c2f0040-db56-48e4-92aa-fdb3be7c42d6`.
- Installation backup: `/Users/jlung-wang/.oris/backups/before-service-a13f6479-ec81-4b11-85e1-e1036e7de1db`.
- Preserved old app: `/Applications/ORIS.previous-b215c64d-3030-4b8b-beea-389d338e1403.app`.
- Installation UUID: `51c62723-7f02-4ca0-bde2-e34c2d87ed6c`.

Current local package is **Apple Development signed and not notarized**. Default
package inspection, sealed signatures, DMG hash, read-only mounted inspection and
detachment passed for that package. It contains the inherited-legacy-lock fix;
`mac-QnigFH` is historical/superseded. It does not contain the final SMS correction.

Use [MAC_CUTOVER.md](MAC_CUTOVER.md) for later reviewed publication/forward repair
or compatible code rollback preserving latest data/current credentials. The saved
old GUI is not a compatible Service rollback target. Keep backups/journals.
No commit, push, PR, public release, reminder change or new installation occurred
while applying this last correction.
