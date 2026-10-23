#!/usr/bin/env python3
"""Check revisioned theme migration through the real private control interface.

No Keychain adapter, source/device worker, GUI or production dataset is used.
"""

import json
from pathlib import Path
import subprocess
import shutil
import tempfile


def main():
    root = Path(__file__).resolve().parent.parent
    fixture = Path(
        tempfile.mkdtemp(prefix="oris-config-migration-", dir="/tmp")
    ).resolve()
    binary = root / "src-tauri/target/debug/oris"
    directories = [fixture / "import", fixture / "explicit"]

    def cli(directory, *words, params=None, key=None, revision=None):
        command = [str(binary), "--data-dir", str(directory), *words]
        if params is not None:
            command.append("--params-stdin")
        if key:
            command += ["--request-key", key]
        if revision is not None:
            command += ["--expected-revision", str(revision)]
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

    def refused(action, phrase):
        try:
            action()
        except RuntimeError as error:
            assert phrase in str(error), str(error)
        else:
            raise AssertionError("Unversioned/stale migration was accepted")

    try:
        for directory in directories:
            cli(
                directory,
                "service",
                "start",
                "--resources",
                str(root / "src-tauri/resources"),
                "--no-workers",
            )
        data = directories[0]
        current = cli(data, "settings", "get")
        revision = current["revision"]
        before = (data / "config.toml").read_bytes()
        refused(
            lambda: cli(
                data,
                "call",
                "adopt_legacy_theme",
                params={"theme": "dark"},
                key="unversioned-theme",
            ),
            "revision_required",
        )
        assert (data / "config.toml").read_bytes() == before
        first = cli(
            data,
            "call",
            "adopt_legacy_theme",
            params={"theme": "dark"},
            key="theme-first",
            revision=revision,
        )
        assert first["value"] is None
        assert cli(data, "settings", "get")["settings"]["theme"] == "dark"
        workspace = cli(data, "call", "workspace.get", params={})
        assert workspace["configuration"]["client_theme_pending"] is False
        duplicate = cli(
            data,
            "call",
            "adopt_legacy_theme",
            params={"theme": "dark"},
            key="theme-first",
            revision=revision,
        )
        assert (
            duplicate["operation"]["id"] == first["operation"]["id"]
            and duplicate["result_available"] is False
        )
        operation = cli(
            data, "operations", "get", params={"id": first["operation"]["id"]}
        )
        assert any(
            resource["kind"] == "settings" for resource in operation["resources"]
        )
        current = cli(data, "settings", "get")
        assert current["revision"] == revision + 1
        cli(
            data,
            "settings",
            "update",
            params={"patch": {"theme": "light"}},
            key="explicit-new-theme",
            revision=current["revision"],
        )
        next_revision = cli(data, "settings", "get")["revision"]
        refused(
            lambda: cli(
                data,
                "call",
                "adopt_legacy_theme",
                params={"theme": "dark"},
                key="stale-theme",
                revision=current["revision"],
            ),
            "configuration_conflict",
        )
        cli(
            data,
            "call",
            "adopt_legacy_theme",
            params={"theme": "dark"},
            key="finished-theme-noop",
            revision=next_revision,
        )
        assert cli(data, "settings", "get")["settings"]["theme"] == "light"
        assert cli(data, "settings", "get")["revision"] == next_revision
        second = directories[1]
        current = cli(second, "settings", "get")
        cli(
            second,
            "settings",
            "update",
            params={"patch": {"theme": current["settings"]["theme"]}},
            key="explicit-same-theme",
            revision=current["revision"],
        )
        latest = cli(second, "settings", "get")
        cli(
            second,
            "call",
            "adopt_legacy_theme",
            params={"theme": "dark"},
            key="late-import",
            revision=latest["revision"],
        )
        assert (
            cli(second, "settings", "get")["settings"]["theme"]
            == current["settings"]["theme"]
        )
        assert (
            cli(second, "call", "workspace.get", params={})["configuration"][
                "client_theme_pending"
            ]
            is False
        )
        health = cli(data, "service", "status")
        assert (
            health["acceptance"] == "unverified"
            and health["installation"]["bound"] is False
        )
        assert "installation_migration" not in health["unavailable"]
        for directory in directories:
            assert not (directory / "legacy-credentials.json").exists(), (
                "Fixture startup entered the system-credential migration boundary"
            )
            cli(directory, "service", "stop")
        cli(data, "service", "start", "--no-workers")
        assert (
            cli(data, "settings", "get")["revision"] == next_revision
            and cli(data, "settings", "get")["settings"]["theme"] == "light"
        )
        cli(data, "service", "stop")
        report = {
            "checks": {
                "theme_import_requires_opening_revision": True,
                "same_request_key_deduplicates_import": True,
                "theme_change_and_pending_marker_commit_once": True,
                "stale_import_does_not_replace_explicit_theme": True,
                "same_value_explicit_theme_choice_closes_legacy_import": True,
                "restart_retains_theme_and_revision": True,
                "settings_operation_has_resource_link": True,
                "fixture_startup_never_reads_system_credentials": True,
                "bound_installation_is_separate_from_unverified_acceptance": True,
            },
            "limits": [
                "Disposable private data and real CLI/Service only; source/device workers disabled.",
                "Keychain behavior tested separately with injected readers, not actual user credentials.",
                "Native GUI argument forwarding is compile/transport verified separately; real production permission acceptance remains unverified.",
            ],
        }
        (root / "docs/service-refactor/verification/config-migration.json").write_text(
            json.dumps(report, indent=2) + "\n"
        )
        print(json.dumps(report, indent=2))
    finally:
        stopped = True
        for directory in directories:
            try:
                cli(directory, "service", "stop")
            except (RuntimeError, subprocess.TimeoutExpired):
                stopped = False
        if stopped:
            shutil.rmtree(fixture)
        else:
            print(f"Fixture retained because shutdown was not confirmed: {fixture}")


if __name__ == "__main__":
    main()
