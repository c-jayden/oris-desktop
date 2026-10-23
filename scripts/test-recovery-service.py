#!/usr/bin/env python3
"""Exercise offline preparation and replay-fence startup using disposable data.

The stale database replacement below is intentionally test-only. Production
recovery commands never restore an old snapshot over the current database.
"""

import json
import fcntl
from pathlib import Path
import shutil
import subprocess
import tempfile


def main():
    root = Path(__file__).resolve().parent.parent
    data = Path(tempfile.mkdtemp(prefix="oris-recovery-fixture-", dir="/tmp")).resolve()
    binary = root / "src-tauri/target/debug/oris"

    def cli(*words, params=None, key=None, directory=None):
        command = [str(binary), "--data-dir", str(directory or data), *words]
        if params is not None:
            command.append("--params-stdin")
        if key:
            command += ["--request-key", key]
        result = subprocess.run(
            command,
            input=json.dumps(params) if params is not None else None,
            capture_output=True,
            text=True,
            timeout=100,
        )
        if result.returncode:
            raise RuntimeError(result.stderr)
        return json.loads(result.stdout)

    def call(method, params=None, key=None):
        return cli("call", method, params=params or {}, key=key)

    try:
        cli(
            "service",
            "start",
            "--resources",
            str(root / "src-tauri/resources"),
            "--no-workers",
        )
        first = call(
            "submit_speech", {"text": "Recovery fixture first"}, "recovery-first"
        )
        for command in ["prepare", "backup", "recovery-status"]:
            try:
                cli("service", command)
                raise AssertionError("Offline command accepted a running executor")
            except RuntimeError as error:
                assert "running" in str(error)
        assert not (data / "backups").exists()
        cli("service", "stop")
        prepared = cli("service", "prepare")
        assert prepared["phase"] == "ready" and not prepared["workers_started"]
        assert Path(prepared["backup"]).joinpath("manifest.json").is_file()
        older = Path(cli("service", "backup")["backup"])
        cli("service", "start", "--no-workers")
        second = call(
            "submit_speech",
            {"text": "Recovery fixture acknowledged"},
            "recovery-second",
        )
        acknowledged = json.loads((data / "control/replay-fence.json").read_text())
        assert acknowledged["revision"] > prepared["durable_revision"]
        cli("service", "stop")
        latest = Path(cli("service", "backup")["backup"])
        # No live executor and no writeable SQLite connection exists here.
        shutil.copy2(older / "oris.sqlite", data / "oris.sqlite")
        try:
            cli("service", "start", "--no-workers")
            raise AssertionError("An older database passed its replay fence")
        except RuntimeError as error:
            assert "exited before ready" in str(error)
        assert not (data / "control/owner.sock").exists()
        assert "Recovery required" in (data / "logs/service-process.log").read_text()
        # Restore the latest test-only copy, keeping the current fence/credentials.
        shutil.copy2(latest / "oris.sqlite", data / "oris.sqlite")
        cli("service", "recovery-status")
        cli("service", "start", "--no-workers")
        duplicate = call(
            "submit_speech",
            {"text": "Recovery fixture acknowledged"},
            "recovery-second",
        )
        assert (
            duplicate["operation"]["id"] == second["operation"]["id"]
            and duplicate["result_available"] is False
        )
        messages = call("messages.list", {"limit": 10})["items"]
        assert {message["id"] for message in messages} == {
            first["value"]["id"],
            second["value"]["id"],
        }
        cli("service", "stop")
        migration_root = Path(
            tempfile.mkdtemp(prefix="oris-migration-fixture-", dir="/tmp")
        ).resolve()
        legacy = migration_root / "legacy"
        legacy.mkdir(mode=0o700)
        migrated = migration_root / "current"
        cli(
            "service",
            "start",
            "--resources",
            str(root / "src-tauri/resources"),
            "--no-workers",
            directory=legacy,
        )
        old = cli(
            "call",
            "submit_speech",
            params={"text": "Legacy migration fixture"},
            key="legacy-first",
            directory=legacy,
        )
        cli("service", "stop", directory=legacy)
        original = (legacy / "oris.sqlite").read_bytes()
        cli("service", "migrate", "--legacy-data-dir", str(legacy), directory=migrated)
        assert (legacy / "oris.sqlite").read_bytes() == original
        cli(
            "service",
            "start",
            "--resources",
            str(root / "src-tauri/resources"),
            "--no-workers",
            directory=migrated,
        )
        assert (
            cli("call", "messages.list", params={"limit": 10}, directory=migrated)[
                "items"
            ][0]["id"]
            == old["value"]["id"]
        )
        with (legacy / "instance.lock").open("r+") as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                raise AssertionError("Migrated executor did not retain the legacy lock")
            except BlockingIOError:
                pass
        try:
            cli("service", "start", "--no-workers", directory=legacy)
            raise AssertionError("Legacy executor started beside the migrated owner")
        except RuntimeError as error:
            assert "owns storage" in str(error)
        cli("service", "stop", directory=migrated)
        with (legacy / "instance.lock").open("r+") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            try:
                cli("service", "start", "--no-workers", directory=migrated)
                raise AssertionError("Migrated executor ignored the live legacy owner")
            except RuntimeError as error:
                assert "exited before ready" in str(error)
        cli("service", "reconcile", directory=migrated)
        assert cli("service", "recovery-status", directory=migrated)[
            "legacy_data_dir"
        ] == str(legacy)
        report = {
            "checks": {
                "running_executor_refused_before_backup": True,
                "offline_backup_and_preparation_complete": True,
                "acknowledgement_advances_external_fence": True,
                "stale_database_cannot_start_workers_or_control": True,
                "latest_data_and_request_deduplication_preserved": True,
                "legacy_copy_preserves_original_and_message_ids": True,
                "legacy_lock_retained_for_migrated_service_lifetime": True,
                "either_executor_refuses_a_live_peer": True,
                "reconciliation_retains_legacy_lock_binding": True,
            },
            "limits": [
                "Disposable synthetic data; native/source/device workers disabled.",
                "Test-only stale/latest database copies, never a production rollback.",
                "Application bundle replacement, launchd registration and signed upgrade acceptance remain separate.",
            ],
        }
        (root / "docs/service-refactor/verification/recovery-service.json").write_text(
            json.dumps(report, indent=2) + "\n"
        )
        print(json.dumps(report, indent=2))
    finally:
        confirmed = True
        for directory in (
            [data]
            + ([migrated] if "migrated" in locals() else [])
            + ([legacy] if "legacy" in locals() else [])
        ):
            try:
                confirmed = (
                    cli("service", "stop", directory=directory).get("state")
                    == "stopped"
                    and confirmed
                )
            except (RuntimeError, subprocess.SubprocessError):
                confirmed = False
        if confirmed:
            shutil.rmtree(data)
            if "migration_root" in locals():
                shutil.rmtree(migration_root)
        else:
            print(
                "Recovery fixtures retained because stop is unconfirmed: " + str(data)
            )


if __name__ == "__main__":
    main()
