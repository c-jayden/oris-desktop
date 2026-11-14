# Interaction review and release scope — 2026-11-14

## Fixes

- Protect IME composition at the window capture boundary before React, Radix and
  document-level shortcuts. Escape cancels composition without dismissing its
  containing overlay; Enter cannot cause an app action or implicit form submit.
  Native default behavior is preserved. Track WebKit end-before-keydown order,
  keyCode 229, focus transitions, held keys and a fresh Escape after key release.
- Reminder plans can be edited from their row. Preserve their key, source,
  timezone, existing occurrences, emitted count and paused state. Save affects
  future occurrences only. Revision checks prevent stale windows overwriting
  newer changes. Equivalent RFC3339 offsets do not re-anchor a schedule.
- Keep count and end-time limits together when editing an AI-generated plan;
  expose the combined end condition rather than silently discarding one limit.
- Repeated resume requests do not postpone an already active plan. Show end
  times without dropping the clock portion; do not label a bounded plan as
  indefinitely repeating. Snoozed occurrences show their future time.
- Confirm cancellation of future occurrences with its scope explained. Existing
  occurrences remain independently actionable. Pausing remains immediate.
- Allow explicit summary retry during automatic backoff; an active attempt still
  blocks duplicate work in both the UI and backend. Resolve the previously
  conflicting page/unit expectations around this existing backend capability.

## Review coverage

Reviewed shared keyboard handling, overlays, source/topic entry, shortcut
recording, reminder creation/edit/clarification, message recovery, history
operations, source controls, automation entry and settings navigation. Native
read-only inspection checked reminder prefill and general/source/automation
navigation without changing user plans, settings or credentials. The layout
scan returned no findings; visual checks are not a WCAG certification.

Automated composition-event regressions cover Sheet, Dialog and Popover,
WebKit ordering, implicit submission and document retargeting. They do not claim
exhaustive physical input-method vendor testing. Review also relies on the full
frontend/backend regression suites and an isolated signed-package workflow.

## Release and data boundary

The user authorized updating the formal application and explicitly chose **not**
to migrate development reminder plans. Keep the production dataset/configuration
in place. Keep the development dataset, including its plans, separately. Stop
its collector before activating production to prevent duplicate collection and
listener conflicts. Do not play test speech or send test mail. Verify the signed
package with synthetic data before installation. Remove only the newly generated
predecessor application after successful installation; preserve recovery data.

Validation before packaging: 293 frontend tests passed; 448 headless Rust tests passed with two opt-in provider tests ignored. Desktop all-target Clippy passed with warnings as errors. Build, lint, translation inventory and formatting checks passed. Installed results are recorded after packaging.

## Installed result

Build `mac-gwFwrd` was installed and opened. Control, storage, native session,
HTTP, notification/SMS collection, camera-assist availability, shortcuts and tray
reported ready. Signed-package fixture checks passed for reminder editing,
revision conflict recovery, restart persistence, snooze/completion/cancellation
and token reads without rotation. The installed signature verified successfully.

Production configuration, credentials, identity and integration-file hashes and
source authentication hashes were unchanged. The formal plan count remains zero;
the one development plan is unchanged in its separate dataset and was not moved.

On startup, the pre-existing seven-day retention policy removed two already
skipped November 7 jobs and one unreferenced original. Their timestamps/statuses
were checked against the retained pre-update database backup; no unexpected
record loss was found. The recovery backup remains available. The generated
predecessor application and temporary release bundles/DMG were removed after
acceptance. The shared bounded compiler cache remains for subsequent builds.

See `verification-2026-11-14.json` for the compact observed results.
