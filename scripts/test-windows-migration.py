#!/usr/bin/env python3
"""Actual Windows migration checks with an inert renamed CLI and synthetic DB.

No old user app/profile/credential directory, login task or production path is
used. Executable image fencing is checked with CreateProcess, not only file I/O.
"""

import argparse
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import tempfile
import time


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--artifacts", required=True)
    parser.add_argument("--output", required=True)
    args = parser.parse_args()
    if os.name != "nt":
        parser.error(
            "Actual interactive Windows execution required; this script is not a native success stub."
        )
    artifacts = Path(args.artifacts).resolve()
    fixture = Path(tempfile.mkdtemp(prefix="oris-win-migrate-")).resolve()
    seed = fixture / "seed"
    legacy = fixture / "legacy"
    target = fixture / "new"
    program = fixture / "old-program"
    program.mkdir()
    legacy.mkdir()
    helper = program / "oris-desktop.exe"
    shutil.copy2(artifacts / "oris.exe", helper)
    for dll in artifacts.glob("*.dll"):
        shutil.copy2(dll, program / dll.name)
    env = os.environ.copy()
    env["LOCALAPPDATA"] = str(fixture / "local")
    env["APPDATA"] = str(fixture / "roaming")
    binary = artifacts / "oris.exe"
    checks = {}
    owned = None
    report = {
        "checks": checks,
        "completed": False,
        "expected_checks": 7,
        "fixture": str(fixture),
        "limits": [
            "Synthetic/inert development migration only. No real legacy app, global credentials/profile, installed binding/startup/task/package identity, signing transition or production migration is accepted."
        ],
    }

    def cli(data, *words, body=None, success=True):
        command = [str(binary), "--data-dir", str(data), *words]
        if body is not None:
            command.append("--params-stdin")
        result = subprocess.run(
            command,
            input=None if body is None else json.dumps(body),
            encoding="utf-8",
            env=env,
            capture_output=True,
            timeout=120,
        )
        if (result.returncode == 0) != success:
            raise RuntimeError(
                "Migration CLI outcome differs; inspect the private fixture."
            )
        return json.loads(result.stdout) if success else result

    def migrate(success=True):
        return cli(
            target,
            "service",
            "migrate",
            "--legacy-data-dir",
            str(legacy),
            "--legacy-executable",
            str(helper),
            "--legacy-credentials-dir",
            str(fixture / "absent-old-credentials"),
            success=success,
        )

    try:
        baseline = subprocess.run(
            [str(helper), "--runtime-role"],
            capture_output=True,
            env=env,
            timeout=15,
            check=True,
        )
        assert json.loads(baseline.stdout)["role"] == "cli"
        cli(
            seed,
            "service",
            "start",
            "--resources",
            str(artifacts / "resources"),
            "--service-binary",
            str(artifacts / "oris-service.exe"),
            "--no-workers",
        )
        with (
            sqlite3.connect(seed / "oris.sqlite") as source,
            sqlite3.connect(legacy / "oris.sqlite") as destination,
        ):
            source.backup(destination)
        (legacy / ".env").write_text(
            "ORIS_SUMMARY_API_KEY='synthetic-legacy-value'\n", encoding="utf-8"
        )
        # The helper is a known new CLI, renamed only to simulate the old image.
        # Event observation keeps it alive without running collectors/business code.
        owned = subprocess.Popen(
            [str(helper), "--data-dir", str(seed), "events", "watch"],
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        time.sleep(0.2)
        assert owned.poll() is None
        migrate(False)
        checks["running_old_image_refused_before_backup"] = (
            not (legacy / "backups").exists() and not target.exists()
        )
        owned.terminate()
        owned.wait(timeout=10)
        owned = None
        cli(seed, "service", "stop")
        before = (legacy / "oris.sqlite").read_bytes()
        migrated = migrate()
        checks["copy_once_preserves_original_database"] = (
            migrated["phase"] == "ready"
            and (legacy / "oris.sqlite").read_bytes() == before
        )
        checks["only_staged_plaintext_is_converted"] = (
            (legacy / ".env").exists()
            and not (target / ".env").exists()
            and (target / ".env.dpapi").is_file()
        )
        cli(
            target,
            "service",
            "start",
            "--resources",
            str(artifacts / "resources"),
            "--service-binary",
            str(artifacts / "oris-service.exe"),
            "--no-workers",
        )
        status = cli(target, "secrets", "status")
        checks["converted_provider_is_available_without_plaintext_return"] = status[
            "summary"
        ]["configured"] is True and "synthetic-legacy-value" not in json.dumps(status)
        blocked = False
        try:
            process = subprocess.Popen(
                [str(helper), "--runtime-role"],
                env=env,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
            )
            process.communicate(timeout=15)
        except OSError:
            blocked = True
        checks["live_new_service_blocks_old_createprocess"] = blocked
        cli(target, "service", "stop")
        with sqlite3.connect(legacy / "oris.sqlite") as database:
            database.execute(
                "INSERT INTO meta(key,value) VALUES('notification_cursor','changed-by-synthetic-old-writer') ON CONFLICT(key) DO UPDATE SET value=excluded.value"
            )
        cli(target, "service", "start", "--no-workers", success=False)
        checks["old_source_change_requires_explicit_reconciliation"] = True
        migrate(False)
        checks["existing_target_is_not_merged_or_replaced"] = True
        if len(checks) != report["expected_checks"] or not all(checks.values()):
            raise RuntimeError("A Windows migration boundary check failed.")
        report["completed"] = True
    finally:
        if owned is not None and owned.poll() is None:
            owned.terminate()
            owned.wait(timeout=10)
        stopped = True
        for data in [seed, target]:
            try:
                stopped = (
                    cli(data, "service", "stop").get("state") == "stopped" and stopped
                )
            except Exception:
                stopped = False
        report["owned_services_stopped"] = stopped
        report["passed"] = report["completed"] and stopped and all(checks.values())
        report["fixture_removed"] = False
        if stopped:
            shutil.rmtree(fixture)
            report["fixture_removed"] = True
        Path(args.output).write_text(
            json.dumps(report, indent=2) + "\n", encoding="utf-8"
        )
        print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
