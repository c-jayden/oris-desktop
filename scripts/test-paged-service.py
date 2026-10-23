#!/usr/bin/env python3
"""Build a private synthetic fixture and verify paging/chunked content transport.

--keep-running retains the fixture Service for native GUI acceptance. It never
loads production state, starts native/source workers, or calls a model/provider.
"""

import argparse
import json
import os
from pathlib import Path
import sqlite3
import socket
import struct
import subprocess
import shutil
import tempfile
import time


def check_interleaved_content(data, message_id):
    """A control request issued during a real body transfer must not wait for EOF."""

    def send(client, value):
        payload = json.dumps(value).encode()
        client.sendall(struct.pack(">I", len(payload)) + payload)

    def receive(client):
        def exact(count):
            output = bytearray()
            while len(output) < count:
                piece = client.recv(count - len(output))
                if not piece:
                    raise RuntimeError("Truncated fixture response")
                output.extend(piece)
            return output

        size = struct.unpack(">I", exact(4))[0]
        assert 0 < size <= 1024 * 1024
        return json.loads(exact(size))

    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(10)
        client.connect(str(data / "control/owner.sock"))
        send(
            client,
            {
                "jsonrpc": "2.0",
                "id": 1,
                "method": "session.authenticate",
                "params": {"token": (data / "control/owner.token").read_text()},
            },
        )
        assert receive(client)["result"]["authenticated"]
        send(
            client,
            {
                "jsonrpc": "2.0",
                "id": 10,
                "method": "messages.detail",
                "params": {"id": message_id},
            },
        )
        first = receive(client)
        assert first["id"] == 10 and "chunk" in first
        send(client, {"jsonrpc": "2.0", "id": 11, "method": "service.status"})
        complete = False
        control = False
        while not (complete and control):
            response = receive(client)
            if response["id"] == 11:
                assert not complete and response["result"]["state"] == "ready"
                control = True
            else:
                assert response["id"] == 10
                complete = response["chunk"]["index"] + 1 == response["chunk"]["total"]
        return True


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--keep-running", action="store_true")
    parser.add_argument("--state", type=Path)
    args = parser.parse_args()
    root = Path(__file__).resolve().parent.parent
    binary = root / "src-tauri/target/debug"
    data = Path(tempfile.mkdtemp(prefix="oris-paged-qa-", dir="/tmp"))
    environment = {
        key: value for key, value in os.environ.items() if not key.startswith("ORIS_")
    }

    def call(method, params=None, key=None, revision=None):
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
        if revision is not None:
            command += ["--expected-revision", str(revision)]
        result = subprocess.run(
            command,
            input=json.dumps(params or {}),
            text=True,
            capture_output=True,
            timeout=90,
            env=environment,
        )
        if result.returncode:
            raise RuntimeError(result.stderr)
        return json.loads(result.stdout)

    def start(log):
        process = subprocess.Popen(
            [
                str(binary / "oris-service"),
                "--data-dir",
                str(data),
                "--resources",
                str(root / "src-tauri/resources"),
                "--no-workers",
            ],
            stdout=log,
            stderr=log,
            env=environment,
        )
        deadline = time.monotonic() + 90
        while time.monotonic() < deadline:
            if process.poll() is not None:
                raise RuntimeError(
                    f"Fixture service exited; inspect {data / 'service.log'}"
                )
            if (data / "control/owner.sock").exists():
                try:
                    call("service.status")
                    return process
                except RuntimeError:
                    pass
            time.sleep(0.1)
        process.terminate()
        process.wait(timeout=10)
        raise RuntimeError("Fixture service readiness timed out")

    with (data / "service.log").open("wb") as log:
        service = start(log)
        try:
            settings = call("settings.get")
            call(
                "update_settings",
                {"patch": {"onboarding_completed": True, "salutation": "QA fixture"}},
                "fixture-settings",
                settings["revision"],
            )
            jobs = []
            for index in range(65):
                result = call(
                    "submit_speech",
                    {"text": f"QA fixture message {index + 1:02d}"},
                    f"fixture-message-{index}",
                )
                jobs.append(result["value"])
            call("service.stop")
            service.wait(timeout=10)
            assert service.returncode == 0

            # This database belongs to this test and its executor is stopped.
            # Deliberately large evidence would otherwise require a real mailbox.
            large = "QA 原文。Retained source evidence.🙂\n" * 35000
            assert len(large.encode()) > 1024 * 1024
            with sqlite3.connect(data / "oris.sqlite") as connection:
                for job in jobs[:6]:
                    connection.execute(
                        "UPDATE jobs SET status='completed',data=json_set(data,'$.status','completed') WHERE id=?",
                        (job["id"],),
                    )
                job = jobs[-1]
                connection.execute(
                    "UPDATE jobs SET data=json_set(data,'$.kind','event','$.title','QA 长原文 · 隔离测试','$.source_name','QA fixture','$.text','QA summary: evidence is retained for reading.','$.original_text',?,'$.summary_mode','ai','$.output_language','zh') WHERE id=?",
                    (large, job["id"]),
                )
                connection.execute(
                    "UPDATE events SET data=json_set(data,'$.title','QA retained original','$.body',?) WHERE id=?",
                    (large, job["event_ids"][0]),
                )

            service = start(log)
            metadata = call("workspace.get")
            assert metadata["query_contract"] == "paged-v1" and metadata["events"] == []
            assert metadata["counts"] == {"unspoken": 59, "queued": 59, "total": 65}
            assert len(json.dumps(metadata).encode()) < 64000
            first = call(
                "messages.list", {"view": "pending", "archived": False, "limit": 50}
            )
            assert len(first["items"]) == 50 and first["next"] is not None
            second = call(
                "messages.list",
                {
                    "view": "pending",
                    "archived": False,
                    "limit": 50,
                    "before": first["next"],
                },
            )
            assert len(second["items"]) == 9 and second["next"] is None
            assert len({row["id"] for row in first["items"] + second["items"]}) == 59
            assert all(
                "original_text" not in row and row["detail_loaded"] is False
                for row in first["items"]
            )
            detail = call("messages.detail", {"id": jobs[-1]["id"]})
            assert (
                detail["events"][0]["body"] == large
                and detail["job"]["original_text"] == ""
            )
            check_interleaved_content(data, jobs[-1]["id"])
            report = {
                "checks": {
                    "metadata_has_no_message_bodies": True,
                    "stable_pages_cover_59_pending_records": True,
                    "multi_megabyte_original_round_trips": True,
                    "control_interleaves_with_large_body": True,
                    "native_workers_disabled": True,
                },
                "counts": metadata["counts"],
                "metadata_bytes": len(json.dumps(metadata).encode()),
                "original_bytes": len(large.encode()),
                "limits": [
                    "Synthetic fixture only; no native device, source worker, model, real mailbox or installed app was exercised."
                ],
            }
            output = root / "docs/service-refactor/verification/paged-service.json"
            output.write_text(json.dumps(report, indent=2) + "\n")
            state = {
                "data_dir": str(data),
                "service_pid": service.pid,
                "report": report,
            }
            if args.state:
                args.state.parent.mkdir(parents=True, exist_ok=True)
                args.state.write_text(json.dumps(state, indent=2) + "\n")
                args.state.chmod(0o600)
            print(json.dumps(state, indent=2), flush=True)
            if args.keep_running:
                service.wait()
            else:
                call("service.stop")
                service.wait(timeout=10)
        finally:
            if service.poll() is None:
                service.terminate()
                try:
                    service.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    service.kill()
                    service.wait()
            if service.poll() is not None:
                shutil.rmtree(data)


if __name__ == "__main__":
    main()
