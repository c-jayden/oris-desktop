# Codex to ORIS

HTTP is the external integration boundary. Occasional completion speech needs
only a reusable source token and `/v1/speak`; it does not require installing a
hook or creating a one-use source. See the [HTTP quick start](../README.en.md#local-http-api).
The GUI and CLI continue to use their private owner connection internally.

## Metadata-only completion template

`scripts/hooks/oris_completion.py` sends a fixed completion notice through
`/v1/speak`. It does not send `last_assistant_message`, transcript content or file
contents. Stop means a turn ended, not that a task succeeded.

The template hashes session/turn identifiers, deduplicates them in SQLite, and
combines repeated turns in the same session after 10 quiet seconds, with a
60-second maximum wait. Its fixed notice bypasses ORIS event batching and AI,
so it does not apply two debounce stages. Claims are persisted before sending;
a failed send is recorded as failed, not automatically retried as an offline
outbox. `202` means accepted only, never proven playback.

This is a local template, not a generic installer. Its endpoint and
`TOKEN_VARIABLE` must match the listener and dedicated source on the target
machine. Preferences use `~/.codex/hooks/oris-notification-preferences.json`;
queue state uses `~/.codex/hooks/oris-notifications/state.sqlite`. Keep those
private runtime files and credentials outside Git. Installing or trusting a
Codex hook remains an explicit user action; this application does not change
that trust state.

## Legacy content-forwarding adapter

`scripts/hooks/codex_to_oris.py` is a different integration. It sends the last
assistant message from the Stop payload, up to its existing 6,000-character
limit, to `/v1/events`; it does not read the transcript file. It allowlists
session IDs and derives a stable event ID from the session and turn. It ignores
recursive Stop events and missing turn/final-message fields. Its legacy
`sensitivity` field is compatibility data, not sender-only privacy protection.

The content adapter follows the source's AI and event-merge policies. With AI
disabled, events remain available but their raw bodies are not automatically
spoken. An exact completion notice should use `/v1/speak` instead of enabling AI
merely to make that notice audible.

`scripts/hooks/install.py` configures this legacy content adapter, not the
metadata-only template. It writes a macOS application-support config and updates
only its own entries in `~/.codex/hooks.json`, backing up that hook file. The
current isolated Service reads `ORIS_CODEX_HOOK_TOKEN` from its explicit private
environment store; the legacy installer file alone does not configure it.
Do not present that installer as a complete setup for the current Service.
Windows hook installation has not been accepted on a real device.

## Request identity and verification

Preserve the same event ID and identical payload when retrying a transport
failure. A new logical event needs a new ID. Reusing a cancelled request's ID
returns its existing cancelled job instead of creating new speech. Do not add
an `Idempotency-Key` that changes on every retry while retaining a stable event
ID; the header has precedence.

Use `GET /v1/jobs/{id}` with the same source token to inspect waiting reasons and
saved playback facts. `playback_completed` and `completed_at` distinguish actual
recorded completion from acceptance. Presence, mute, quiet hours, microphone
protection and system locks can delay delivery; a hook must not override them.

The isolated tests use synthetic payloads and temporary state:

```sh
python3 -m unittest discover -s scripts/hooks -p 'test_*.py'
```

These tests do not install hooks, forward real conversations or prove physical
audio playback. Never describe a generic Stop notice as proof of task success.
