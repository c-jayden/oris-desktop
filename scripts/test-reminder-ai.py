#!/usr/bin/env python3
"""Verify clarification and preview with a synthetic provider; never create real reminders."""

import http.server
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import uuid


def main():
    root = Path(__file__).resolve().parent.parent
    seen = []

    class Provider(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_POST(self):
            payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            incoming = json.loads(payload["messages"][-1]["content"])
            seen.append(incoming)
            if not incoming["clarification"]:
                answer = {"questions": ["早餐后几点提醒？"], "plans": []}
            else:
                answer = {
                    "questions": [],
                    "plans": [
                        {
                            "key": "fixture",
                            "title": "整理资料",
                            "text": "整理资料",
                            "schedule": {
                                "kind": "daily",
                                "timezone": "Asia/Shanghai",
                                "starts_on": "2030-01-01",
                                "times": ["08:30", "20:00"],
                            },
                            "end": {"count": 7, "until": "2030-02-01T20:00:00+08:00"},
                        }
                    ],
                }
            body = json.dumps(
                {
                    "choices": [
                        {
                            "finish_reason": "stop",
                            "message": {"content": json.dumps(answer)},
                        }
                    ]
                }
            ).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Provider)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    env = {
        key: value for key, value in os.environ.items() if not key.startswith("ORIS_")
    }
    try:
        with tempfile.TemporaryDirectory(prefix="oris-ai-", dir="/tmp") as temporary:
            data = Path(temporary)

            def call(*words, params=None, revision=None):
                args = [
                    str(root / "src-tauri/target/debug/oris"),
                    "--data-dir",
                    str(data),
                    *words,
                ]
                if words[0] == "call":
                    args += ["--request-key", str(uuid.uuid4())]
                if params is not None:
                    args += ["--params-stdin"]
                if revision is not None:
                    args += ["--expected-revision", str(revision)]
                result = subprocess.run(
                    args,
                    input=json.dumps(params) if params is not None else None,
                    capture_output=True,
                    text=True,
                    env=env,
                    timeout=100,
                )
                if result.returncode:
                    raise RuntimeError(result.stderr)
                value = json.loads(result.stdout)
                return value.get("value", value) if isinstance(value, dict) else value

            try:
                call(
                    "service",
                    "start",
                    "--resources",
                    str(root / "src-tauri/resources"),
                    "--no-workers",
                )
                settings = call("settings", "get")
                call(
                    "call",
                    "update_settings",
                    params={
                        "patch": {
                            "summary": {
                                "base_url": f"http://127.0.0.1:{server.server_port}/v1",
                                "model": "fixture-model",
                            }
                        }
                    },
                    revision=settings["revision"],
                )
                secret = call("call", "secrets.status")["summary"]
                call(
                    "call",
                    "secrets.set",
                    params={"name": "summary", "value": "fixture-only"},
                    revision=secret["revision"],
                )
                params = {
                    "text": "早餐后和晚上8点提醒整理资料，共7次",
                    "clarification": "",
                    "timezone": "Asia/Shanghai",
                    "batch_id": "fixture-draft",
                }
                question = call("call", "preview_reminders_from_text", params=params)
                assert question["questions"] and "batch" not in question
                assert call("call", "get_reminder_plans") == []
                params["clarification"] = (
                    "早餐后8点半，从2030年1月1日开始，到一月底结束"
                )
                draft = call("call", "preview_reminders_from_text", params=params)
                assert draft["batch"]["plans"][0]["end"]["count"] == 7
                assert draft["batch"]["plans"][0]["end"]["until"]
                assert call("call", "get_reminder_plans") == []
                assert len(seen) == 2 and all(
                    set(item)
                    == {
                        "reminder_description",
                        "clarification",
                        "timezone",
                        "local_now",
                    }
                    for item in seen
                )
                assert seen[1]["reminder_description"] == params["text"]
                call("call", "create_reminder_batch", params={"batch": draft["batch"]})
                assert len(call("call", "get_reminder_plans")) == 1
                print(
                    json.dumps(
                        {
                            "natural_language_provider_call": True,
                            "clarification": True,
                            "count_and_end_time": True,
                            "no_creation_before_confirmation": True,
                            "only_submitted_text_and_clock_sent": True,
                            "real_data_or_provider": False,
                        }
                    )
                )
            finally:
                call("service", "stop")
    finally:
        server.shutdown()
        server.server_close()


if __name__ == "__main__":
    main()
