#!/usr/bin/env python3
"""Verify notification polling, source matching and durable dedupe with synthetic data.

Uses a private HOME/database and a synthetic configured source. No messages are
sent, no provider credentials are supplied, and playback/camera are disabled.
"""

import argparse
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import sqlite3
import subprocess
import tempfile
import time


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--package", type=Path, required=True)
    parser.add_argument("--legacy-baseline", action="store_true")
    args = parser.parse_args()
    package = args.package.resolve(strict=True)
    cli = package / "Contents/MacOS/oris"
    root = Path(tempfile.mkdtemp(prefix="oris-notifications-", dir="/tmp"))
    home, data = root / "home", root / "data"
    home.mkdir(mode=0o700)
    bundle_id = "test.oris.notification-fixture"
    path = home / "Library/Group Containers/group.com.apple.usernoted/db2/db"
    path.parent.mkdir(parents=True)
    notification_db = sqlite3.connect(path)
    notification_db.executescript(
        "PRAGMA journal_mode=WAL; CREATE TABLE app(app_id INTEGER, identifier TEXT); CREATE TABLE record(uuid TEXT, app_id INTEGER, delivered_date REAL, data BLOB);"
    )
    notification_db.execute("INSERT INTO app VALUES(1, ?)", (bundle_id,))
    notification_db.commit()
    environment = {k: v for k, v in os.environ.items() if not k.startswith("ORIS_")}
    environment["HOME"] = str(home)

    def command(*words, params=None, revision=None, key=None):
        argv = [str(cli), "--data-dir", str(data), *words]
        if params is not None:
            argv.append("--params-stdin")
        if revision is not None:
            argv += ["--expected-revision", str(revision)]
        if key:
            argv += ["--request-key", key]
        result = subprocess.run(
            argv,
            input=json.dumps(params) if params is not None else None,
            capture_output=True,
            text=True,
            env=environment,
            timeout=90,
        )
        if result.returncode:
            raise RuntimeError(result.stderr)
        return json.loads(result.stdout)

    try:
        command(
            "service",
            "start",
            "--resources",
            str(package / "Contents/Resources"),
            "--no-workers",
        )
        settings = command("settings", "get")
        command(
            "settings",
            "update",
            params={
                "patch": {
                    "muted": True,
                    "camera_assist_enabled": False,
                    "notifications_enabled": True,
                    "presence_enabled": False,
                    "server": {"enabled": False},
                }
            },
            revision=settings["revision"],
            key="fixture-settings",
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
        text += '\n[[sources]]\nid = "notification-fixture"\nname = "Notification Fixture"\nkind = "notification"\nenabled = true\nsensitivity = "normal"\nsummary_enabled = false\ncreated_at = 1\nconfig = { bundle_id = "test.oris.notification-fixture" }\n'
        if not args.legacy_baseline:
            # Reproduce Notification Center's lowercase ID versus the installed
            # application's mixed-case ID, as observed with WeChat.
            text = text.replace(
                'bundle_id = "test.oris.notification-fixture"',
                'bundle_id = "test.oris.Notification-Fixture"',
            )
        configuration.write_text(text)
        command("service", "start", "--resources", str(package / "Contents/Resources"))
        source = next(
            s for s in command("sources", "list") if s["kind"] == "notification"
        )
        time.sleep(1)
        payload = plistlib.dumps(
            {
                "req": {
                    "titl": "Fixture sender",
                    "body": "Notification pipeline fixture",
                }
            },
            fmt=plistlib.FMT_BINARY,
        )
        notification_db.execute(
            "INSERT INTO record VALUES('fixture-delivery', 1, ?, ?)",
            (time.time() - 978307200, payload),
        )
        notification_db.commit()
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            with sqlite3.connect(
                (data / "oris.sqlite").as_uri() + "?mode=ro", uri=True
            ) as db:
                count = db.execute(
                    "SELECT count(*) FROM events WHERE source_id=?", (source["id"],)
                ).fetchone()[0]
            if count:
                break
            time.sleep(0.25)
        assert count == 1, "Notification did not reach its selected source"
        time.sleep(7)
        with sqlite3.connect(
            (data / "oris.sqlite").as_uri() + "?mode=ro", uri=True
        ) as db:
            assert (
                db.execute(
                    "SELECT count(*) FROM events WHERE source_id=?", (source["id"],)
                ).fetchone()[0]
                == 1
            )
            assert db.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
        access = command("call", "get_snapshot")["diagnostics"]["notification_access"]
        if not args.legacy_baseline:
            assert access["last_collection"]["database_read"]
        print(
            json.dumps(
                {
                    "selected_source_ingested": True,
                    "repeated_poll_deduplicated": True,
                    "integrity": "ok",
                }
            )
        )
    finally:
        try:
            command("service", "stop")
        except Exception:
            print("Fixture retained for inspection:", root)
            raise
        else:
            notification_db.close()
            shutil.rmtree(root)


if __name__ == "__main__":
    main()
