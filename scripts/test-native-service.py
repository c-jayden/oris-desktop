#!/usr/bin/env python3
"""Exercise the real native host/HTTP/script workers using private fixture state.

No real sources, model credentials, camera enrollment or audio output are used.
"""

import json
import argparse
import os
import re
from pathlib import Path
import shlex
import socket
import signal
import subprocess
import tempfile
import time
import urllib.request


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--gui-app", type=Path)
    parser.add_argument("--shortcut-state", type=Path)
    parser.add_argument("--package", type=Path)
    options = parser.parse_args()
    root = Path(__file__).resolve().parent.parent
    data = Path(tempfile.mkdtemp(prefix="oris-native-fixture-", dir="/tmp"))
    binary = root / "src-tauri/target/debug/oris"
    resources = root / "src-tauri/resources"
    if options.package:
        package = options.package.resolve(strict=True)
        binary = package / "Contents/MacOS/oris"
        resources = package / "Contents/Resources"
        assert binary.is_file() and resources.is_dir()
    fixture_home = data / "home"
    fixture_home.mkdir(mode=0o700)
    environment = {
        key: value for key, value in os.environ.items() if not key.startswith("ORIS_")
    }
    environment["HOME"] = str(fixture_home)

    def cli(*words, params=None, key=None, revision=None):
        command = [str(binary), "--data-dir", str(data), *words]
        if params is not None:
            command.append("--params-stdin")
        if key:
            command += ["--request-key", key]
        if revision is not None:
            command += ["--expected-revision", str(revision)]
        result = subprocess.run(
            command,
            input=json.dumps(params) if params is not None else None,
            text=True,
            capture_output=True,
            timeout=100,
            env=environment,
        )
        if result.returncode:
            raise RuntimeError(result.stderr + f" (fixture logs: {data / 'logs'})")
        return json.loads(result.stdout)

    def call(method, params=None, key=None, revision=None):
        return cli("call", method, params=params or {}, key=key, revision=revision)

    def wait(predicate, label, timeout=15):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if predicate():
                return
            time.sleep(0.1)
        raise RuntimeError(f"Fixture timed out: {label}; inspect {data / 'logs'}")

    reservation = None
    try:
        cli("service", "start", "--resources", str(resources), "--no-workers")
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = probe.getsockname()[1]
        settings = call("settings.get")
        shortcuts = {
            "check_and_speak": "Ctrl+Alt+Shift+Super+F19",
            "toggle_mute": "Ctrl+Alt+Shift+Super+F18",
        }
        call(
            "update_settings",
            {
                "patch": {
                    "muted": True,
                    "camera_assist_enabled": False,
                    "notifications_enabled": False,
                }
            },
            "native-fixture-settings",
            settings["revision"],
        )
        source = call(
            "create_source",
            {"name": "Native fixture input", "kind": "webhook"},
            "fixture-source",
        )["value"]
        token, source_id = source["token"], source["source"]["id"]
        source["source"]["enabled"] = True
        call("save_source", {"source": source["source"]}, "enable-fixture-source")
        marker = data / "script-count"
        fixed = data / "fixed-script.sh"
        fixed.write_text(
            "#!/bin/sh\ncat > "
            + shlex.quote(str(data / "stdin.json"))
            + "\nprintf 'run\\n' >> "
            + shlex.quote(str(marker))
            + "\n"
        )
        fixed.chmod(0o700)
        rule = {
            "id": "",
            "name": "Fixture fixed script",
            "trigger": "message.received",
            "source_id": source_id,
            "enabled": True,
            "executable": str(fixed),
            "args": [],
            "timeout_seconds": 30,
        }
        rule = call("save_automation", {"rule": rule}, "fixture-rule")["value"]
        cli("service", "stop")
        reservation = socket.socket()
        reservation.bind(("127.0.0.1", port))
        reservation.listen(1)
        configuration = data / "config.toml"
        contents, replacements = re.subn(
            r"(\[settings\.server\][^\[]*?\bport\s*=\s*)\d+",
            lambda match: match.group(1) + str(port),
            configuration.read_text(),
            count=1,
        )
        assert replacements == 1
        # No-worker mode deliberately has no shortcut manager. Seed only this
        # stopped fixture's table instead of requesting a live OS registration.
        table = (
            "[settings.shortcuts]\n"
            + "\n".join(
                key + " = " + json.dumps(value) for key, value in shortcuts.items()
            )
            + "\n\n"
        )
        contents, replacements = re.subn(
            r"(?ms)^\[settings\.shortcuts\]\n.*?(?=^\[|\Z)",
            lambda match: table,
            contents,
            count=1,
        )
        assert replacements == 1
        configuration.write_text(contents)
        launch_args = ["service", "start", "--resources", str(resources)]
        if options.gui_app:
            launch_args += ["--gui-app", str(options.gui_app)]
        cli(*launch_args)
        wait(lambda: call("service.status")["host"]["tray_ready"], "native status icon")
        assert call("service.status")["host"]["shortcuts_ready"]
        wait(
            lambda: (
                call("service.status")["capabilities"]["source_http"]["state"]
                == "unavailable"
            ),
            "degraded occupied listener",
        )
        assert call("service.status")["state"] == "degraded"
        assert call("service.status")["readiness"] == {"control": True, "storage": True}
        reservation.close()
        reservation = None
        wait(
            lambda: call("diagnostics.get")["api_running"],
            "HTTP recovery after occupied port",
        )
        assert cli("service", "start")["already_running"]
        settings = call("settings.get")
        call(
            "update_settings",
            {"patch": {"shortcuts": shortcuts}},
            "fixture-shortcuts",
            settings["revision"],
        )
        saved = call("settings.get")
        try:
            call(
                "update_settings",
                {
                    "patch": {
                        "shortcuts": {
                            "check_and_speak": shortcuts["toggle_mute"],
                            "toggle_mute": shortcuts["toggle_mute"],
                        }
                    }
                },
                "fixture-invalid-shortcuts",
                saved["revision"],
            )
            raise AssertionError("Duplicate shortcut was accepted")
        except RuntimeError:
            assert call("settings.get")["settings"]["shortcuts"] == shortcuts
        shortcut_event = None
        if options.shortcut_state:
            assert options.gui_app
            cli("service", "open")
            options.shortcut_state.parent.mkdir(parents=True, exist_ok=True)
            options.shortcut_state.write_text(
                json.dumps(
                    {
                        "data_dir": str(data),
                        "phase": "waiting_for_os_shortcut",
                        "chord": "ctrl+alt+shift+super+f18",
                    }
                )
                + "\n"
            )
            wait(
                lambda: not call("settings.get")["settings"]["muted"],
                "native shortcut event",
                timeout=180,
            )
            shortcut_event = True
            current = call("settings.get")
            call(
                "update_settings",
                {"patch": {"muted": True}},
                "restore-fixture-mute",
                current["revision"],
            )

        def push(key, text):
            request = urllib.request.Request(
                f"http://127.0.0.1:{port}/v1/speak",
                data=json.dumps({"text": text}).encode(),
                headers={
                    "Authorization": f"Bearer {token}",
                    "Content-Type": "application/json",
                    "Idempotency-Key": key,
                },
            )
            with urllib.request.urlopen(request, timeout=10) as response:
                return json.loads(response.read())

        wait(lambda: call("diagnostics.get")["api_running"], "source HTTP listener")
        first = push("native-unique", "literal fixture $(this_is_not_executed)")
        wait(lambda: marker.exists(), "fixed script marker")
        second = push("native-unique", "literal fixture $(this_is_not_executed)")
        assert first["job_id"] == second["job_id"]
        wait(
            lambda: any(
                run["state"] == "succeeded"
                for run in call("get_automation_runs")["items"]
            ),
            "script result",
        )
        assert marker.read_text().splitlines() == ["run"]
        assert (
            json.loads((data / "stdin.json").read_text())["data"]["text"]
            == "literal fixture $(this_is_not_executed)"
        )

        # A running script owns a process group. Normal stop must drop that guard
        # before native termination; restart records an unknown external outcome.
        call(
            "delete_automation",
            {"id": rule["id"]},
            "delete-fixture-rule",
            rule["revision"],
        )
        sleeping = data / "sleeping-script.sh"
        sleeping.write_text(
            "#!/bin/sh\nprintf '%s' $$ > "
            + shlex.quote(str(data / "script.pid"))
            + "\nsleep 60\n"
        )
        sleeping.chmod(0o700)
        rule.update(
            id="",
            name="Fixture interrupted script",
            executable=str(sleeping),
            timeout_seconds=120,
        )
        rule = call("save_automation", {"rule": rule}, "fixture-sleep-rule")["value"]
        push("native-cancelled", "fixture requested cancellation")
        wait(lambda: (data / "script.pid").exists(), "cancellable script PID")
        cancel_pid = int((data / "script.pid").read_text())
        running = next(
            run
            for run in call("get_automation_runs")["items"]
            if run["state"] == "running" and run["rule_id"] == rule["id"]
        )
        requested = call("operations.cancel", {"id": running["operation_id"]})
        assert requested["cancel_requested"] and requested["state"] == "running"
        wait(
            lambda: (
                call("operations.get", {"id": running["operation_id"]})["state"]
                == "outcome_unknown"
            ),
            "requested script termination",
        )
        cancelled_state = subprocess.run(
            ["ps", "-p", str(cancel_pid), "-o", "state="],
            text=True,
            capture_output=True,
        ).stdout.strip()
        assert not cancelled_state or cancelled_state.startswith("Z")
        (data / "script.pid").unlink()
        push("native-interrupted", "fixture interrupted request")
        wait(lambda: (data / "script.pid").exists(), "running script PID")
        interrupted = next(
            run
            for run in call("get_automation_runs")["items"]
            if run["state"] == "running" and run["rule_id"] == rule["id"]
        )
        pid = int((data / "script.pid").read_text())
        slow = socket.create_connection(("127.0.0.1", port), timeout=5)
        slow.sendall(
            (
                "POST /v1/speak HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer "
                + token
                + "\r\nContent-Type: application/json\r\nContent-Length: 10000\r\n\r\n{"
            ).encode()
        )
        slow.settimeout(0.1)
        try:
            premature = slow.recv(1024)
            raise AssertionError(
                "Slow fixture body returned before shutdown: " + str(bool(premature))
            )
        except socket.timeout:
            pass
        started = time.monotonic()
        cli("service", "stop")
        stop_seconds = time.monotonic() - started
        assert stop_seconds < 10
        slow.settimeout(2)
        try:
            assert b"202 Accepted" not in slow.recv(4096)
        except ConnectionResetError:
            pass
        finally:
            slow.close()
        status = subprocess.run(
            ["ps", "-p", str(pid), "-o", "state="], text=True, capture_output=True
        ).stdout.strip()
        assert not status or status.startswith("Z"), (
            "Owned script is still executing after stop"
        )
        cli("service", "start", "--resources", str(resources))
        wait(
            lambda: call("service.status")["host"]["tray_ready"],
            "restarted native host",
        )
        time.sleep(0.6)
        runs = call("get_automation_runs")["items"]
        assert any(
            run["id"] == interrupted["id"] and run["state"] == "outcome_unknown"
            for run in runs
        )
        assert int((data / "script.pid").read_text()) == pid
        assert marker.read_text().splitlines() == ["run"]
        cli("service", "stop")
        launched = cli(
            "service", "start", "--resources", str(resources), "--no-workers"
        )
        signal_pid = launched["pid"]
        wait(
            lambda: call("service.status")["host"]["session_ready"],
            "native termination handlers",
        )
        command = subprocess.check_output(
            ["ps", "-ww", "-p", str(signal_pid), "-o", "command="], text=True
        )
        assert "oris-service" in command and (
            str(data) in command or str(data.resolve()) in command
        )
        assert os.getpgid(signal_pid) == signal_pid
        stopped_count = (
            (data / "logs/oris-service.log").read_text().count("SERVICE_STOP_COMPLETE")
        )
        os.kill(signal_pid, signal.SIGTERM)

        def released():
            state = subprocess.run(
                ["ps", "-p", str(signal_pid), "-o", "state="],
                text=True,
                capture_output=True,
            ).stdout.strip()
            return not state or state.startswith("Z")

        wait(released, "graceful termination signal", timeout=10)
        assert cli("service", "stop")["already_stopped"]
        assert (data / "logs/oris-service.log").read_text().count(
            "SERVICE_STOP_COMPLETE"
        ) == stopped_count + 1
        report = {
            "checks": {
                "no_gui_required_for_native_host": True,
                "native_tray_and_shortcut_manager_ready": True,
                "degraded_listener_preserves_control_and_recovers": True,
                "native_shortcut_bindings_registered": True,
                "shortcut_event_delivery": shortcut_event,
                "source_http_receipt_is_idempotent": True,
                "fixed_script_executes_once": True,
                "stdin_is_data_not_shell": True,
                "normal_stop_cleans_running_process_group": True,
                "requested_script_stop_reports_unknown": True,
                "restart_does_not_repeat_unknown_script": True,
                "termination_signal_drains_service": True,
                "slow_http_body_does_not_hold_shutdown": True,
                "cli_start_has_independent_process_group": True,
            },
            "stop_seconds": round(stop_seconds, 3),
            "limits": [
                "Synthetic isolated sources/scripts only.",
                "Muted; no model credentials, camera capture, real message collection or provider calls.",
                "Global shortcut delivery is unverified unless shortcut_event_delivery is true; null means not exercised in this run.",
                "Final signed identity and real human/device/session acceptance remain separate gates.",
            ],
        }
        report["fixture_dir"] = str(data.resolve())
        report["binary_role"] = json.loads(
            subprocess.run(
                [str(binary), "--runtime-role"],
                env=environment,
                capture_output=True,
                text=True,
                check=True,
                timeout=15,
            ).stdout
        )
        report["checks"]["private_shortcuts_seeded_before_native_workers"] = True
        (root / "docs/service-refactor/verification/native-service.json").write_text(
            json.dumps(report, indent=2) + "\n"
        )
        print(json.dumps(report, indent=2))
    finally:
        if reservation is not None:
            reservation.close()
        try:
            cli("service", "stop")
        except (RuntimeError, subprocess.TimeoutExpired):
            pass


if __name__ == "__main__":
    main()
