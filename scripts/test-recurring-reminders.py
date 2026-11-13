#!/usr/bin/env python3
"""Exercise the real reminder HTTP boundary with private, muted fixture data."""

import datetime
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
import uuid


def main():
    root = Path(__file__).resolve().parent.parent
    cli = root / "src-tauri/target/debug/oris"
    env = {
        key: value for key, value in os.environ.items() if not key.startswith("ORIS_")
    }
    with tempfile.TemporaryDirectory(prefix="oris-recurring-", dir="/tmp") as temporary:
        data = Path(temporary)

        def command(*words, params=None, revision=None):
            args = [str(cli), "--data-dir", str(data), *words]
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
                timeout=90,
            )
            if result.returncode:
                raise RuntimeError(result.stderr)
            value = json.loads(result.stdout)
            return value.get("value", value) if isinstance(value, dict) else value

        with socket.socket() as reserve:
            reserve.bind(("127.0.0.1", 0))
            port = reserve.getsockname()[1]
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

        def request(path, token=None, payload=None):
            headers = {"Content-Type": "application/json"}
            if token:
                headers["Authorization"] = "Bearer " + token
            req = urllib.request.Request(
                f"http://127.0.0.1:{port}" + path,
                data=json.dumps(payload).encode() if payload is not None else None,
                headers=headers,
            )
            try:
                with opener.open(req, timeout=5) as response:
                    return response.status, json.load(response)
            except urllib.error.HTTPError as error:
                return error.code, json.load(error)

        try:
            command(
                "service",
                "start",
                "--resources",
                str(root / "src-tauri/resources"),
                "--no-workers",
            )
            settings = command("settings", "get")
            command(
                "call",
                "update_settings",
                params={
                    "patch": {
                        "muted": True,
                        "presence_enabled": False,
                        "camera_assist_enabled": False,
                        "notifications_enabled": False,
                        "server": {"enabled": False, "host": "127.0.0.1", "port": port},
                    }
                },
                revision=settings["revision"],
            )
            tokens = []
            for name in ("Fixture one", "Fixture two"):
                created = command(
                    "call", "create_source", params={"name": name, "kind": "webhook"}
                )
                source = created["source"]
                source["enabled"] = True
                source["summary_enabled"] = False
                command("call", "save_source", params={"source": source})
                tokens.append(created["token"])
            first, second = tokens
            command("service", "stop")
            config = data / "config.toml"
            text = config.read_text()
            text, changed = re.subn(
                r"(\[settings\.server\]\s*\n)enabled = false",
                r"\1enabled = true",
                text,
                count=1,
            )
            assert changed == 1
            config.write_text(text)
            command(
                "service", "start", "--resources", str(root / "src-tauri/resources")
            )
            for _ in range(50):
                try:
                    if request("/v1/health", first)[0] == 200:
                        break
                except urllib.error.URLError:
                    time.sleep(0.1)
            assert request("/v1/reminders")[0] == 401
            due = datetime.datetime.fromtimestamp(
                time.time() + 3, datetime.timezone.utc
            ).isoformat()
            batch = {
                "version": 1,
                "batch_id": "fixture",
                "anchors": {"breakfast": "08:30"},
                "plans": [
                    {
                        "key": "once",
                        "title": "Fixture only",
                        "text": "Never speak real data",
                        "schedule": {"kind": "once", "at": due},
                    },
                    {
                        "key": "finite",
                        "title": "Seven reminders",
                        "text": "Synthetic",
                        "schedule": {
                            "kind": "daily",
                            "timezone": "Asia/Shanghai",
                            "starts_on": "2030-01-01",
                            "times": ["@breakfast", "20:00"],
                        },
                        "end": {"count": 7},
                    },
                ],
            }
            status, created = request("/v1/reminders/batch", first, batch)
            assert status == 201, created
            ids = [plan["id"] for plan in created["plans"]]
            assert (
                request("/v1/reminders/batch", first, batch)[1]["plans"][0]["id"]
                == ids[0]
            )
            assert request("/v1/reminders", second)[1]["plans"] == []
            assert (
                request(f"/v1/reminders/{ids[1]}/action", second, {"action": "cancel"})[
                    0
                ]
                == 400
            )
            broken = json.loads(json.dumps(batch))
            broken["batch_id"] = "invalid"
            broken["plans"][1]["text"] = ""
            assert request("/v1/reminders/batch", first, broken)[0] == 400
            assert len(request("/v1/reminders", first)[1]["plans"]) == 2
            assert request(
                f"/v1/reminders/{ids[1]}/action", first, {"action": "pause"}
            )[1]["paused"]
            assert not request(
                f"/v1/reminders/{ids[1]}/action", first, {"action": "resume"}
            )[1]["paused"]
            for _ in range(60):
                jobs = command("call", "get_reminders")
                if jobs:
                    break
                time.sleep(0.1)
            assert (
                len(jobs) == 1
                and jobs[0]["status"] == "queued"
                and not jobs[0]["handled"]
            ), {
                "jobs": [
                    {"status": j["status"], "handled": j["handled"]} for j in jobs
                ],
                "plans": [
                    {"emitted": p["emitted"], "next_at": p["next_at"]}
                    for p in command("call", "get_reminder_plans")
                ],
                "workers": command("service", "status")["workers_enabled"],
                "logs": (data / "logs/oris-service.log").read_text()[-1500:],
            }
            assert request("/v1/reminders/batch", first, batch)[0] == 201
            command("service", "stop")
            command(
                "service", "start", "--resources", str(root / "src-tauri/resources")
            )
            assert len(command("call", "get_reminder_plans")) == 2
            assert len(command("call", "get_reminders")) == 1
            print(
                json.dumps(
                    {
                        "http_batch": True,
                        "atomic_validation": True,
                        "source_isolation": True,
                        "idempotent_after_due": True,
                        "pause_resume": True,
                        "muted_scheduled_delivery": True,
                        "restart": True,
                        "real_data_or_audio": False,
                    }
                )
            )
        finally:
            command("service", "stop")


if __name__ == "__main__":
    main()
