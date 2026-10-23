#!/usr/bin/env python3
"""Native developer install/uninstall/code-cleanup acceptance in one private fixture.

Requires real Windows SDK-built artifacts and a sealed contract-0 development
package. Creates only its UUID task; no production identity/default/trust or GUI.
"""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--artifacts", required=True)
    parser.add_argument("--package", required=True)
    parser.add_argument("--output", required=True)
    args = parser.parse_args()
    if os.name != "nt":
        parser.error(
            "Native Windows execution required; source/typecheck is not acceptance."
        )
    artifacts = Path(args.artifacts).resolve()
    package = Path(args.package).resolve()
    artifact = json.loads(
        (artifacts / "development-artifacts.json").read_text(encoding="utf-8")
    )
    manifest = json.loads(
        (package / "service-package.json").read_text(encoding="utf-8")
    )
    if (
        artifact.get("windows_installation_contract") != 0
        or artifact.get("installed") is not False
    ):
        raise RuntimeError("Use captured development artifacts only.")
    if (
        manifest.get("development") is not True
        or manifest.get("installation_contract") != 0
    ):
        raise RuntimeError("Use a sealed contract-0 development package only.")
    fixture = Path(tempfile.mkdtemp(prefix="oris-installed-native-")).resolve()
    data = fixture / "data"
    code1 = fixture / "code-one"
    code2 = fixture / "code-two"
    binary = artifacts / "oris.exe"
    checks = {}
    report = {
        "checks": checks,
        "expected_checks": 21,
        "completed": False,
        "fixture": str(fixture),
        "workers_enabled": False,
        "limits": [
            "Native developer task/install/removal only. No real user data, GUI, device, production identity/default/trust or signed release is accepted.",
            "Power loss, simultaneous native deployment conflict and actual production uninstall/consent remain separate gates.",
        ],
    }

    def cli(words, body=None, success=True, executable=None):
        result = subprocess.run(
            [str(executable or binary), "--data-dir", str(data), *words],
            input=None if body is None else json.dumps(body),
            encoding="utf-8",
            capture_output=True,
            timeout=150,
        )
        if (result.returncode == 0) != success:
            raise RuntimeError(
                "Unexpected CLI outcome for "
                + words[0]
                + "; inspect private fixture logs."
            )
        return json.loads(result.stdout) if success else result

    def call(method, body=None, key=None, revision=None):
        words = ["call", method, "--params-stdin"]
        if key:
            words += ["--request-key", key]
        if revision is not None:
            words += ["--expected-revision", str(revision)]
        return cli(words, {} if body is None else body)

    def install(target):
        return cli(
            [
                "service",
                "install",
                "--package",
                str(package),
                "--target-app",
                str(target),
                "--allow-development-package",
                "--no-workers",
                "--no-start",
            ]
        )

    def names(root):
        return {str(p.relative_to(root)) for p in root.rglob("*") if p.is_file()}

    try:
        inspected = cli(
            [
                "service",
                "package-check",
                "--package",
                str(package),
                "--allow-development-package",
            ]
        )
        checks["sealed_package_check_opens_no_dataset"] = (
            inspected["installed"] is False and not data.exists()
        )
        cli(
            [
                "service",
                "start",
                "--resources",
                str(artifacts / "resources"),
                "--service-binary",
                str(artifacts / "oris-service.exe"),
                "--no-workers",
            ]
        )
        initial = call("secrets.status")["summary"]["revision"]
        call(
            "save_secret",
            {"name": "summary", "value": "synthetic-installed-fixture"},
            "fixture-provider",
            initial,
        )
        revision = call("secrets.status")["summary"]["revision"]
        cli(["service", "stop"])
        prepared = cli(["service", "prepare"])
        checks["offline_prepare_does_not_start_workers"] = (
            prepared["workers_started"] is False
        )
        first = install(code1)["binding"]
        state = cli(["service", "installation-status"])
        publication_file = data / "control/windows-publication.json"
        publication = json.loads(publication_file.read_text(encoding="utf-8"))
        checks["publication_intent_names_the_exact_ready_artifact"] = (
            publication["phase"] == "ready"
            and publication["database_id"] == first["database_id"]
            and publication["manifest_sha256"] == first["manifest_sha256"]
        )
        publication["phase"] = "binding-staged"
        publication_file.write_text(json.dumps(publication), encoding="utf-8")
        cli(["service", "start"], success=False)
        checks["interrupted_publication_blocks_ordinary_start"] = (
            cli(["service", "installation-status"])["task"]["enabled"] is False
        )
        reconciled = cli(["service", "reconcile-install", "--no-start"])
        checks["publication_recovery_reuses_the_exact_bound_task"] = (
            reconciled["binding"]["installation_id"] == first["installation_id"]
            and reconciled["started"] is False
        )
        state = cli(["service", "installation-status"])
        checks["no_start_registers_disabled_exact_task"] = (
            first["phase"] == "ready"
            and state["task"]["registered"] is True
            and state["task"]["enabled"] is False
        )
        cli(["service", "status"], success=False)
        checks["stopped_query_does_not_enable_task"] = (
            cli(["service", "installation-status"])["task"]["enabled"] is False
        )
        started = cli(["service", "start"])["service"]
        checks["installed_task_starts_without_workers"] = (
            started["workers_enabled"] is False and started["host"]["installed"] is True
        )
        checks["provider_revision_survives_code_publication"] = (
            call("secrets.status")["summary"]["revision"] == revision
        )
        removed = cli(["service", "uninstall"])
        state = cli(["service", "installation-status"])
        checks["uninstall_retains_data_and_current_backup"] = (
            removed["uninstalled"] is True
            and removed["data_preserved"] is True
            and (data / "oris.sqlite").is_file()
            and Path(removed["backup"]).is_dir()
        )
        cli(["service", "start"], success=False)
        checks["uninstalled_tombstone_refuses_ordinary_start"] = (
            state["binding"]["phase"] == "uninstalled"
            and state["task"]["registered"] is False
        )
        before = names(code1)
        cli(
            ["service", "cleanup-package", "--package", str(code1)],
            success=False,
            executable=code1 / "oris.exe",
        )
        checks["cleanup_cannot_delete_its_running_cli"] = names(code1) == before
        note = code1 / "unrecognized-fixture-note.txt"
        note.write_text("synthetic fixture only", encoding="utf-8")
        cli(["service", "cleanup-package", "--package", str(code1)], success=False)
        checks["cleanup_preserves_unknown_package_files"] = note.read_text(
            encoding="utf-8"
        ) == "synthetic fixture only" and names(code1) == before | {note.name}
        note.unlink()
        cleaned = cli(["service", "cleanup-package", "--package", str(code1)])
        checks["separate_cleanup_removes_only_captured_code"] = (
            cleaned["package_removed"] is True
            and not code1.exists()
            and (data / "oris.sqlite").is_file()
        )
        second = install(code2)["binding"]
        checks["explicit_reinstall_preserves_database_identity"] = (
            second["database_id"] == first["database_id"]
            and second["installation_id"] != first["installation_id"]
        )
        cli(["service", "start"])
        checks["reinstall_keeps_latest_provider_revision"] = (
            call("secrets.status")["summary"]["revision"] == revision
        )
        cli(["service", "stop"])
        again = cli(["service", "cleanup-package", "--package", str(code1)])
        checks["recorded_cleanup_is_forward_idempotent"] = (
            again.get("already_absent") is True
        )
        second_removed = cli(["service", "uninstall"])
        checks["second_uninstall_preserves_latest_data"] = (
            second_removed["uninstalled"] is True
            and (data / ".env.dpapi").is_file()
            and (data / "oris.sqlite").is_file()
        )
        cli(["service", "cleanup-package", "--package", str(code2)])
        checks["second_package_cleanup_finishes"] = (
            not code2.exists() and (data / "control/windows-deployment.json").is_file()
        )
        journal = json.loads(
            (data / "control/windows-install-journal.json").read_text(encoding="utf-8")
        )
        checks["developer_journal_never_claims_identity_or_user_default"] = (
            journal.get("identity") is None and journal.get("default_entry") is None
        )
        checks["only_recorded_task_is_removed"] = (
            cli(["service", "installation-status"])["task"]["registered"] is False
        )
        if len(checks) != report["expected_checks"] or not all(checks.values()):
            raise RuntimeError("A native installed-development check failed.")
        report["completed"] = True
    finally:
        report["owned_service_stopped"] = False
        report["owned_task_removed"] = False
        try:
            binding_path = data / "control/windows-deployment.json"
            if binding_path.exists():
                binding = json.loads(binding_path.read_text(encoding="utf-8"))
                if binding.get("phase") == "changing":
                    cli(["service", "reconcile-install", "--no-start"])
                cli(["service", "uninstall"])
                report["owned_task_removed"] = (
                    cli(["service", "installation-status"])["task"]["registered"]
                    is False
                )
            else:
                cli(["service", "stop"])
                report["owned_task_removed"] = True
            cli(["service", "stop"])
            report["owned_service_stopped"] = True
        except Exception:
            pass
        report["fixture_removed"] = False
        if report["owned_service_stopped"] and report["owned_task_removed"]:
            shutil.rmtree(fixture)
            report["fixture_removed"] = True
        report["passed"] = (
            report["completed"] and report["fixture_removed"] and all(checks.values())
        )
        Path(args.output).write_text(
            json.dumps(report, indent=2) + "\n", encoding="utf-8"
        )
        print(json.dumps(report, indent=2))
    if not report["fixture_removed"]:
        raise RuntimeError(
            "Owned task/process cleanup is unconfirmed; retain and inspect the exact fixture."
        )


if __name__ == "__main__":
    main()
