# ORIS follow-up acceptance — 2026-10-16

This release includes all changes from `ACCEPTANCE_2026-10-16.md` plus the
follow-up requests below. No production messages, source settings or credentials
were changed. No real AI request, forced playback, installation or application
termination was performed.

## Reviewed request matrix

| Request | Implemented behavior | Evidence and boundary |
| --- | --- | --- |
| Tray single click | macOS left release opens, unminimizes and focuses the main window; right click retains the menu. Left-click automatic menu display is disabled. The menu's Open action shares the same Dock/window helper. | Verified installed Tauri 2.11.6 and tray-icon macOS mouse handlers, including the default right-menu setting; compiled in the signed release. Actual native desktop clicks remain untested. |
| Natural mail speech | Shared live-event and return-briefing mail strategy starts with sender/subject/substance. Routine client footers and recipient-account metadata are excluded from speech; relevant contacts, actions and deadlines remain. Missing bodies are explicitly limited to headers. | Synthetic request-projection, spoken-output and missing-body tests. Raw body/signatures stay intact. No live model-quality claim. |
| Historical mail review | Spoken lines are separated from the unchanged audit-detail renderer; UID, source-account label and generic evidence clauses are no longer recited. Specific missing-body and historical-action qualifications remain. | Existing delivery/idempotency regression updated to assert retained evidence in details and the short body limitation in speech. Completed history is not rewritten. |
| Three source strategies | Persisted `source_kind` drives mail, notification and webhook strategies; shared fact/safety/JSON constraints are reused. Mixed briefings apply each strategy and condense the whole batch. | Single-type, homogeneous-batch and mixed-batch request-projection tests. Old records obtain kind from their source, read-only; body text never guesses source type. |
| True event-batch summaries | AI-enabled event batches call the summary service once for the complete batch, validate all member IDs, and persist the result as `job.text`, which TTS reads. Batch jobs cannot be reclaimed as return briefings. | Database regression checks one summary, retained originals and no duplicate return briefing. Identical completion reminders must not imply verified project success or an invented number of completed tasks. |
| Honest summary labels | New jobs distinguish AI summary, original text without AI, and fallback text. Legacy records without provenance use the neutral “播报内容”. | Stored `summary_mode`, preserved failure reason, UI labels. Source switches remain unchanged. |
| Exact speech boundary | `/speak` bypasses webhook debounce and AI, including when its source enables both. | Regression asserts byte-for-byte text, queued speak job, no event batch, and no return-briefing claim. |
| History proportions | The history content grid is 1:2, excluding the app sidebar; archived view shares it. Pending-message proportions remain unchanged. | Browser measurement at 1100px: history 303.328/606.672px, pending 443.328/466.664px. At 820px, the list is 650px wide, details use a drawer, no horizontal overflow. |
| Pending bulk actions | Selection mode, row checkboxes, selected count, select current displayed results, cancel selection, mark handled and skip. Playing items use the same per-record stop/status semantics as single actions. | Eligibility and ordered execution tests; synthetic browser handling flow. No batch playback action exists. |
| History bulk actions | Active history offers archive/delete; archived view offers restore/delete. Delete confirms the selected count and presentation scope. | UI tests and synthetic browser archive/restore/delete-confirmation flows. Existing per-record commands retain originals and idempotency receipts. |
| Batch boundaries and failure | Captured visible top-level IDs only, deduplicated; no hidden/unloaded/member expansion. Query/filter/view changes clear selection. Ineligible actions are disabled. Each failure is reported; only failed IDs stay selected. | Unit tests plus actual browser partial failure: two archived, one failed; switching to archived cleared selection. No real user records were operated on. |

## Historical Codex record diagnosis

Read-only inspection found the skipped three-member batch
`f0210bd7-fd6e-419f-b345-cfd1797f0f2f` with four received requests. Its stored source
policy had `summary_enabled=false` and `debounce_enabled=true`; the current
source also had AI disabled. `error` and `wait_reason` were null and `text` equaled
`original_text`. This supports plain merged text, not evidence of an AI failure.
The old schema did not persist the exact claim-time `use_ai` flag or provider
response, so transient setting changes cannot be reconstructed. No historical
record was relabeled in the database and no source switch was enabled for the user.
Global AI service configuration alone does not enable an individual source.

The inspection also found the actual `/speak` routing defect: webhook debounce
was applied without checking the incoming request kind. This release restricts
that branch to events. The ordinary return-briefing query already selected only
`kind=event`, so it did not re-concatenate `webhook_batch` jobs.

## Validation

- Frontend suite: 127 passing tests (including selection scope, deletion
  confirmation, partial failures and existing UI regressions).
- Rust release test binary: 126 passing tests, including source routing, legacy
  kind resolution, mail wording, batch summary delivery, exact speech and existing
  database/queue/retention regressions.
- TypeScript, ESLint and diff whitespace checks pass.
- Impeccable scan of changed history/checkbox surfaces: no findings.
- The release-profile test binary needs its native library search path supplied
  outside an application bundle; it was run with the project's generated native
  libraries. No application configuration was changed for this harness.
- Browser verification uses synthetic fixtures and a local mock command adapter.
  The displayed natural summary is an illustrative fixture, not a newly obtained
  model response. Real user messages and providers were never invoked.

The original eleven-item implementation remains included; its independent
settings, mail-review, handling/history, Dock and hook tests are retained in the
extended regression suites. Existing hook code was not changed in this follow-up.

## Delivery limits

Package signing, embedded-file hashes, dynamic-library dependency checks and DMG
integrity results are recorded next to the delivered installer. The build uses an
Apple Development identity and is not notarized; Gatekeeper may reject normal
public distribution. Native tray/Dock interactions and real AI/audio behavior on
the newly installed application are intentionally not claimed as exercised.
