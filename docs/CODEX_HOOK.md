# Codex to ORIS

A global Codex Stop hook forwards allowlisted session IDs to the local ORIS
`/v1/events` endpoint. It sends the last assistant message, not the full
transcript. Requests use an isolated `codex-hook` source, no per-event cloud
summary by default, and a session/turn-derived idempotency key.

The hook is an event integration: absence or mute can place its events into a
later recovery briefing. Such a briefing uses the configured summary service.
Clients that need the assistant's exact wording should use `/v1/speak` instead.
A legacy sensitivity value in an existing hook payload is accepted for
compatibility and normalized; it does not introduce a separate playback class.

## Existing macOS installer

The current installer uses a macOS application-support path. It has not been
adapted or accepted as a Windows hook installer.

```sh
python3 scripts/hooks/install.py --session YOUR_CODEX_SESSION_ID
```

Use `--endpoint http://127.0.0.1:PORT` if ORIS uses another local port.
Only loopback HTTP addresses are accepted. The installer preserves unrelated
hooks and backs up an existing hook file. It replaces this integration's
session selection with the requested session.

Local files on macOS:

- `~/.codex/hooks.json`: command registration.
- `~/Library/Application Support/com.jaydenh.oris/codex-hook.json`: session
  allowlist, endpoint and source token, written with mode 0600.

The updated ORIS app synchronizes its dedicated source when run. In Codex Hooks
settings, review and trust the hook definition. The installer does not change
trust state. Keep the source token out of chats and Git. Other Codex sessions
return without a request; edit `session_ids` in the local config only when
multiple sessions are intentionally allowed.

## Semantics and failure behavior

- Stop means a turn ended; it does not prove that a business task succeeded.
  The event title is "Codex · 本轮处理结束".
- Already-continued Stop events and events without a turn ID/final message are
  ignored. Other hooks that continue a turn can affect when Stop fires.
- A 202 response means ORIS persisted the event, not that speech finished.
- ORIS must be running with its local API and this source enabled. Delivery
  failures show a concise warning and do not block or restart Codex. This
  integration has no offline retry outbox.
- Activity, mute, quiet schedule and lock/sleep state determine when speech can
  start. Optional camera assistance and history locking are independent
  features; neither is an installation prerequisite.
- Installation alone is not operational acceptance: Codex must trust the hook
  and the updated ORIS app must be running.

## Validation boundary

The historical hook tests use synthetic messages, fake tokens and a temporary
loopback server, without sending real conversations. Four isolated tests were
recorded as passing in the previous macOS handoff.

For a later authorized validation pass:

```sh
python3 -m unittest discover -s scripts/hooks -p 'test_*.py'
```

No tests, hook installation, real conversation forwarding or application launch
was performed during the September 26 source-only review.

Reference: [Codex Hooks documentation](https://learn.chatgpt.com/docs/hooks).
