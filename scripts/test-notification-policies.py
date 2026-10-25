#!/usr/bin/env python3
"""Exercise notification controls against private state and a loopback AI stub.

Playback is muted except for a return-queue probe with no speech credential.
A synthetic notification database supplies sender metadata;
only a fake app identifier is enabled when collectors run. The system application
catalog is used only with all source workers stopped. No real message is sent.
"""

import argparse
import concurrent.futures
import http.server
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import sqlite3
import subprocess
import tempfile
import threading
import time
import uuid


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--package", type=Path)
    args = parser.parse_args()
    project = Path(__file__).resolve().parent.parent
    cli = (
        (args.package / "Contents/MacOS/oris")
        if args.package
        else project / "src-tauri/target/debug/oris"
    )
    resources = (
        (args.package / "Contents/Resources")
        if args.package
        else project / "src-tauri/resources"
    )
    cli, resources = cli.resolve(strict=True), resources.resolve(strict=True)
    root = Path(
        tempfile.mkdtemp(prefix="oris-notification-policy-", dir="/tmp")
    ).resolve()
    home, data = root / "home", root / "data"
    home.mkdir(mode=0o700)
    environment = {k: v for k, v in os.environ.items() if not k.startswith("ORIS_")}
    environment["HOME"] = str(home)
    requests = []

    class Model(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_POST(self):
            size = int(self.headers.get("Content-Length", "0"))
            assert size < 1024 * 1024
            request = json.loads(self.rfile.read(size))
            inputs = json.loads(request["messages"][-1]["content"])
            requests.append(inputs)
            answer = {
                "summary": "合成通知已经整理，相关原文保持不变。",
                "title": "合成通知",
                "sender": "测试联系人",
                "facts": [],
            }
            result = json.dumps(
                {
                    "choices": [
                        {"message": {"content": json.dumps(answer, ensure_ascii=False)}}
                    ]
                },
                ensure_ascii=False,
            ).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(result)))
            self.end_headers()
            self.wfile.write(result)

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Model)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    path = home / "Library/Group Containers/group.com.apple.usernoted/db2/db"
    path.parent.mkdir(parents=True)
    notifications = sqlite3.connect(path)
    notifications.executescript(
        "PRAGMA journal_mode=WAL; CREATE TABLE app(app_id INTEGER, identifier TEXT); CREATE TABLE record(uuid TEXT, app_id INTEGER, delivered_date REAL, data BLOB); INSERT INTO app VALUES(1,'test.oris.sender-fixture');"
    )

    def command(*words, params=None, revision=None, expect_failure=False):
        argv = [str(cli), "--data-dir", str(data), *words]
        if (
            len(words) > 1
            and words[0] == "call"
            and words[1]
            in {
                "update_settings",
                "secrets.set",
                "save_notification_apps",
                "delete_source",
                "save_source",
                "job_action",
                "check_and_speak",
            }
        ):
            argv += ["--request-key", "notification-fixture-" + uuid.uuid4().hex]
        if params is not None:
            argv.append("--params-stdin")
        if revision is not None:
            argv += ["--expected-revision", str(revision)]
        result = subprocess.run(
            argv,
            input=json.dumps(params) if params is not None else None,
            capture_output=True,
            text=True,
            env=environment,
            timeout=90,
        )
        if expect_failure:
            assert result.returncode != 0, "Unsafe or stale action was accepted"
            return None
        if result.returncode:
            raise RuntimeError(" ".join(words) + ": " + result.stderr)
        return json.loads(result.stdout)

    def call(method, params=None, revision=None, expect_failure=False):
        return command(
            "call",
            method,
            params=params or {},
            revision=revision,
            expect_failure=expect_failure,
        )

    def jobs():
        with sqlite3.connect(
            (data / "oris.sqlite").as_uri() + "?mode=ro", uri=True
        ) as db:
            return [
                json.loads(row[0])
                for row in db.execute(
                    "SELECT data FROM jobs WHERE source_id='notification-fixture' ORDER BY created_at,id"
                )
            ]

    def events_count():
        with sqlite3.connect(
            (data / "oris.sqlite").as_uri() + "?mode=ro", uri=True
        ) as db:
            return db.execute(
                "SELECT count(*) FROM events WHERE source_id='notification-fixture'"
            ).fetchone()[0]

    def wait(predicate, label, timeout=20):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if predicate():
                return
            time.sleep(0.2)
        raise AssertionError(label)

    def emit(identifier, sender, body):
        payload = plistlib.dumps(
            {"req": {"titl": "Synthetic subject", "senderName": sender, "body": body}},
            fmt=plistlib.FMT_BINARY,
        )
        notifications.execute(
            "INSERT INTO record VALUES(?,1,?,?)",
            (identifier, time.time() - 978307200, payload),
        )
        notifications.commit()

    def save_policy(**changes):
        source = next(
            s for s in command("sources", "list") if s["id"] == "notification-fixture"
        )
        if "summary_enabled" in changes:
            source["summary_enabled"] = changes.pop("summary_enabled")
        source["config"].update(changes)
        call("save_source", {"source": source}, revision=source["revision"])

    success = False
    try:
        command("service", "start", "--resources", str(resources), "--no-workers")
        settings = command("settings", "get")
        call(
            "update_settings",
            {
                "patch": {
                    "muted": True,
                    "camera_assist_enabled": False,
                    "presence_enabled": False,
                    "notifications_enabled": False,
                    "server": {"enabled": False},
                    "summary": {
                        "base_url": f"http://127.0.0.1:{server.server_port}/v1",
                        "model": "fixture",
                    },
                }
            },
            revision=settings["revision"],
        )
        credential = call("secrets.status")["summary"]
        call(
            "secrets.set",
            {"name": "summary", "value": "fixture-only-provider"},
            revision=credential["revision"],
        )
        command("service", "stop")
        configuration = data / "config.toml"
        text, count = re.subn(
            r"(?ms)^\[settings.shortcuts\]\n.*?(?=^\[|\Z)",
            '[settings.shortcuts]\ncheck_and_speak = "Ctrl+Alt+Shift+Super+F19"\ntoggle_mute = "Ctrl+Alt+Shift+Super+F18"\n\n',
            configuration.read_text(),
            count=1,
        )
        assert count == 1
        configuration.write_text(text)
        command(
            "service",
            "start",
            "--resources",
            str(resources),
            "--no-workers",
            "--platform-ui",
        )
        catalog = call("get_notification_apps")
        chosen = next(
            (app for app in catalog if app["bundle_id"] == "com.apple.iCal"), catalog[0]
        )["bundle_id"]
        options = {
            "summary_enabled": True,
            "sender_only": True,
            "debounce_enabled": True,
            "debounce_seconds": 30,
        }
        call(
            "save_notification_apps",
            {"bundle_ids": [chosen], "source_id": None, "options": options},
        )
        selected = next(
            s for s in command("sources", "list") if s["kind"] == "notification"
        )
        assert (
            selected["summary_enabled"]
            and selected["config"]["sender_only"]
            and selected["config"]["debounce_seconds"] == 30
        )
        revision = selected["revision"]
        edited = {
            **options,
            "summary_enabled": False,
            "sender_only": False,
            "debounce_seconds": 45,
        }
        call(
            "save_notification_apps",
            {"bundle_ids": [chosen], "source_id": selected["id"], "options": edited},
            revision=revision,
        )
        call(
            "save_notification_apps",
            {"bundle_ids": [chosen], "source_id": selected["id"], "options": options},
            revision=revision,
            expect_failure=True,
        )
        selected = next(
            s for s in command("sources", "list") if s["id"] == selected["id"]
        )
        assert (
            not selected["summary_enabled"]
            and not selected["config"]["sender_only"]
            and selected["config"]["debounce_seconds"] == 45
        )
        call("delete_source", {"id": selected["id"]}, revision=selected["revision"])
        command("service", "stop")
        text = (
            configuration.read_text()
            + '\n[[sources]]\nid = "notification-fixture"\nname = "Fixture notifications"\nkind = "notification"\nenabled = true\nsensitivity = "normal"\nsummary_enabled = false\ncreated_at = 1\nconfig = { bundle_id = "test.oris.Sender-Fixture" }\n'
        )
        configuration.write_text(text)
        command("service", "start", "--resources", str(resources))
        settings = command("settings", "get")
        assert settings["settings"]["muted"]
        call(
            "update_settings",
            {"patch": {"notifications_enabled": True}},
            revision=settings["revision"],
        )
        time.sleep(1)
        emit("alice-1", "Alice", "第一条合成普通消息。")
        wait(lambda: events_count() == 1, "First event missing")
        first = jobs()[0]
        assert 29_500 <= first["ready_at"] - first["created_at"] <= 30_500
        time.sleep(3)
        emit("bob-1", "Bob", "另一位发件人的合成普通消息。")
        wait(lambda: events_count() == 2, "Second sender missing")
        bob_deadline = next(job for job in jobs() if job["title"] == "Bob")["ready_at"]
        time.sleep(3)
        emit("alice-2", "Alice", "同一发件人的第二条合成普通消息。")
        wait(lambda: events_count() == 3, "Second Alice event missing")
        grouped = jobs()
        assert len(grouped) == 2
        alice = next(job for job in grouped if job["title"] == "Alice")
        bob = next(job for job in grouped if job["title"] == "Bob")
        assert len(alice["event_ids"]) == 2 and len(bob["event_ids"]) == 1
        assert alice["ready_at"] > bob["ready_at"] == bob_deadline
        assert not requests
        save_policy(summary_enabled=True)
        wait(
            lambda: all(job["summary_mode"] == "ai" for job in jobs()),
            "Existing pending messages were not organized",
            timeout=50,
        )
        assert requests
        original_reads = 0
        # Both operations acquire shared state. Keep playback muted while checking
        # that settings saves and an explicit original read cannot deadlock.
        for _ in range(3):
            current_settings = command("settings", "get")
            with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                settings_write = pool.submit(
                    call,
                    "update_settings",
                    {"patch": {"theme": current_settings["settings"]["theme"]}},
                    current_settings["revision"],
                )
                original = pool.submit(
                    call, "job_action", {"id": bob["id"], "action": "play_original"}
                )
                settings_write.result(timeout=15)
                try:
                    original.result(timeout=15)
                    original_reads += 1
                except RuntimeError:
                    assert call("get_snapshot")["presence"]["locked"], (
                        "Original read failed while the session was unlocked"
                    )
                    break
        call("job_action", {"id": alice["id"], "action": "handled"})
        requests_before = len(requests)
        save_policy(sender_only=True, debounce_seconds=1)
        if original_reads:
            with sqlite3.connect(
                (data / "oris.sqlite").as_uri() + "?mode=ro", uri=True
            ) as db:
                states = db.execute(
                    "SELECT status FROM jobs WHERE source_id='local-ui'"
                ).fetchall()
                assert len(states) == original_reads and all(
                    state == "cancelled" for (state,) in states
                )
        wait(
            lambda: (
                next(job for job in jobs() if job["title"] == "Bob")["summary_mode"]
                == "notification_sender"
            ),
            "Pending summary was not replaced by a safe announcement",
        )
        call("job_action", {"id": alice["id"], "action": "replay"}, expect_failure=True)
        emit("private-1", "Alice", "PRIVATE_MARKER_ONE")
        emit("private-2", "Alice", "PRIVATE_MARKER_TWO")
        wait(lambda: events_count() == 5, "Private fixture notifications missing")
        wait(
            lambda: any(
                "PRIVATE_MARKER" in job["original_text"]
                and job["summary_mode"] == "notification_sender"
                for job in jobs()
            ),
            "Private announcement not prepared",
        )
        private = next(
            job for job in jobs() if "PRIVATE_MARKER" in job["original_text"]
        )
        assert (
            len(private["event_ids"]) == 2
            and "Alice" in private["text"]
            and "PRIVATE_MARKER" not in private["text"]
        )
        call(
            "job_action",
            {"id": private["id"], "action": "play_original"},
            expect_failure=True,
        )
        time.sleep(4)
        assert len(requests) == requests_before
        assert "PRIVATE_MARKER" not in json.dumps(requests)
        assert events_count() == 5 and len(jobs()) == 3
        detail = call("messages.detail", {"id": private["id"]})
        assert detail
        # Separate, already-ready rows must consolidate without a live burst.
        for index in range(2):
            emit(f"catchup-{index}", "Bob", f"PRIVATE_CATCHUP_{index}")
            wait(lambda: events_count() == 6 + index, "Catch-up event missing")
            time.sleep(2)
        assert len(jobs()) == 5
        save_policy(summary_enabled=False)
        wait(
            lambda: len(jobs()) == 3, "Policy save did not merge existing pending rows"
        )
        bob_batch = next(job for job in jobs() if job["title"] == "Bob")
        assert len(bob_batch["event_ids"]) == 3
        emit("catchup-after", "Bob", "PRIVATE_CATCHUP_AFTER")
        wait(lambda: events_count() == 8, "Later catch-up event missing")
        assert len(jobs()) == 4
        # Installation recovery conserves rows; normal startup then consolidates.
        command("service", "stop")
        preparation = command("service", "prepare")
        assert preparation["phase"] == "ready"
        with sqlite3.connect(data / "oris.sqlite") as offline:
            assert (
                offline.execute(
                    "SELECT count(*) FROM jobs WHERE source_id='notification-fixture'"
                ).fetchone()[0]
                == 4
            ), "Offline install preparation changed waiting rows"
        command("service", "start", "--resources", str(resources))
        wait(lambda: len(jobs()) == 3, "Restart left old sender rows unmerged")
        wait(
            lambda: all(
                job["handled"] or job["summary_mode"] == "notification_sender"
                for job in jobs()
            ),
            "Consolidated announcements not prepared",
        )
        bob_batch = next(job for job in jobs() if job["title"] == "Bob")
        assert len(bob_batch["event_ids"]) == 4
        assert "PRIVATE_CATCHUP" not in bob_batch["text"]
        assert len(requests) == requests_before
        assert events_count() == 8
        return_probe = "skipped: desktop session locked"
        assert not call("secrets.status")["minimax"]["configured"], (
            "Return probe requires no speech credential"
        )
        if not call("get_snapshot")["presence"]["locked"]:
            current = command("settings", "get")
            call(
                "update_settings",
                {
                    "patch": {
                        "muted": False,
                        "quiet": False,
                        "quiet_schedule_enabled": False,
                        "pause_during_meetings": False,
                    }
                },
                revision=current["revision"],
            )
            call("check_and_speak")

            def timeline():
                with sqlite3.connect(
                    (data / "oris.sqlite").as_uri() + "?mode=ro", uri=True
                ) as db:
                    row = db.execute(
                        "SELECT data FROM jobs WHERE json_extract(data,'$.summary_mode')='timeline' AND status!='cancelled' ORDER BY created_at DESC LIMIT 1"
                    ).fetchone()
                    return json.loads(row[0]) if row else None

            wait(
                lambda: timeline() is not None and bool(timeline()["text"]),
                "Return briefing was not composed",
                timeout=40,
            )
            batch = timeline()
            assert len(batch["event_ids"]) == 6
            assert batch["text"].find("Bob") < batch["text"].find("Alice")
            assert "PRIVATE_" not in batch["text"] and len(requests) == requests_before
            assert not call("secrets.status")["minimax"]["configured"]
            return_probe = "passed: one chronological parent; private originals excluded; no speech credential"
            current = command("settings", "get")
            call(
                "update_settings",
                {"patch": {"muted": True}},
                revision=current["revision"],
            )
        report = {
            "typed_options_round_trip": True,
            "concurrent_original_and_settings_completed": True,
            "original_reads_created_while_muted": original_reads,
            "stale_save_refused": True,
            "default_debounce_seconds": 30,
            "per_sender_deadlines_independent": True,
            "source_batches_before_return": 3,
            "return_worker_probe": return_probe,
            "original_events_retained": 8,
            "policy_save_merges_existing_pending": True,
            "restart_consolidates_old_sender_rows": True,
            "offline_install_preparation_preserves_pending_rows": True,
            "enable_ai_processes_pending": True,
            "private_mode_uses_local_announcements": True,
            "private_bodies_not_sent_to_ai": True,
            "old_summary_replay_refused": True,
            "private_original_playback_refused": True,
            "repeated_polls_deduplicated": True,
            "audio_safety": "muted except return probe with confirmed absent speech credential",
            "provider": "loopback synthetic stub",
        }
        print(json.dumps(report, indent=2))
        success = True
    finally:
        server.shutdown()
        server.server_close()
        notifications.close()
        try:
            command("service", "stop")
        except Exception:
            print("Stopped-fixture cleanup needs inspection:", root)
            raise
        else:
            if success:
                shutil.rmtree(root)
            else:
                print("Stopped diagnostic fixture:", root)


if __name__ == "__main__":
    main()
