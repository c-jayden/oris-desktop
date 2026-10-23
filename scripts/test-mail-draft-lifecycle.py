#!/usr/bin/env python3
"""Use a loopback peer that closes TLS; never authenticate to a real mailbox."""

import json
from pathlib import Path
import socket
import sqlite3
import subprocess
import tempfile
import shutil
import threading
import uuid


def main():
    root = Path(__file__).resolve().parent.parent
    data = Path(tempfile.mkdtemp(prefix="oris-mail-owned-", dir="/tmp")).resolve()
    binary = root / "src-tauri/target/debug/oris"
    listener = socket.socket()
    listener.bind(("127.0.0.1", 0))
    listener.listen()
    listener.settimeout(0.2)
    port = listener.getsockname()[1]
    stopped = threading.Event()

    def close_tls():
        while not stopped.is_set():
            try:
                connection, _ = listener.accept()
                with connection:
                    connection.settimeout(1)
                    try:
                        connection.recv(4096)
                    except OSError:
                        pass
            except socket.timeout:
                continue
            except OSError:
                break

    peer = threading.Thread(target=close_tls, daemon=True)
    peer.start()

    def cli(*words, params=None, key=None):
        command = [str(binary), "--data-dir", str(data), *words]
        if params is not None:
            command.append("--params-stdin")
        if key:
            command += ["--request-key", key]
        result = subprocess.run(
            command,
            input=json.dumps(params) if params is not None else None,
            capture_output=True,
            text=True,
            timeout=120,
        )
        if result.returncode:
            raise RuntimeError(result.stderr)
        return json.loads(result.stdout)

    try:
        cli(
            "service",
            "start",
            "--resources",
            str(root / "src-tauri/resources"),
            "--no-workers",
        )
        draft = {
            "id": str(uuid.uuid4()),
            "revision": 0,
            "name": "Loopback draft fixture",
            "kind": "mail",
            "enabled": True,
            "sensitivity": "normal",
            "summary_enabled": False,
            "token_hint": None,
            "created_at": 1,
            "config": {
                "host": "127.0.0.1",
                "port": port,
                "username": "fixture@example.test",
                "mailbox": "INBOX",
                "credential_mode": "managed",
            },
        }

        def save(value, key, source=draft):
            return cli(
                "call",
                "mail_setup",
                params={"draft": source, "password": value, "save": True},
                key=key,
            )

        first = save("fixture-draft-one", "draft-one")
        assert first["value"]["saved"] and not first["value"]["activated"]
        one = cli("mail", "drafts")[0]
        one_variable = one["source"]["config"]["secret_env"]
        second = save("fixture-draft-two", "draft-two")
        assert second["value"]["saved"] and not second["value"]["activated"]
        two = cli("mail", "drafts")[0]
        two_variable = two["source"]["config"]["secret_env"]
        assert one["setup_id"] != two["setup_id"] and one_variable != two_variable
        environment = (data / ".env").read_text()
        assert (
            "fixture-draft-one" not in environment
            and "fixture-draft-two" in environment
        )
        assert "fixture-draft-two" not in json.dumps(two)
        duplicate = save("fixture-draft-two", "draft-two")
        assert (
            duplicate["operation"]["id"] == second["operation"]["id"]
            and duplicate["result_available"] is False
        )
        cli("mail", "discard-draft", params={"id": one["setup_id"]}, key="discard-old")
        assert cli("mail", "drafts")[0]["setup_id"] == two["setup_id"]
        cli("service", "stop")
        # Test-only crash state on a stopped synthetic dataset. File credentials,
        # current receipts and the database itself are never restored from backup.
        with sqlite3.connect(data / "oris.sqlite") as database:
            database.execute(
                "UPDATE mail_setup_attempts SET state='testing' WHERE id=?",
                [two["setup_id"]],
            )
        cli("service", "start", "--no-workers")
        recovered = cli("mail", "drafts")[0]
        assert (
            recovered["state"] == "interrupted"
            and recovered["setup_id"] == two["setup_id"]
        )
        assert "fixture-draft-two" in (data / ".env").read_text()
        retried = save("", "retry-saved-draft", recovered["source"])
        assert retried["value"]["saved"] and not retried["value"]["activated"]
        latest = cli("mail", "drafts")[0]
        assert latest["source"]["config"]["secret_env"] == two_variable
        cli(
            "mail",
            "discard-draft",
            params={"id": latest["setup_id"]},
            key="discard-latest",
        )
        assert cli("mail", "drafts") == []
        assert "fixture-draft-two" not in (data / ".env").read_text()
        assert not any(source["kind"] == "mail" for source in cli("sources", "list"))
        cli("service", "stop")
        report = {
            "checks": {
                "failed_probe_never_enables_a_source": True,
                "latest_failed_draft_retains_its_private_value": True,
                "superseded_failed_value_is_collected": True,
                "draft_query_never_returns_authorization_code": True,
                "same_request_key_does_not_allocate_another_credential": True,
                "stale_discard_cannot_remove_newer_draft": True,
                "restart_marks_interrupted_probe_without_replaying_it": True,
                "retry_reuses_saved_value_without_plaintext_retrieval": True,
                "explicit_discard_collects_last_unreferenced_value": True,
            },
            "limits": [
                "Synthetic private dataset; source/device workers disabled.",
                "Only a loopback TLS-closing peer is contacted; no real mailbox or user credential used.",
                "Concurrency/live-session/commit-failure behavior is covered by injected-reader/storage tests separately.",
            ],
        }
        (
            root / "docs/service-refactor/verification/mail-draft-lifecycle.json"
        ).write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps(report, indent=2))
    finally:
        confirmed = False
        try:
            confirmed = cli("service", "stop").get("state") == "stopped"
        except (RuntimeError, subprocess.SubprocessError):
            pass
        stopped.set()
        listener.close()
        peer.join(timeout=2)
        if confirmed:
            shutil.rmtree(data)
        else:
            print("Fixture retained because Service stop is unconfirmed: " + str(data))


if __name__ == "__main__":
    main()
