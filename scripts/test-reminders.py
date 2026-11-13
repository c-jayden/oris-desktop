#!/usr/bin/env python3
"""Verify reminder controls and token reads with private data and no workers."""

import argparse
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import time
import uuid


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--package", type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parent.parent
    binary = (
        args.package / "Contents/MacOS"
        if args.package
        else root / "src-tauri/target/debug"
    )
    resources = (
        args.package / "Contents/Resources"
        if args.package
        else root / "src-tauri/resources"
    )
    environment = {
        key: value for key, value in os.environ.items() if not key.startswith("ORIS_")
    }
    with tempfile.TemporaryDirectory(
        prefix="oris-reminder-fixture-", dir="/tmp"
    ) as temporary:
        data = Path(temporary)
        process = None

        def call(method, params=None, key=None):
            if (
                key is None
                and not method.startswith("get_")
                and method not in ("service.status", "service.stop")
            ):
                key = str(uuid.uuid4())
            command = [
                str(binary / "oris"),
                "--data-dir",
                str(data),
                "call",
                method,
                "--params-stdin",
            ]
            if key:
                command += ["--request-key", key]
            result = subprocess.run(
                command,
                input=json.dumps(params or {}),
                capture_output=True,
                text=True,
                env=environment,
                timeout=30,
            )
            if result.returncode:
                raise RuntimeError(result.stderr)
            response = json.loads(result.stdout)
            return (
                response.get("value", response)
                if isinstance(response, dict)
                else response
            )

        def start(log):
            process = subprocess.Popen(
                [
                    str(binary / "oris-service"),
                    "--data-dir",
                    str(data),
                    "--resources",
                    str(resources),
                    "--no-workers",
                ],
                env=environment,
                stdout=log,
                stderr=log,
            )
            deadline = time.monotonic() + 30
            while time.monotonic() < deadline:
                if process.poll() is not None:
                    raise RuntimeError(
                        "Fixture service exited: " + (data / "fixture.log").read_text()
                    )
                try:
                    call("service.status")
                    return process
                except (RuntimeError, subprocess.TimeoutExpired):
                    time.sleep(0.1)
            raise RuntimeError("Fixture service did not become ready")

        with (data / "fixture.log").open("wb") as log:
            try:
                process = start(log)
                at = int(time.time() * 1000) + 3_600_000
                params = {"text": "Synthetic reminder; never play", "at": at}
                job = call("create_reminder", params, "reminder-create")
                duplicate = call("create_reminder", params, "reminder-create")
                assert any(
                    resource["kind"] == "job" and resource["id"] == job["id"]
                    for resource in duplicate["operation"]["resources"]
                )
                assert job["ready_at"] == at and job["expires_at"] is None
                assert len(call("get_reminders")) == 1
                call("job_action", {"id": job["id"], "action": "snooze"})
                snoozed = call("get_reminders")[0]
                assert (
                    590_000 < snoozed["ready_at"] - int(time.time() * 1000) <= 600_000
                )
                assert not snoozed["handled"] and snoozed["status"] == "queued"
                created = call("create_source", {"name": "Fixture", "kind": "webhook"})
                source_id = created["source"]["id"]
                for _ in range(2):
                    assert (
                        call("get_source_token", {"id": source_id})["token"]
                        == created["token"]
                    )
                with sqlite3.connect(data / "oris.sqlite") as connection:
                    assert (
                        connection.execute(
                            "SELECT COUNT(*) FROM control_operations WHERE method='get_source_token'"
                        ).fetchone()[0]
                        == 0
                    )
                call("service.stop")
                process.wait(timeout=15)
                process = start(log)
                assert call("get_reminders")[0]["ready_at"] == snoozed["ready_at"]
                assert (
                    call("get_source_token", {"id": source_id})["token"]
                    == created["token"]
                )
                call("job_action", {"id": job["id"], "action": "handled"})
                assert call("get_reminders")[0]["handled"]
                cancelled = call("create_reminder", params)
                call("job_action", {"id": cancelled["id"], "action": "cancel"})
                assert any(
                    item["id"] == cancelled["id"] and item["status"] == "cancelled"
                    for item in call("get_reminders")
                )
                print(
                    json.dumps(
                        {
                            "reminder_persistence": True,
                            "idempotency": True,
                            "snooze": True,
                            "completion": True,
                            "cancel": True,
                            "token_read_does_not_rotate_or_enter_operation_log": True,
                            "real_data_or_audio_used": False,
                        }
                    )
                )
            finally:
                if process is not None and process.poll() is None:
                    try:
                        call("service.stop")
                        process.wait(timeout=15)
                    except Exception:
                        process.terminate()
                        process.wait(timeout=15)


if __name__ == "__main__":
    main()
