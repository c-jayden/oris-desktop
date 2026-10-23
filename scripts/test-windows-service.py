#!/usr/bin/env python3
"""Run the actual independent Windows artifacts in one new private dataset.

Requires an interactive Windows logon and the real SDK-built development output.
No GUI, source/device worker, real mailbox, production data or login task is used.
"""

import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
import shutil
import uuid


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--artifacts", required=True)
    parser.add_argument("--output", required=True)
    args = parser.parse_args()
    if os.name != "nt":
        parser.error(
            "Native Windows execution required; a cross-typecheck is not acceptance."
        )
    artifacts = Path(args.artifacts).resolve()
    manifest = json.loads(
        (artifacts / "development-artifacts.json").read_text(encoding="utf-8")
    )
    if (
        manifest.get("installed") is not False
        or manifest.get("windows_installation_contract") != 0
    ):
        raise RuntimeError("Use isolated development artifacts only.")
    fixture = Path(tempfile.mkdtemp(prefix="oris-windows-native-")).resolve()
    data = fixture / "data"
    environment = os.environ.copy()
    environment["LOCALAPPDATA"] = str(fixture / "local")
    environment["APPDATA"] = str(fixture / "roaming")
    binary = artifacts / "oris.exe"
    service = artifacts / "oris-service.exe"
    resources = artifacts / "resources"
    checks = {}
    report = {
        "checks": checks,
        "expected_checks": 16,
        "completed": False,
        "fixture": str(fixture),
        "workers_enabled": False,
        "windows_runtime": True,
        "limits": [
            "Actual native development execution only; no installed migration, login supervision, GUI quit/reconnect, permissions, hotkey delivery, notification identity, audio/camera, sleep/wake or crash recovery is accepted."
        ],
    }

    def cli(words, body=None, success=True):
        result = subprocess.run(
            [str(binary), "--data-dir", str(data), *words],
            input=None if body is None else json.dumps(body),
            encoding="utf-8",
            capture_output=True,
            env=environment,
            timeout=110,
        )
        if (result.returncode == 0) != success:
            raise RuntimeError(
                "CLI outcome differs for "
                + words[0]
                + "; inspect the private fixture logs."
            )
        return json.loads(result.stdout) if success else result

    def call(method, body=None, key=None, revision=None, success=True):
        words = ["call", method, "--params-stdin"]
        if key:
            words += ["--request-key", key]
        if revision is not None:
            words += ["--expected-revision", str(revision)]
        return cli(words, {} if body is None else body, success)

    try:
        result = subprocess.run(
            [str(binary), "--help"], env=environment, capture_output=True, timeout=15
        )
        checks["cli_help_runs_without_opening_business_data"] = (
            result.returncode == 0 and not data.exists()
        )
        cli(["service", "status"], success=False)
        checks["status_does_not_start_or_create_dataset"] = not data.exists()
        started = cli(
            [
                "service",
                "start",
                "--resources",
                str(resources),
                "--service-binary",
                str(service),
                "--no-workers",
            ]
        )
        checks["native_service_becomes_rpc_ready"] = (
            started["service"]["workers_enabled"] is False
        )
        status = cli(["service", "status"])
        checks["new_cli_process_connects_after_launcher_exits"] = (
            status.get("workers_enabled") is False
            and status["host"]["pid"] == started["service"]["host"]["pid"]
        )
        duplicate = cli(["service", "start"])
        checks["start_is_idempotent"] = duplicate.get("already_running") is True
        contender = subprocess.run(
            [
                str(service),
                "--data-dir",
                str(data),
                "--resources",
                str(resources),
                "--no-workers",
                "--background",
            ],
            env=environment,
            capture_output=True,
            timeout=15,
        )
        checks["second_executor_cannot_claim_live_dataset"] = contender.returncode != 0
        initial = call("secrets.status")
        revision = initial["summary"]["revision"]
        value = "synthetic-" + str(uuid.uuid4())
        call(
            "save_secret",
            {"name": "summary", "value": value},
            key="native-provider",
            revision=revision,
        )
        saved = call("secrets.status")
        checks["provider_revision_advances_without_secret_return"] = saved["summary"][
            "revision"
        ] == revision + 1 and value not in json.dumps(saved)
        call(
            "save_secret",
            {"name": "summary", "value": "stale"},
            key="stale-provider",
            revision=revision,
            success=False,
        )
        checks["stale_provider_write_keeps_committed_revision"] = (
            call("secrets.status")["summary"]["revision"]
            == saved["summary"]["revision"]
        )
        encrypted = data / ".env.dpapi"
        checks["managed_values_are_ciphertext_in_the_dataset"] = (
            encrypted.is_file()
            and value.encode() not in encrypted.read_bytes()
            and not (data / ".env").exists()
        )
        checks["control_credential_is_dataset_scoped_ciphertext"] = (
            data / "control/owner.dpapi"
        ).is_file() and not (data / "control/owner.token").exists()
        checks["no_global_legacy_credential_store_is_used"] = not (
            fixture / "local/com.jaydenh.oris/credentials"
        ).exists()
        cli(["service", "stop"])
        cli(["service", "status"], success=False)
        checks["explicit_stop_is_confirmed_and_query_does_not_restart"] = True
        prepared = cli(["service", "prepare"])
        checks["offline_prepare_keeps_workers_stopped"] = (
            prepared["phase"] == "ready" and prepared["workers_started"] is False
        )
        checks["prepared_receipt_and_external_fence_validate"] = (
            cli(["service", "recovery-status"])["phase"] == "ready"
            and (data / "control/replay-fence.json").is_file()
        )
        resumed = cli(["service", "start"])
        checks["restart_preserves_disabled_workers"] = (
            resumed["service"]["workers_enabled"] is False
        )
        checks["encrypted_values_and_revision_survive_restart"] = (
            call("secrets.status")["summary"]["revision"]
            == saved["summary"]["revision"]
        )
        if len(checks) != report["expected_checks"] or not all(checks.values()):
            raise RuntimeError("A native Windows check failed; inspect the report.")
        report["completed"] = True
    finally:
        try:
            cli(["service", "stop"])
            report["owned_service_stopped"] = True
        except Exception:
            report["owned_service_stopped"] = False
        report["passed"] = (
            report["completed"]
            and report["owned_service_stopped"]
            and all(checks.values())
        )
        report["fixture_removed"] = False
        if report["owned_service_stopped"]:
            shutil.rmtree(fixture)
            report["fixture_removed"] = True
        Path(args.output).write_text(
            json.dumps(report, indent=2) + "\n", encoding="utf-8"
        )
        print(json.dumps(report, indent=2))
    if not report["owned_service_stopped"]:
        raise RuntimeError(
            "Stop is unconfirmed; retain the fixture and inspect its exact Service before cleanup."
        )


if __name__ == "__main__":
    main()
