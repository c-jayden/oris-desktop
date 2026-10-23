#!/usr/bin/env python3
"""Exercise the compiled service/CLI using new, private fixture data only."""

import json
import copy
import hashlib
import sqlite3
import os
from pathlib import Path
import socket
import struct
import subprocess
import tempfile
import shutil
import time


def main():
    root = Path(__file__).resolve().parent.parent
    binary = root / "src-tauri/target/debug"
    data = Path(tempfile.mkdtemp(prefix="oris-test-", dir="/tmp"))
    report = {"native_workers_enabled": False, "checks": {}}

    def call(method, params=None, key=None, revision=None):
        args = [
            str(binary / "oris"),
            "--data-dir",
            str(data),
            "call",
            method,
            "--params-stdin",
        ]
        if key:
            args += ["--request-key", key]
        if revision is not None:
            args += ["--expected-revision", str(revision)]
        result = subprocess.run(
            args,
            input=json.dumps(params or {}),
            text=True,
            capture_output=True,
            timeout=90,
        )
        if result.returncode:
            raise RuntimeError(result.stderr)
        return json.loads(result.stdout)

    with (data / "service.log").open("wb") as log:
        service = subprocess.Popen(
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
            env={
                key: value
                for key, value in os.environ.items()
                if not key.startswith("ORIS_")
            },
        )
        try:
            deadline = time.monotonic() + 90
            while time.monotonic() < deadline:
                if (data / "control/owner.sock").exists() and (
                    data / "config.toml"
                ).exists():
                    break
                if service.poll() is not None:
                    raise RuntimeError(
                        f"Service exited; isolated log: {data / 'service.log'}"
                    )
                time.sleep(0.1)
            else:
                raise RuntimeError(
                    f"Service readiness timeout; isolated log: {data / 'service.log'}"
                )
            report["status"] = call("service.status")
            # A missing/option-shaped value must fail before default resolution,
            # storage access or lifecycle effects. Keep even regressions scoped
            # to an empty private HOME rather than the user's default instance.
            argument_home = data / "argument-home"
            argument_home.mkdir(mode=0o700)
            argument_env = {**os.environ, "HOME": str(argument_home)}
            value_options = [
                "--data-dir",
                "--legacy-data-dir",
                "--legacy-executable",
                "--legacy-credentials-dir",
                "--package",
                "--target-app",
                "--resources",
                "--service-binary",
                "--gui-app",
                "--request-key",
                "--expected-revision",
                "--count",
                "--launcher-pid",
            ]
            for option in value_options:
                for suffix in [[], [""], ["--no-workers"]]:
                    result = subprocess.run(
                        [
                            str(binary / "oris"),
                            "--data-dir",
                            str(data),
                            "service",
                            "stop",
                            option,
                            *suffix,
                        ],
                        env=argument_env,
                        capture_output=True,
                        text=True,
                        timeout=10,
                    )
                    assert (
                        result.returncode != 0
                        and option + " requires a value" in result.stderr
                    ), option
                    assert not result.stdout
            assert not list(argument_home.iterdir()), (
                "Invalid CLI arguments touched default storage"
            )
            assert service.poll() is None
            assert call("service.status")["host"]["pid"] == service.pid
            report["checks"][
                "invalid_cli_option_values_do_not_resolve_defaults_or_stop_service"
            ] = True
            report["invalid_cli_value_cases"] = len(value_options) * 3
            with socket.socket(socket.AF_UNIX) as client:
                client.settimeout(5)
                client.connect(str(data / "control/owner.sock"))
                payload = json.dumps(
                    {"jsonrpc": "2.0", "id": 1, "method": "actions.list"}
                ).encode()
                client.sendall(struct.pack(">I", len(payload)) + payload)
                header = client.recv(4)
                length = struct.unpack(">I", header)[0]
                chunks = bytearray()
                while len(chunks) < length:
                    chunk = client.recv(length - len(chunks))
                    if not chunk:
                        raise RuntimeError("Truncated authentication response")
                    chunks.extend(chunk)
                assert json.loads(chunks)["error"]["code"] == "unauthenticated"
            report["checks"]["unauthenticated_rejected"] = True
            for method, params in [
                ("preview.start", {}),
                (
                    "preview.frame",
                    {
                        "session_id": "unowned-preview",
                        "capability": "unpaired-capability",
                    },
                ),
            ]:
                try:
                    call(method, params)
                    raise AssertionError("Unleased preview request was accepted")
                except RuntimeError as error:
                    assert "preview_unavailable" in str(error)
            report["checks"]["preview_rejects_missing_visibility_and_capability"] = True

            def send_frame(client, value):
                payload = json.dumps(value).encode()
                client.sendall(struct.pack(">I", len(payload)) + payload)

            def receive_frame(client):
                header = bytearray()
                while len(header) < 4:
                    part = client.recv(4 - len(header))
                    if not part:
                        raise RuntimeError("Control connection closed during header")
                    header.extend(part)
                length = struct.unpack(">I", header)[0]
                payload = bytearray()
                while len(payload) < length:
                    part = client.recv(length - len(payload))
                    if not part:
                        raise RuntimeError("Control connection closed during payload")
                    payload.extend(part)
                return json.loads(payload)

            with socket.socket(socket.AF_UNIX) as client:
                client.settimeout(5)
                client.connect(str(data / "control/owner.sock"))
                send_frame(
                    client,
                    {
                        "jsonrpc": "2.0",
                        "id": 1,
                        "method": "session.authenticate",
                        "params": {"token": (data / "control/owner.token").read_text()},
                    },
                )
                receive_frame(client)
                send_frame(
                    client, {"jsonrpc": "2.0", "id": 2, "method": "events.subscribe"}
                )
                receive_frame(client)
                send_frame(client, {"jsonrpc": "2.0", "id": 3, "method": "events.next"})
                send_frame(
                    client, {"jsonrpc": "2.0", "id": 4, "method": "service.status"}
                )
                assert receive_frame(client)["id"] == 4
                assert receive_frame(client)["id"] == 3
            report["checks"]["slow_event_wait_does_not_block_control"] = True
            settings = call("settings.get")
            call(
                "update_settings",
                {"patch": {"salutation": "Fixture owner"}},
                "fixture-settings",
                settings["revision"],
            )
            try:
                call(
                    "update_settings",
                    {"patch": {"salutation": "Stale writer"}},
                    "stale-settings",
                    settings["revision"],
                )
                raise AssertionError("Stale settings were accepted")
            except RuntimeError as error:
                assert "configuration_conflict" in str(error)
            assert call("settings.get")["settings"]["salutation"] == "Fixture owner"
            report["checks"]["stale_settings_write_rejected"] = True
            first = call(
                "create_source",
                {"name": "Fixture", "kind": "webhook"},
                "fixture-source",
            )
            assert first["value"]["token"]
            duplicate = call(
                "create_source",
                {"name": "Fixture", "kind": "webhook"},
                "fixture-source",
            )
            assert duplicate["operation"]["id"] == first["operation"]["id"]
            assert duplicate["result_available"] is False and "token" not in json.dumps(
                duplicate
            )
            assert any(
                resource["kind"] == "source"
                and resource["id"] == first["value"]["source"]["id"]
                for resource in duplicate["operation"]["resources"]
            )
            assert any(
                resource["kind"] == "source"
                and resource["id"] == first["value"]["source"]["id"]
                and resource["relation"] == "intent"
                for resource in duplicate["operation"]["resources"]
            )
            report["checks"][
                "allocated_source_intent_is_queryable_after_lost_reply"
            ] = True
            report["checks"]["duplicate_does_not_rotate_or_redeliver_token"] = True
            report["checks"]["lost_response_operation_retains_source_identity"] = True
            original = copy.deepcopy(first["value"]["source"])
            proposal = {**original, "name": "Fixture updated by first writer"}
            saved = call("save_source", {"source": proposal}, "fixture-source-save")[
                "value"
            ]
            assert saved["revision"] > original["revision"]
            replay = call("save_source", {"source": proposal}, "fixture-source-save")
            assert (
                replay["result_available"] is False
                and replay["operation"]["state"] == "succeeded"
            )
            for method, params, revision in [
                ("save_source", {"source": {**original, "name": "Stale source"}}, None),
                ("rotate_source_token", {"id": original["id"]}, original["revision"]),
                ("delete_source", {"id": original["id"]}, original["revision"]),
            ]:
                try:
                    call(method, params, "stale-" + method, revision)
                    raise AssertionError("Stale configuration write was accepted")
                except RuntimeError as error:
                    assert "configuration_conflict" in str(error)
            with sqlite3.connect(
                "file:" + str(data / "oris.sqlite") + "?mode=ro", uri=True
            ) as database:
                active_hash = database.execute(
                    "SELECT token_hash FROM sources WHERE id=?", [original["id"]]
                ).fetchone()[0]
            assert (
                active_hash
                == hashlib.sha256(first["value"]["token"].encode()).hexdigest()
            )
            assert (
                next(
                    source
                    for source in call("sources.list")
                    if source["id"] == original["id"]
                )["name"]
                == saved["name"]
            )
            rule = call(
                "save_automation",
                {
                    "rule": {
                        "id": "",
                        "name": "Fixture rule",
                        "trigger": "message.received",
                        "source_id": None,
                        "enabled": False,
                        "executable": "/usr/bin/true",
                        "args": [],
                        "timeout_seconds": 1,
                    }
                },
                "fixture-rule-create",
            )["value"]
            edited = call(
                "save_automation",
                {"rule": {**rule, "name": "Changed rule"}},
                "fixture-rule-edit",
            )["value"]
            assert edited["revision"] > rule["revision"]
            try:
                call(
                    "delete_automation",
                    {"id": rule["id"]},
                    "fixture-stale-rule-delete",
                    rule["revision"],
                )
                raise AssertionError("Stale rule deletion was accepted")
            except RuntimeError as error:
                assert "configuration_conflict" in str(error)
            report["checks"]["source_and_rule_drafts_reject_stale_changes"] = True
            report["checks"]["stale_rotation_keeps_current_token"] = True
            report["checks"]["retry_deduplicates_before_revision_check"] = True
            credential = call("secrets.status")["summary"]
            current = call(
                "secrets.set",
                {"name": "summary", "value": "fixture-provider-A"},
                "fixture-provider-set",
                credential["revision"],
            )["value"]
            assert (
                current["configured"] and current["revision"] > credential["revision"]
            )
            for method, params in [
                ("secrets.set", {"name": "summary", "value": "stale-provider"}),
                ("secrets.remove", {"name": "summary"}),
            ]:
                try:
                    call(method, params, "stale-" + method, credential["revision"])
                    raise AssertionError("Stale credential write was accepted")
                except RuntimeError as error:
                    assert "configuration_conflict" in str(error)
            assert (
                'ORIS_SUMMARY_API_KEY="fixture-provider-A"'
                in (data / ".env").read_text()
            )
            assert "fixture-provider-A" not in json.dumps(call("secrets.status"))
            assert (
                call(
                    "save_secret",
                    {"name": "summary", "value": "fixture-provider-B"},
                    "fixture-legacy-provider-shape",
                    current["revision"],
                )["value"]
                is None
            )
            current = call("secrets.status")["summary"]
            cleared = call(
                "secrets.remove",
                {"name": "summary"},
                "fixture-provider-remove",
                current["revision"],
            )["value"]
            assert not cleared["configured"]
            mail_source = call(
                "create_source",
                {"name": "Fixture mailbox", "kind": "mail"},
                "fixture-mail-source",
            )["value"]["source"]
            previous = call("settings.get")["revision"]
            call("service.stop")
            service.wait(timeout=10)
            configuration = data / "config.toml"
            contents = configuration.read_text()
            assert 'salutation = "Fixture owner"' in contents
            configuration.write_text(
                contents.replace(
                    'salutation = "Fixture owner"', 'salutation = "External bootstrap"'
                )
            )
            env_file = data / ".env"
            contents = env_file.read_text()
            assert 'ORIS_SUMMARY_API_KEY=""' in contents
            env_file.write_text(
                contents.replace(
                    'ORIS_SUMMARY_API_KEY=""',
                    'ORIS_SUMMARY_API_KEY="fixture-external-provider"',
                )
                + "\nORIS_SUMMARY_MODEL=override-fixture\n"
                + mail_source["config"]["secret_env"]
                + '="fixture-mail-import"\n'
            )
            service = subprocess.Popen(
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
                env={
                    key: value
                    for key, value in os.environ.items()
                    if not key.startswith("ORIS_")
                },
            )
            deadline = time.monotonic() + 90
            while True:
                if service.poll() is not None:
                    raise RuntimeError("Fixture restart exited")
                try:
                    after = call("settings.get")
                    break
                except RuntimeError:
                    if time.monotonic() > deadline:
                        raise
                    time.sleep(0.1)
            assert (
                after["revision"] > previous
                and after["settings"]["salutation"] == "External bootstrap"
            )
            assert call("secrets.status")["summary"]["revision"] > cleared["revision"]
            try:
                call(
                    "secrets.set",
                    {"name": "summary", "value": "stale-bootstrap-provider"},
                    "fixture-stale-bootstrap-key",
                    cleared["revision"],
                )
                raise AssertionError("Pre-restart credential draft was accepted")
            except RuntimeError as error:
                assert "configuration_conflict" in str(error)
            assert (
                'ORIS_SUMMARY_API_KEY="fixture-external-provider"'
                in env_file.read_text()
            )
            assert after["settings"]["summary"]["model"] == "override-fixture"
            try:
                call(
                    "clear_environment_override",
                    {"variable": "ORIS_SUMMARY_MODEL"},
                    "fixture-stale-override",
                    previous,
                )
                raise AssertionError("Stale override removal was accepted")
            except RuntimeError as error:
                assert "configuration_conflict" in str(error)
            assert "ORIS_SUMMARY_MODEL=override-fixture" in env_file.read_text()
            assert (
                call(
                    "clear_environment_override",
                    {"variable": "ORIS_SUMMARY_MODEL"},
                    "fixture-clear-override",
                    after["revision"],
                )["value"]
                is None
            )
            assert (
                call("settings.get")["settings"]["summary"]["model"]
                != "override-fixture"
            )
            assert "ORIS_SUMMARY_MODEL=" not in env_file.read_text()
            assert (
                'ORIS_SUMMARY_API_KEY="fixture-external-provider"'
                in env_file.read_text()
            )
            report["checks"]["override_removal_requires_current_settings_revision"] = (
                True
            )
            latest_mail = next(
                source
                for source in call("sources.list")
                if source["id"] == mail_source["id"]
            )
            assert latest_mail["revision"] > mail_source["revision"]
            try:
                call(
                    "mail_setup",
                    {
                        "draft": mail_source,
                        "password": "stale-mail-value",
                        "save": True,
                    },
                    "fixture-stale-mail-value",
                )
                raise AssertionError("Same-reference old mail draft was accepted")
            except RuntimeError as error:
                assert "configuration_conflict" in str(error)
            assert "stale-mail-value" not in env_file.read_text()
            report["checks"]["same_reference_mail_change_invalidates_old_draft"] = True
            report["checks"]["credential_cas_and_legacy_null_result"] = True
            report["checks"]["restart_reconciles_settings_and_credential_versions"] = (
                True
            )

            try:
                call(
                    "create_source",
                    {"name": "Changed", "kind": "webhook"},
                    "fixture-source",
                )
                raise AssertionError("Conflicting request key was accepted")
            except RuntimeError as error:
                assert "request_key_conflict" in str(error)
            report["checks"]["request_key_conflict_rejected"] = True
            assert call("messages.list", {"limit": 2})["items"] == []
            report["checks"]["bounded_message_query"] = True
            # Cancel a request after its settings side effect but while its
            # listener verification is waiting. The result must remain unknown,
            # rather than claiming the already saved configuration was undone.
            with socket.socket() as probe:
                probe.bind(("127.0.0.1", 0))
                waiting_port = probe.getsockname()[1]
            revision = call("settings.get")["revision"]
            with socket.socket(socket.AF_UNIX) as waiting:
                waiting.settimeout(10)
                waiting.connect(str(data / "control/owner.sock"))
                send_frame(
                    waiting,
                    {
                        "jsonrpc": "2.0",
                        "id": 1,
                        "method": "session.authenticate",
                        "params": {"token": (data / "control/owner.token").read_text()},
                    },
                )
                receive_frame(waiting)
                send_frame(
                    waiting,
                    {
                        "jsonrpc": "2.0",
                        "id": 2,
                        "method": "update_settings",
                        "params": {"patch": {"server": {"port": waiting_port}}},
                        "request_key": "cancel-listener-wait",
                        "expected_revision": revision,
                    },
                )
                deadline = time.monotonic() + 10
                while (
                    call("settings.get")["settings"]["server"]["port"] != waiting_port
                ):
                    if time.monotonic() > deadline:
                        raise RuntimeError("Fixture settings did not commit")
                    time.sleep(0.05)
                operation = next(
                    item
                    for item in call("operations.list", {"state": "running"})["items"]
                    if item["method"] == "update_settings"
                )
                requested = call("operations.cancel", {"id": operation["id"]})
                assert requested["cancel_requested"]
                assert receive_frame(waiting)["error"]["code"] == "outcome_unknown"
                assert (
                    call("operations.get", {"id": operation["id"]})["state"]
                    == "outcome_unknown"
                )
                assert (
                    call("settings.get")["settings"]["server"]["port"] == waiting_port
                )
                followed = subprocess.run(
                    [
                        str(binary / "oris"),
                        "--data-dir",
                        str(data),
                        "operations",
                        "follow",
                        "--params-stdin",
                    ],
                    input=json.dumps({"id": operation["id"]}),
                    text=True,
                    capture_output=True,
                    timeout=10,
                )
                assert followed.returncode == 0, followed.stderr
                assert json.loads(followed.stdout.splitlines()[-1])["terminal"]
            report["checks"]["cancel_after_saved_effect_reports_unknown"] = True
            report["checks"]["operation_list_and_cli_follow"] = True
            methods = call("actions.list")
            assert (
                "create_source" in methods
                and "messages.list" in methods
                and len(methods) >= 55
            )
            report["checks"]["action_dispatch_count"] = len(methods)
            with (
                socket.socket(socket.AF_UNIX) as owner,
                socket.socket(socket.AF_UNIX) as other,
            ):
                for connection in [owner, other]:
                    connection.settimeout(10)
                    connection.connect(str(data / "control/owner.sock"))
                    send_frame(
                        connection,
                        {
                            "jsonrpc": "2.0",
                            "id": 1,
                            "method": "session.authenticate",
                            "params": {
                                "token": (data / "control/owner.token").read_text()
                            },
                        },
                    )
                    assert receive_frame(connection)["result"]["authenticated"]
                send_frame(
                    owner,
                    {
                        "jsonrpc": "2.0",
                        "id": 2,
                        "method": "configure_history_password",
                        "params": {"password": "fixture-password-123"},
                        "request_key": "fixture-history-password",
                    },
                )
                assert "result" in receive_frame(owner)
                send_frame(
                    other,
                    {
                        "jsonrpc": "2.0",
                        "id": 2,
                        "method": "messages.list",
                        "params": {},
                    },
                )
                assert receive_frame(other)["error"]["code"] == "history_locked"
                send_frame(
                    owner,
                    {
                        "jsonrpc": "2.0",
                        "id": 3,
                        "method": "messages.list",
                        "params": {},
                    },
                )
                assert "result" in receive_frame(owner)
                send_frame(
                    owner,
                    {
                        "jsonrpc": "2.0",
                        "id": 4,
                        "method": "gui.heartbeat",
                        "params": {
                            "visible": False,
                            "focused": False,
                            "minimized": False,
                        },
                    },
                )
                assert "result" in receive_frame(owner)
                send_frame(
                    owner,
                    {
                        "jsonrpc": "2.0",
                        "id": 5,
                        "method": "messages.list",
                        "params": {},
                    },
                )
                assert receive_frame(owner)["error"]["code"] == "history_locked"
            report["checks"]["history_grant_is_private_and_hide_revokes_it"] = True
            call("service.stop")
            service.wait(timeout=10)
            assert service.returncode == 0
            report["checks"]["explicit_stop_clean"] = True
            try:
                call("service.status")
                raise AssertionError("Query restarted a stopped service")
            except RuntimeError as error:
                assert "stopped or unavailable" in str(error)
            report["checks"]["query_does_not_restart_service"] = True
            report["limits"] = [
                "No native worker, real device, installed application or production migration was exercised."
            ]
            output = root / "docs/service-refactor/verification"
            output.mkdir(exist_ok=True)
            (output / "isolated-control.json").write_text(
                json.dumps(report, indent=2) + "\n"
            )
            print(json.dumps(report, indent=2))
        finally:
            if service.poll() is None:
                service.terminate()
                try:
                    service.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    service.kill()
                    service.wait()
            if service.poll() is not None:
                # This is the fresh synthetic dataset created by this invocation.
                # Reports live in verification/; no stopped fixture is retained.
                shutil.rmtree(data)


if __name__ == "__main__":
    main()
