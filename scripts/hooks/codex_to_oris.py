"""Forward selected Codex Stop events to the local ORIS queue; never read transcripts."""

import argparse
import hashlib
import json
from pathlib import Path
import sys
import urllib.request
from urllib.parse import urlparse


def payload_for(event, config):
    if event.get("hook_event_name") != "Stop" or event.get(
        "session_id"
    ) not in config.get("session_ids", []):
        return None
    if event.get("stop_hook_active") or not event.get("turn_id"):
        return None
    message = event.get("last_assistant_message")
    if not isinstance(message, str) or not message.strip():
        return None
    identity = event["session_id"] + ":" + event["turn_id"]
    return {
        "title": "Codex · 本轮处理结束",
        "body": message.strip()[:6000],
        "conversation_id": "codex:" + event["session_id"],
        "sensitivity": "private",
        "event_id": "codex:" + hashlib.sha256(identity.encode()).hexdigest(),
    }


def send(event, config):
    payload = payload_for(event, config)
    if payload is None:
        return False
    endpoint = config.get("endpoint", "http://127.0.0.1:17653")
    parsed = urlparse(endpoint)
    if (
        parsed.scheme != "http"
        or parsed.hostname not in ("127.0.0.1", "localhost", "::1")
        or parsed.username
        or parsed.password
        or parsed.query
        or parsed.fragment
        or parsed.path not in ("", "/")
    ):
        raise ValueError("ORIS endpoint must be a local loopback HTTP address")
    token = config["token"]
    if not isinstance(token, str) or len(token) < 32:
        raise ValueError("Missing ORIS source token")
    request = urllib.request.Request(
        endpoint.rstrip("/") + "/v1/events",
        data=json.dumps(payload, ensure_ascii=False).encode(),
        headers={
            "Content-Type": "application/json",
            "Authorization": "Bearer " + token,
        },
        method="POST",
    )
    # Bypass environment proxies so local messages and credentials stay on this machine.
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(request, timeout=3) as response:
        if response.status != 202:
            raise ValueError("ORIS did not accept the event")
    return True


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--config", required=True)
    args = parser.parse_args()
    try:
        raw = sys.stdin.read(262145)
        if len(raw) > 262144:
            raise ValueError("Hook input too large")
        event = json.loads(raw)
        config = json.loads(Path(args.config).read_text())
        send(event, config)
        print("{}")
    except Exception:
        # Never print credentials or assistant-message contents in errors.
        print(
            json.dumps(
                {
                    "systemMessage": "ORIS 未接收本次消息，请检查应用是否运行、接入来源是否启用及本地接口地址。"
                },
                ensure_ascii=False,
            )
        )
    return 0  # Delivery failure must not block or restart Codex.


if __name__ == "__main__":
    sys.exit(main())
