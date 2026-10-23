"""Metadata-only Stop notifications with durable per-turn dedupe and session batching."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import time
import urllib.request

QUIET_SECONDS = 10
MAX_WAIT_SECONDS = 60
TOKEN_VARIABLE = "ORIS_SOURCE_E26DA663_1AA4_4240_9F55_59E69C01BDCF_TOKEN"


def database(path):
    path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    connection = sqlite3.connect(path, timeout=2, isolation_level=None)
    os.chmod(path, 0o600)
    connection.executescript("""
        CREATE TABLE IF NOT EXISTS seen (identity TEXT PRIMARY KEY);
        CREATE TABLE IF NOT EXISTS pending (
          session TEXT PRIMARY KEY, batch TEXT NOT NULL, first REAL NOT NULL,
          last REAL NOT NULL, count INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS deliveries (
          batch TEXT PRIMARY KEY, state TEXT NOT NULL, created REAL NOT NULL);
    """)
    return connection


def enqueue(connection, event, now, excluded=()):
    if event.get("hook_event_name") != "Stop" or event.get("stop_hook_active"):
        return None
    session, turn = event.get("session_id"), event.get("turn_id")
    if (
        not isinstance(session, str)
        or not isinstance(turn, str)
        or not session
        or not turn
        or session in excluded
    ):
        return None
    session_key = hashlib.sha256(session.encode()).hexdigest()
    identity = hashlib.sha256((session + ":" + turn).encode()).hexdigest()
    connection.execute("BEGIN IMMEDIATE")
    try:
        fresh = connection.execute(
            "INSERT OR IGNORE INTO seen VALUES(?)", (identity,)
        ).rowcount
        if fresh:
            connection.execute(
                """INSERT INTO pending VALUES(?,?,?,?,1)
              ON CONFLICT(session) DO UPDATE SET last=excluded.last,count=pending.count+1""",
                (session_key, identity, now, now),
            )
        connection.commit()
        return session_key if fresh else None
    except Exception:
        connection.rollback()
        raise


def claim(connection, session, now, quiet=QUIET_SECONDS, maximum=MAX_WAIT_SECONDS):
    connection.execute("BEGIN IMMEDIATE")
    try:
        row = connection.execute(
            "SELECT batch,first,last,count FROM pending WHERE session=?", (session,)
        ).fetchone()
        if not row:
            connection.commit()
            return None, None
        batch, first, last, count = row
        wait = min(last + quiet, first + maximum) - now
        if wait > 0:
            connection.commit()
            return None, wait
        connection.execute("DELETE FROM pending WHERE session=?", (session,))
        connection.execute("INSERT INTO deliveries VALUES(?,'claimed',?)", (batch, now))
        connection.commit()
        return {
            "event_id": "codex:" + batch,
            "conversation_id": "codex:" + session,
            "title": "Codex · 会话 " + session[:8],
            "text": "Codex 本轮处理已结束，请回到客户端查看结果。"
            if count == 1
            else "Codex 此会话的连续处理已结束，请回到客户端查看结果。",
        }, 0
    except Exception:
        connection.rollback()
        raise


def send(payload, env_path):
    token = None
    for line in env_path.read_text().splitlines():
        name, sep, value = line.partition("=")
        if sep and name.strip() == TOKEN_VARIABLE:
            token = value.strip().strip('"').strip("'")
            break
    if not token:
        raise ValueError("Missing credential")
    # Exact speech bypasses ORIS's event merge/AI pipeline, avoiding double debounce.
    request = urllib.request.Request(
        "http://127.0.0.1:17654/v1/speak",
        data=json.dumps(payload, ensure_ascii=False).encode(),
        headers={
            "Content-Type": "application/json",
            "Authorization": "Bearer " + token,
        },
        method="POST",
    )
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(request, timeout=3) as response:
        if response.status != 202:
            raise ValueError("Notification not accepted")


def worker(path, session):
    connection = database(path)
    while True:
        payload, wait = claim(connection, session, time.time())
        if payload:
            state = "accepted"
            try:
                send(payload, Path.home() / ".oris/.env")
            except Exception:
                state = "failed"
            connection.execute(
                "UPDATE deliveries SET state=? WHERE batch=?",
                (state, payload["event_id"][6:]),
            )
        elif wait is None:
            return
        else:
            time.sleep(min(wait, 1))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--worker")
    args = parser.parse_args()
    path = Path.home() / ".codex/hooks/oris-notifications/state.sqlite"
    if args.worker:
        worker(path, args.worker)
        return
    raw = sys.stdin.read(262145)
    if len(raw) > 262144:
        return
    event = json.loads(raw)
    config_path = Path.home() / ".codex/hooks/oris-notification-preferences.json"
    config = json.loads(config_path.read_text()) if config_path.exists() else {}
    connection = database(path)
    session = enqueue(
        connection, event, time.time(), config.get("excluded_session_ids", [])
    )
    connection.close()
    if session:
        # Each new event owns a worker; the atomic claim allows only one delivery.
        # Workers also cover the race where an earlier worker is just exiting.
        subprocess.Popen(
            [sys.executable, str(Path(__file__).resolve()), "--worker", session],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
            close_fds=True,
        )


if __name__ == "__main__":
    try:
        main()
    except Exception:
        pass
    if "--worker" not in sys.argv:
        print("{}")
