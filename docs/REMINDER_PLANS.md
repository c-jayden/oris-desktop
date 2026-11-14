# Reminder plans and AI batch creation

Manual creation and natural-language AI drafting use the same validated schedule
model. The user describes the task, repetition and end condition directly in ORIS.
The configured AI service returns either clarification questions or a draft.
Only the submitted description, clarification, current time and timezone leave
the application; mailbox, SMS and history contents are not used as context.

The draft shows its first occurrence, recurrence, count and end time before the
user explicitly creates it. Drafting itself never writes a plan. Ambiguous meal
or event-relative clock times require clarification rather than a guessed time.
The application does not infer medical advice, doses or action completion.

The manual panel labels the end control **Repeat until**: no end date, a specific
date/time, or a set count. Both count and end time are shown when present in an AI
draft. The underlying JSON batch API remains available for programmatic clients;
pasting JSON is not the primary user workflow.

## Local HTTP

All routes require an enabled external source Bearer token. Browser-origin calls
remain disabled. Use the actual local address shown in Connections.

- `POST /v1/reminders/batch`: atomically create 1–100 plans.
- `GET /v1/reminders`: list only the authenticated source's plans.
- `POST /v1/reminders/{id}/action`: body `{"action":"pause"}`, `resume`, or `cancel`.
  Ownership is checked before mutation. Cancel means cancel future occurrences;
  an existing, possibly snoozed occurrence remains available under To do.

A source-scoped `batch_id` is required. Retry with the identical payload and ID;
existing plans are returned even after their first due time. Changing a payload
under an existing ID returns 409. A new logical batch requires a new ID. Invalid
members reject the entire batch before any plan is created. There can be at most
1,000 unfinished plans per source.

[Machine-readable JSON Schema](reminders.schema.json) describes the wire shape.
Dates below are examples, not an active medication plan:

```json
{
  "version": 1,
  "batch_id": "example-plan-001",
  "anchors": {"breakfast": "08:30"},
  "plans": [
    {
      "key": "herbal",
      "title": "Herbal reminder (example)",
      "text": "Your reminder is due. Follow your previously agreed schedule.",
      "schedule": {
        "kind": "daily",
        "timezone": "Asia/Shanghai",
        "starts_on": "2026-11-14",
        "times": ["@breakfast", "20:00"]
      },
      "end": {"count": 7}
    },
    {
      "key": "other",
      "title": "Medicine reminder (example)",
      "text": "Your reminder is due. Follow your previously agreed schedule.",
      "schedule": {
        "kind": "daily",
        "timezone": "Asia/Shanghai",
        "starts_on": "2026-11-14",
        "times": ["@breakfast", "15:30", "20:00"]
      }
    }
  ]
}
```

If breakfast time is unknown, leave `anchors` empty and retain `@breakfast`.
Natural-language drafting asks for missing clock times. The API rejects unresolved anchors;
it never invents a time. Start dates and timezones must also be supplied.

Other schedules:

```json
{"kind":"once","at":"2026-11-14T09:00:00+08:00"}
```

```json
{"kind":"interval","start_at":"2026-11-14T09:00:00+08:00","every_minutes":240}
```

Omit `end` to repeat continuously, or use `count`, an RFC3339 `until`, or both.
When both are supplied, the first limit reached ends the plan. Each daily clock
time counts as a separate generated occurrence. Counts are never medication
inventory or proof that medicine was taken. Local calendar schedules retain their
IANA timezone; missing DST times are skipped and ambiguous wall times fire once.
Intervals preserve their elapsed-time anchor rather than drifting after snooze.

## Delivery behavior

Plan advancement and job creation commit in the same database transaction. An
occurrence is literal speech and never enters AI summary/translation preparation.
The shared player still checks mute, presence, lock and quiet-hour policies.

After sleep or a long delay, the worker emits at most one currently owed reminder
per plan and advances to the next future slot. While an earlier occurrence is
still awaiting playback, missed slots are skipped without consuming the finite
occurrence count. A completed utterance does not mark its task handled, but does
allow the next scheduled reminder. Snooze changes only its selected job and
revokes old manual playback grants; it does not rewrite the parent schedule.
Pausing preserves the remaining occurrence count; resuming selects the next
future slot. No new occurrence is created after an end time, even after a long offline period.

## Local control and development

GUI/CLI methods: `preview_reminders_from_text`, `get_reminder_plans`, `preview_reminder_batch`,
`create_reminder_batch`, `reminder_plan_action`. Batch calls take `{"batch":...}`.
Existing one-time `create_reminder` and occurrence actions remain compatible.
Mutations require the established local request-key protocol.

The preview uses a separate directory under `~/.oris-dev/`, muted playback,
no production credentials, no mail/SMS/notification sources, and a separate
loopback HTTP port. It does not install or modify `/Applications/ORIS.app` or
use the production `~/.oris` dataset.

## Development verification

The November 13 development checkpoint passed 444 headless Rust tests (two remote
provider tests remain opt-in), 25 targeted UI tests, frontend build/lint and the
translation inventory. The live isolated HTTP fixture verified atomic batches,
source isolation, repeated creation after the first due time, pause/resume, muted
scheduled delivery and restart without duplicates. It also caught and fixed the
legacy reminder-to-summary routing error; reminders now remain literal speech.

Dark-theme browser checks covered the plan list, manual panel, AI import preview,
820 × 568 layout and token dialog. The token element had equal client/scroll
widths and heights, with `white-space: pre-wrap`. The native ORIS Dev window was
opened and its two example plans plus one pending example were verified through
the accessibility tree. Production installation and production data were not
modified. The development app remains muted for review.

## Production-data development copy

At the user's explicit request, the subsequent development profile is a separate
SQLite backup of the current production dataset, plus config, credentials,
security/revision files, identity data and integration files. Runtime sockets,
locks, installation bindings, logs and historical backups are not cloned. The
source installation and dataset are unchanged. The new copy is not muted; its
other delivery and source policies remain those of the copied configuration.
The older synthetic preview remains separate. Do not synchronize writes back.

Natural-language verification covered clarification without writes, count plus
end-time preservation, submitted-text-only provider input and explicit final
creation. The copied configured provider also generated a valid synthetic draft
with two occurrences and an end date; the draft was not created. Native UI checks
verified mute off, the manual Repeat until/date-time fields, and the natural-text
editor using the copied model. macOS camera and Full Disk Access permissions are
not data files; this development host still requires separate OS authorization
for camera assistance and SMS reading. No system privacy settings were changed.

## Editing existing plans

The local `update_reminder_plan` command accepts `{id, plan, revision}`. Editing
keeps the original plan key/source, emitted count, pause state and existing jobs.
Only future occurrences change. A stale revision is rejected rather than
overwriting a newer action. The total count must exceed the occurrences already
scheduled. Equivalent timestamp offsets do not postpone an unchanged schedule.
The editor preserves combined count/end-time limits and a non-local daily
timezone. Default speech follows the title; explicit custom speech remains
independent. The final preview precedes saving.
