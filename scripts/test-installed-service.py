#!/usr/bin/env python3
"""Exercise native cutover/rollback and one disposable per-user launchd UUID.

Only synthetic data, a private HOME and temporary app paths are used. The only
signal targets a PID returned by that authenticated fixture and revalidated by
its exact executable/data arguments. No GUI or source/device worker is started.
"""

import argparse
import copy
import json
import os
from pathlib import Path
import plistlib
import shutil
import signal
import subprocess
import tempfile
import time
import uuid


def unregister_fixture_applications(fixture, target):
    registrar = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
    subprocess.run([registrar, "-u", str(target)], capture_output=True, timeout=30)
    # Public AppKit metadata API, not diagnostic output parsing. Inspect only
    # URLs beneath this disposable fixture; never reset the registry globally.
    source = (
        "import AppKit; import Foundation; let prefix="
        + json.dumps(str(fixture))
        + """+"/";
let urls=NSWorkspace.shared.urlsForApplications(withBundleIdentifier:"com.jaydenh.oris.release")+NSWorkspace.shared.urlsForApplications(withBundleIdentifier:"com.jaydenh.oris.release.client");
let remaining=urls.filter { $0.resolvingSymlinksInPath().path.hasPrefix(prefix) }.map { $0.path };
let data=try JSONSerialization.data(withJSONObject:remaining);print(String(data:data,encoding:.utf8)!)"""
    )
    result = subprocess.run(
        ["/usr/bin/xcrun", "swift", "-e", source],
        capture_output=True,
        text=True,
        check=True,
        timeout=60,
    )
    assert json.loads(result.stdout) == [], "Fixture application registration remains"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--package", required=True)
    parser.add_argument("--unsafe-package")
    parser.add_argument(
        "--installer",
        help="Separate CLI for validating installer changes against a signed package",
    )
    parser.add_argument(
        "--signing-identity",
        default="-",
        help="Existing matching identity for signed fixture predecessors/variants; no certificate is created",
    )
    args = parser.parse_args()
    root = Path(__file__).resolve().parent.parent
    source = Path(args.package)
    binary = (
        Path(args.installer).resolve(strict=True)
        if args.installer
        else source / "Contents/MacOS/oris"
    )
    fixture = Path(
        tempfile.mkdtemp(prefix="oris-installed-fixture-", dir="/tmp")
    ).resolve()
    home = fixture / "home"
    home.mkdir(mode=0o700)
    applications = fixture / "apps"
    applications.mkdir(mode=0o700)
    target = applications / "ORIS.app"
    data = home / ".oris"
    legacy = fixture / "legacy"
    legacy.mkdir(mode=0o700)
    environment = {**os.environ, "HOME": str(home)}
    job = None
    fixture_succeeded = False

    def cli(
        *words,
        directory=data,
        executable=binary,
        params=None,
        key=None,
        revision=None,
        default=False,
    ):
        command = [str(executable)]
        if not default:
            command += ["--data-dir", str(directory)]
        command += words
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
            env=environment,
            timeout=150,
        )
        if result.returncode:
            raise RuntimeError(result.stderr)
        return json.loads(result.stdout)

    def call(method, params=None, key=None, revision=None, directory=data):
        return cli(
            "call",
            method,
            params=params or {},
            key=key,
            revision=revision,
            directory=directory,
        )

    def install(package, supervised=False, executable=binary):
        words = [
            "service",
            "install",
            "--package",
            str(package),
            "--target-app",
            str(target),
            "--allow-development-package",
            "--no-workers",
        ]
        if not supervised:
            words.append("--no-supervisor")
        return cli(*words, executable=executable)

    def secret(value, key, directory=data):
        status = cli("secrets", "status", directory=directory)
        return cli(
            "secrets",
            "set",
            params={"name": "minimax", "value": value},
            key=key,
            revision=status["minimax"]["revision"],
            directory=directory,
        )

    def status():
        return cli("service", "status")

    def refused(action, phrase):
        try:
            action()
        except RuntimeError as error:
            assert phrase.lower() in str(error).lower(), str(error)
        else:
            raise AssertionError("Unsafe operation was accepted")

    def owned_pid():
        result = status()
        pid = result["host"]["pid"]
        command = subprocess.run(
            ["/bin/ps", "-p", str(pid), "-o", "command="],
            capture_output=True,
            text=True,
            check=True,
        ).stdout
        assert (
            str(target / "Contents/MacOS/oris-service") in command
            and str(data) in command
        )
        return pid

    def settings(patch, key):
        current = cli("settings", "get")
        return cli(
            "settings",
            "update",
            params={"patch": patch},
            key=key,
            revision=current["revision"],
        )

    try:
        cli(
            "service",
            "start",
            "--resources",
            str(source / "Contents/Resources"),
            "--service-binary",
            str(source / "Contents/MacOS/oris-service"),
            "--no-workers",
            directory=legacy,
        )
        first = call(
            "submit_speech",
            {"text": "Installed migration fixture"},
            "installed-first",
            directory=legacy,
        )
        secret("fixture-original-value", "fixture-secret-first", directory=legacy)
        cli("service", "stop", directory=legacy)
        original = (legacy / "oris.sqlite").read_bytes()
        cli("service", "migrate", "--legacy-data-dir", str(legacy))
        assert (legacy / "oris.sqlite").read_bytes() == original
        # A signed inert app models the old executor's filesystem/login layout;
        # it is never launched and does not claim legacy GUI runtime acceptance.
        (target / "Contents/MacOS").mkdir(parents=True)
        shutil.copyfile("/usr/bin/true", target / "Contents/MacOS/oris-desktop")
        (target / "Contents/MacOS/oris-desktop").chmod(0o755)
        (target / "Contents/Info.plist").write_bytes(
            plistlib.dumps(
                {
                    "CFBundleIdentifier": "com.jaydenh.oris.release",
                    "CFBundleExecutable": "oris-desktop",
                    "CFBundleName": "ORIS",
                    "CFBundlePackageType": "APPL",
                }
            )
        )
        subprocess.run(
            [
                "/usr/bin/codesign",
                "--force",
                "--sign",
                args.signing_identity,
                str(target),
            ],
            check=True,
            capture_output=True,
        )
        agents = home / "Library/LaunchAgents"
        agents.mkdir(parents=True, mode=0o700)
        old_agent = agents / "ORIS.plist"
        old_agent.write_bytes(
            plistlib.dumps(
                {
                    "Label": "ORIS",
                    "ProgramArguments": [str(target / "Contents/MacOS/oris-desktop")],
                    "RunAtLoad": True,
                }
            )
        )
        unrelated = agents / "reminder-fixture.plist"
        unrelated.write_bytes(b"untouched fixture")
        installed = install(source)
        installation = installed["installation_id"]
        assert installed["installed"] and not installed["business_data_restored"]
        assert (
            Path(installed["previous_app"]).is_dir()
            and not old_agent.exists()
            and unrelated.read_bytes() == b"untouched fixture"
        )
        assert Path(installed["backup"]).joinpath("legacy-login-item.plist").is_file()
        assert (
            Path(installed["previous_app"]).parent
            == applications / ".oris-archives.noindex"
        )
        assert not list(applications.glob("ORIS.previous-*.app"))
        installed_cli = target / "Contents/MacOS/oris"
        live = cli("service", "status", executable=installed_cli, default=True)
        assert live["host"]["installed"] and not live["workers_enabled"]
        # A dangling explicit path must not silently select the otherwise valid
        # installed default and stop it. This HOME/owner is synthetic only.
        refused(
            lambda: cli(
                "service", "stop", "--data-dir", executable=installed_cli, default=True
            ),
            "--data-dir requires a value",
        )
        assert owned_pid() == live["host"]["pid"]
        duplicate = call(
            "submit_speech", {"text": "Installed migration fixture"}, "installed-first"
        )
        assert duplicate["operation"]["id"] == first["operation"]["id"]
        second = call(
            "submit_speech", {"text": "Latest acknowledged fixture"}, "installed-second"
        )
        secret("fixture-current-value", "fixture-secret-second")
        current_environment = (data / ".env").read_bytes()
        fingerprint_key = (data / "revision.key").read_bytes()
        if args.unsafe_package:
            before = owned_pid()
            refused(
                lambda: cli(
                    "service",
                    "rollback",
                    "--package",
                    args.unsafe_package,
                    "--target-app",
                    str(target),
                    "--allow-development-package",
                    "--no-workers",
                    "--no-supervisor",
                ),
                "contract",
            )
            assert owned_pid() == before
        variant = fixture / "Updated.app"
        shutil.copytree(source, variant, symlinks=True)
        (variant / "Contents/Resources/fixture-update.txt").write_text(
            "Disposable signed resource variation\n"
        )
        entitlements = root / "src-tauri/native/Entitlements.plist"
        subprocess.run(
            [
                "/usr/bin/codesign",
                "--force",
                "--sign",
                args.signing_identity,
                "--entitlements",
                str(entitlements),
                str(variant),
            ],
            check=True,
            capture_output=True,
        )
        updated = install(
            variant, executable=binary if args.installer else installed_cli
        )
        assert (
            updated["installation_id"] == installation
            and Path(updated["previous_app"]).is_dir()
        )
        update_journal = json.loads((data / "control/install-journal.json").read_text())
        assert (
            Path(updated["previous_app"]).parent
            == applications / ".oris-archives.noindex"
        )
        assert not list(applications.glob("ORIS.previous-*.app"))
        # A former installer can leave a top-level backup. Archiving it is an
        # online, code-only operation; it must not restart the bound owner or
        # rewrite the schema-1 journal, credentials or reminder configuration.
        old_visible = applications / ("ORIS.previous-" + str(uuid.uuid4()) + ".app")
        shutil.copytree(source, old_visible, symlinks=True)
        archive_pid = owned_pid()
        journal_bytes = (data / "control/install-journal.json").read_bytes()
        archived = cli("service", "archive-previous")
        assert owned_pid() == archive_pid and not old_visible.exists()
        assert Path(archived["archive_directory"]).joinpath(old_visible.name).is_dir()
        assert (
            not archived["business_data_modified"] and not archived["service_restarted"]
        )
        assert (data / "control/install-journal.json").read_bytes() == journal_bytes
        assert (data / ".env").read_bytes() == current_environment
        assert unrelated.read_bytes() == b"untouched fixture"
        assert cli("service", "archive-previous") == archived
        rolled = cli(
            "service",
            "rollback",
            "--package",
            updated["previous_app"],
            "--target-app",
            str(target),
            "--allow-development-package",
            "--no-workers",
            "--no-supervisor",
        )
        assert (
            rolled["installation_id"] == installation
            and not rolled["business_data_restored"]
        )
        assert (data / ".env").read_bytes() == current_environment and (
            data / "revision.key"
        ).read_bytes() == fingerprint_key
        assert {
            item["id"] for item in call("messages.list", {"limit": 10})["items"]
        } == {first["value"]["id"], second["value"]["id"]}
        # Simulate an interrupted app swap on stopped disposable files. This
        # changes no database, credential or fence and never restores a snapshot.
        cli("service", "stop")
        journal = copy.deepcopy(update_journal)
        stage = applications / (".oris-install-" + str(uuid.uuid4())) / "ORIS.app"
        stage.parent.mkdir(mode=0o700)
        shutil.copytree(variant, stage, symlinks=True)
        previous = applications / ("ORIS.previous-" + str(uuid.uuid4()) + ".app")
        target.rename(previous)
        journal.update(
            phase="old_saved",
            stage=str(stage),
            previous=str(previous),
            source=str(variant),
            backup=rolled["backup"],
        )
        (data / "control/deployment.json").write_text(
            json.dumps(journal["new_binding"])
        )
        (data / "control/install-journal.json").write_text(json.dumps(journal))
        refused(lambda: cli("service", "start"), "recovery required")
        assert not (data / "control/owner.sock").exists()
        cli("service", "reconcile-install", "--no-start")
        assert cli("service", "installation-status")["phase"] == "ready"
        assert (data / ".env").read_bytes() == current_environment and (
            data / "revision.key"
        ).read_bytes() == fingerprint_key
        cli("service", "start")
        settings({"salutation": "Fixture kept"}, "fixture-settings")
        cli("service", "stop")
        authored = (data / "config.toml").read_bytes()
        cli("service", "reconcile-install", "--no-start")
        assert (data / "config.toml").read_bytes() == authored
        refused(lambda: cli("service", "status"), "unavailable")
        assert not (data / "control/owner.sock").exists()
        # Load only this new UUID in the actual GUI session. Existing jobs and
        # the actual account's LaunchAgents directory are never edited.
        job = (
            "gui/"
            + str(os.getuid())
            + "/com.jaydenh.oris.release.service."
            + installation
        )
        supervised = install(variant, True)
        binding = json.loads((data / "control/deployment.json").read_text())
        assert supervised["supervised"] and binding["login_home"] == str(home)
        assert status()["host"]["parent_pid"] == 1
        supervised_pid = subprocess.run(
            ["/bin/launchctl", "kickstart", "-p", job],
            capture_output=True,
            text=True,
            check=True,
            timeout=30,
        )
        assert int(supervised_pid.stdout.strip()) == owned_pid()
        running = owned_pid()
        settings({"autostart": True}, "fixture-login-on")
        login = agents / "com.jaydenh.oris.release.service.plist"
        assert login.is_file()
        assert plistlib.loads(login.read_bytes())["Label"] == job.split("/", 2)[2]
        settings({"autostart": False}, "fixture-login-off")
        assert not login.exists() and owned_pid() == running
        cli("service", "stop")
        time.sleep(12)
        refused(lambda: cli("service", "status"), "unavailable")
        assert not (data / "control/owner.sock").exists()
        cli("service", "start")
        crashed = owned_pid()
        os.kill(crashed, signal.SIGKILL)
        deadline = time.monotonic() + 45
        recovered = None
        while time.monotonic() < deadline:
            try:
                candidate = owned_pid()
                if candidate != crashed:
                    recovered = candidate
                    break
            except (RuntimeError, subprocess.CalledProcessError):
                pass
            time.sleep(0.5)
        assert recovered is not None, "Supervisor did not restart the crashed fixture"
        duplicate = call(
            "submit_speech", {"text": "Latest acknowledged fixture"}, "installed-second"
        )
        assert duplicate["operation"]["id"] == second["operation"]["id"]
        assert (
            (data / ".env").read_bytes() == current_environment
            and unrelated.read_bytes() == b"untouched fixture"
        )
        cli("service", "stop")
        result = subprocess.run(
            ["/bin/launchctl", "bootout", job],
            capture_output=True,
            text=True,
            timeout=30,
        )
        assert result.returncode == 0, "Disposable supervisor cleanup not confirmed"
        # Recovery must also handle an already-unloaded owner and confirm that
        # --no-start does not leave an automatic retry queued behind it.
        cli("service", "reconcile-install", "--no-start")
        time.sleep(2)
        refused(lambda: cli("service", "status"), "unavailable")
        absent = subprocess.run(
            ["/bin/launchctl", "print", job], capture_output=True, timeout=30
        )
        assert absent.returncode != 0
        job = None
        unregister_fixture_applications(fixture, target)
        report = {
            "checks": {
                "native_legacy_app_cutover_and_exact_login_file_migration": True,
                "installed_cli_default_path_and_bound_headless_owner": True,
                "current_credentials_receipts_and_fingerprint_key_survive_app_rollback": True,
                "unfinished_swap_blocks_execution_and_reconciles_forward": True,
                "completed_reconciliation_does_not_replace_newer_settings": True,
                "unique_launchd_job_is_actual_parent": True,
                "login_disable_does_not_stop_current_executor_or_change_unrelated_file": True,
                "explicit_successful_stop_stays_stopped_past_throttle_interval": True,
                "crash_restart_preserves_acknowledgement_and_current_credentials": True,
                "supervised_no_start_recovery_confirms_job_unloaded": True,
                "owned_launchd_fixture_removed": True,
                "fixture_bundle_registration_removed": True,
                "predecessors_archived_outside_searchable_application_root": True,
                "online_legacy_archive_preserves_owner_journal_credentials_and_reminders": True,
                "upgrade_from_installed_cli": not bool(args.installer),
            },
            "limits": [
                "Private synthetic data/HOME and temporary application paths only; source/device/audio/script workers disabled.",
                "Old executor modeled by a signed inert filesystem fixture; no real legacy GUI acceptance.",
                "Same-code signed resource variation exercises app replacement/rollback; no public release version or Developer ID/notarization accepted.",
                "No real mailbox, reminder, production app replacement or physical GUI/device/permission acceptance.",
            ],
        }
        report["checks"]["missing_explicit_path_cannot_stop_bound_default_owner"] = True
        if args.unsafe_package:
            report["checks"][
                "unsafe_predecessor_refused_without_stopping_current_owner"
            ] = True
        fixture_succeeded = True
    finally:
        for directory in [data, legacy]:
            try:
                cli("service", "stop", directory=directory)
            except RuntimeError:
                pass
        if job is not None:
            # UUID is derived only from this private fixture's installation ID.
            subprocess.run(
                ["/bin/launchctl", "bootout", job], capture_output=True, timeout=30
            )
        if fixture_succeeded:
            shutil.rmtree(fixture)
            report["checks"]["fixture_data_removed"] = True
            (
                root / "docs/service-refactor/verification/installed-service.json"
            ).write_text(json.dumps(report, indent=2) + "\n")
            print(
                json.dumps({"fixture": str(fixture), "verification": report}, indent=2)
            )
        else:
            print("Stopped installer fixture retained for inspection:", fixture)


if __name__ == "__main__":
    main()
