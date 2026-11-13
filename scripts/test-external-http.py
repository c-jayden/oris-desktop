#!/usr/bin/env python3
"""Exercise authenticated HTTP semantics in a private, muted Service dataset.

The completion fact is seeded offline to test reporting, not to claim physical
speech. No production configuration, credentials or notification stores are used.
"""

import argparse
import http.server
import json
import os
import re
from pathlib import Path
import shutil
import socket
import sqlite3
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request
import uuid


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--package", type=Path)
    args = parser.parse_args()
    project = Path(__file__).resolve().parent.parent
    package = args.package.resolve(strict=True) if args.package else None
    cli = (
        package / "Contents/MacOS/oris"
        if package
        else project / "src-tauri/target/debug/oris"
    )
    resources = (
        package / "Contents/Resources" if package else project / "src-tauri/resources"
    )
    root = Path(tempfile.mkdtemp(prefix="oris-http-acceptance-", dir="/tmp")).resolve()
    home, data = root / "home", root / "data"
    home.mkdir(mode=0o700)
    env = {k: v for k, v in os.environ.items() if not k.startswith("ORIS_")}
    env["HOME"] = str(home)
    with socket.socket() as reserve:
        reserve.bind(("127.0.0.1", 0))
        port = reserve.getsockname()[1]
    base = f"http://127.0.0.1:{port}"

    class Provider(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_POST(self):
            self.rfile.read(int(self.headers["Content-Length"]))
            answer = {"summary": "合成消息已整理。", "facts": []}
            response = json.dumps(
                {"choices": [{"message": {"content": json.dumps(answer)}}]}
            ).encode()
            self.send_response(200)
            self.send_header("Content-Length", str(len(response)))
            self.end_headers()
            self.wfile.write(response)

    provider = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Provider)
    threading.Thread(target=provider.serve_forever, daemon=True).start()

    def command(*words, params=None, revision=None):
        argv = [str(cli), "--data-dir", str(data), *words]
        if words[0] == "call":
            argv += ["--request-key", "http-fixture-" + uuid.uuid4().hex]
        if params is not None:
            argv.append("--params-stdin")
        if revision is not None:
            argv += ["--expected-revision", str(revision)]
        result = subprocess.run(
            argv,
            input=json.dumps(params) if params is not None else None,
            text=True,
            capture_output=True,
            env=env,
            timeout=90,
        )
        if result.returncode:
            raise RuntimeError(" ".join(words) + ": " + result.stderr)
        value = json.loads(result.stdout)
        return value.get("value", value) if isinstance(value, dict) else value

    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def request(path, token=None, payload=None, key=None, origin=None):
        headers = {"Content-Type": "application/json"}
        if token:
            headers["Authorization"] = "Bearer " + token
        if key:
            headers["Idempotency-Key"] = key
        if origin:
            headers["Origin"] = origin
        raw = json.dumps(payload).encode() if payload is not None else None
        req = urllib.request.Request(base + path, data=raw, headers=headers)
        try:
            with opener.open(req, timeout=5) as response:
                return response.status, json.load(response)
        except urllib.error.HTTPError as error:
            return error.code, json.load(error)
        except urllib.error.URLError:
            return 0, {}

    def wait(predicate, message, timeout=15):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if predicate():
                return
            time.sleep(0.2)
        raise AssertionError(message)

    def source(name, debounce):
        created = command(
            "call", "create_source", params={"name": name, "kind": "webhook"}
        )
        saved = created["source"]
        assert saved["config"]["debounce_enabled"] is False
        saved.update(enabled=True, summary_enabled=True)
        saved["config"].update(debounce_enabled=debounce, debounce_seconds=1)
        command(
            "call", "save_source", params={"source": saved}, revision=saved["revision"]
        )
        return created["token"]

    success = False
    stopped = False
    try:
        command("service", "start", "--resources", str(resources), "--no-workers")
        settings = command("settings", "get")
        command(
            "call",
            "update_settings",
            params={
                "patch": {
                    "muted": True,
                    "camera_assist_enabled": False,
                    "presence_enabled": False,
                    "notifications_enabled": False,
                    "server": {"enabled": False, "host": "127.0.0.1", "port": port},
                    "summary": {
                        "base_url": f"http://127.0.0.1:{provider.server_port}/v1",
                        "model": "fixture",
                    },
                }
            },
            revision=settings["revision"],
        )
        secret = command("call", "secrets.status")["summary"]
        command(
            "call",
            "secrets.set",
            params={"name": "summary", "value": "fixture-only"},
            revision=secret["revision"],
        )
        first, second = source("Batch fixture", True), source("Separate fixture", False)
        assert command("settings", "get")["settings"]["muted"]
        assert not command("call", "secrets.status")["minimax"]["configured"]
        command("service", "stop")
        # No-worker mode has no HTTP listener to acknowledge a live enable request.
        # Enable only this stopped fixture before starting its actual workers.
        configuration = data / "config.toml"
        text = configuration.read_text()
        start = text.index("[settings.server]")
        end = text.find("\n[", start + 1)
        if end < 0:
            end = len(text)
        section, count = re.subn(
            r"(?m)^enabled\s*=\s*false$", "enabled = true", text[start:end], count=1
        )
        assert count == 1
        configuration.write_text(text[:start] + section + text[end:])
        command("service", "start", "--resources", str(resources))
        wait(lambda: request("/v1/health", first)[0] == 200, "HTTP listener not ready")
        assert request("/v1/health")[0] == 401
        assert request("/v1/health", first, origin="https://example.test")[0] == 403
        payload = {"body": "Buffered synthetic message", "conversation_id": "shared"}
        code, accepted = request("/v1/events", first, payload, "cancel-buffered")
        assert code == 202 and accepted["status"] == "buffered"
        job_id = accepted["job_id"]
        assert request(f"/v1/jobs/{job_id}", second)[0] == 404
        assert request(f"/v1/jobs/{job_id}/cancel", second, {})[0] == 404
        code, cancelled = request(f"/v1/jobs/{job_id}/cancel", first, {})
        assert (
            code == 200
            and cancelled["cancelled"]
            and cancelled["status"] == "cancelled"
        )
        assert not cancelled["playback_completed"] and cancelled["completed_at"] is None
        assert (
            request("/v1/events", first, payload, "cancel-buffered")[1]["job_id"]
            == job_id
        )
        assert (
            request("/v1/events", first, {"body": "Changed"}, "cancel-buffered")[0]
            == 409
        )
        time.sleep(1.5)
        assert request(f"/v1/jobs/{job_id}", first)[1]["status"] == "cancelled"
        _, short = request(
            "/v1/events", first, {"body": "Short-lived", "ttl_seconds": 3}, "short"
        )
        _, long = request(
            "/v1/events", first, {"body": "Long-lived", "ttl_seconds": 300}, "long"
        )
        assert short["job_id"] == long["job_id"]
        deadline = request(f"/v1/jobs/{short['job_id']}", first)[1]["expires_at"]
        wait(
            lambda: (
                request(f"/v1/jobs/{short['job_id']}", first)[1]["status"] == "expired"
            ),
            "Batch TTL was lost",
        )
        expired = request(f"/v1/jobs/{short['job_id']}", first)[1]
        assert expired["expires_at"] == deadline and not expired["playback_completed"]
        ids = [
            request(
                "/v1/events", second, {"body": value, "conversation_id": "same"}, value
            )[1]["job_id"]
            for value in ["one", "two"]
        ]
        assert ids[0] != ids[1]
        _, speech = request(
            "/v1/speak", second, {"text": "Synthetic completed record"}, "completion"
        )
        completed_id = speech["job_id"]
        command("service", "stop")
        completed_at = int(time.time() * 1000)
        with sqlite3.connect(data / "oris.sqlite") as db:
            job = json.loads(
                db.execute(
                    "SELECT data FROM jobs WHERE id=?", (completed_id,)
                ).fetchone()[0]
            )
            run_id = str(uuid.uuid4())
            job.update(status="completed", playback_run_id=run_id)
            db.execute(
                "UPDATE jobs SET status='completed',data=? WHERE id=?",
                (json.dumps(job), completed_id),
            )
            db.execute(
                "INSERT INTO playback_runs VALUES(?,?,?,?,?,?,?)",
                (
                    run_id,
                    completed_id,
                    completed_id,
                    "fixture",
                    completed_at - 1,
                    completed_at,
                    completed_at,
                ),
            )
        command("service", "start", "--resources", str(resources))
        wait(
            lambda: request("/v1/health", second)[0] == 200,
            "HTTP listener did not restart",
        )
        before = request(f"/v1/jobs/{completed_id}", second)[1]
        assert before["playback_completed"] and before["completed_at"] == completed_at
        result = request(f"/v1/jobs/{completed_id}/cancel", second, {})[1]
        assert result["status"] == "completed" and not result["cancelled"]
        assert result["playback_history"] == before["playback_history"]
        with sqlite3.connect(
            (data / "oris.sqlite").as_uri() + "?mode=ro", uri=True
        ) as db:
            assert db.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
        print(
            json.dumps(
                {
                    "buffered_cancel": "passed",
                    "source_isolation": "passed",
                    "ttl": "passed",
                    "debounce_off": "passed",
                    "completion_reporting": "passed",
                    "terminal_cancel": "passed",
                    "audio_played": False,
                }
            )
        )
        success = True
    finally:
        try:
            command("service", "stop")
            stopped = True
        finally:
            provider.shutdown()
            if success and stopped:
                shutil.rmtree(root)
            else:
                print("Private HTTP fixture retained:", root)


if __name__ == "__main__":
    main()
