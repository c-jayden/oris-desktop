# Codex to ORIS

A global Codex Stop hook forwards only allowlisted session IDs to the local
ORIS `/v1/events` endpoint. It sends the last assistant message, not the full
transcript. Requests use an isolated `codex-hook` source, private sensitivity,
no cloud summary by default, and a session/turn-derived idempotency key.

## Install or choose another session

```sh
python3 scripts/hooks/install.py --session YOUR_CODEX_SESSION_ID
```

Use `--endpoint http://127.0.0.1:PORT` if ORIS uses another local port.
Only loopback HTTP addresses are accepted. The installer preserves unrelated
hooks and backs up an existing hook file. It replaces this integration's
session selection with the requested session.

Local files (not committed):

- `~/.codex/hooks.json`: command registration.
- `~/Library/Application Support/com.jaydenh.oris/codex-hook.json`: session
  allowlist, endpoint, and source token, written with mode 0600.

Restart the updated ORIS app to create/synchronize its dedicated source.
In Codex Hooks settings, review and trust the new hook definition. The installer
does not edit trust state or bypass this review. Do not paste the token into a
chat or commit it to Git. Other Codex sessions return immediately without a
request. Change `session_ids` in the private config if multiple sessions are
intentionally allowed.

## Semantics and failure behavior

- Stop means a turn ended; it does not prove that a business task succeeded.
  The event is titled "Codex · 本轮处理结束", not "任务成功".
- Already-continued Stop events and events without a turn ID/final message are
  ignored. Other hooks that continue a turn can affect when Stop fires.
- A 202 response means ORIS persisted the event, not that speech finished.
- ORIS must be running with its local API and this source enabled. Failed
  deliveries show a concise hook warning and do not block/restart Codex.
  There is no offline retry outbox in this version.
- Existing ORIS presence, privacy and quiet-time checks still decide when to speak.
- This integration is installed for the selected session but is not operational
  until the user trusts it in Codex and runs the updated ORIS app.

## Verification

```sh
python3 -m unittest discover -s scripts/hooks -p 'test_*.py'
```

Tests use synthetic messages, fake tokens, and a temporary loopback HTTP server.
No real conversation is sent during automated testing.

Reference: https://learn.chatgpt.com/docs/hooks
