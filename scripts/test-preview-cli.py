#!/usr/bin/env python3
"""Exercise the real CLI preview client against a synthetic framed peer.

No camera, native permission, business database or provider is accessed.
"""

import json
import os
from pathlib import Path
import selectors
import socket
import struct
import subprocess
import tempfile
import threading
import time


def main():
    with tempfile.TemporaryDirectory(
        prefix="oris-preview-peer-", dir="/tmp"
    ) as directory:
        check_preview(Path(directory))


def check_preview(data):
    root = Path(__file__).resolve().parent.parent
    control = data / "control"
    control.mkdir(mode=0o700)
    (control / "owner.token").write_text(
        "synthetic-owner-credential-with-sufficient-length"
    )
    (control / "owner.token").chmod(0o600)
    listener = socket.socket(socket.AF_UNIX)
    listener.bind(str(control / "owner.sock"))
    listener.listen(4)
    stopped = threading.Event()
    errors = []
    seen = []

    def peer():
        selector = selectors.DefaultSelector()
        selector.register(listener, selectors.EVENT_READ)
        sequence = 0
        deadline = time.monotonic() + 60
        try:
            while not stopped.is_set() and time.monotonic() < deadline:
                for selected, _ in selector.select(0.1):
                    connection = selected.fileobj
                    if connection is listener:
                        connection, _ = listener.accept()
                        connection.settimeout(3)
                        selector.register(connection, selectors.EVENT_READ)
                        continue

                    def exact(count):
                        output = bytearray()
                        while len(output) < count:
                            chunk = connection.recv(count - len(output))
                            if not chunk:
                                return None
                            output.extend(chunk)
                        return output

                    header = exact(4)
                    if header is None:
                        selector.unregister(connection)
                        connection.close()
                        continue
                    size = struct.unpack(">I", header)[0]
                    assert 0 < size <= 1024 * 1024
                    request = json.loads(exact(size))
                    method = request["method"]
                    seen.append(method)
                    if method == "session.authenticate":
                        result = {"authenticated": True}
                    elif method == "gui.heartbeat":
                        result = {"expires_in_seconds": 15}
                    elif method == "preview.start":
                        result = {
                            "session": {"session_id": "synthetic-preview", "status": 0},
                            "capability": "synthetic-frame-capability",
                        }
                    elif method == "preview.frame":
                        assert request["params"] == {
                            "session_id": "synthetic-preview",
                            "capability": "synthetic-frame-capability",
                        }
                        sequence += 1
                        result = {
                            "active": True,
                            "image": "data:image/jpeg;base64,c3ludGhldGljLWZyYW1l",
                            "sequence": sequence,
                            "error": None,
                        }
                    elif method == "stop_camera_preview":
                        result = None
                    else:
                        raise AssertionError("Unexpected preview method")
                    response = json.dumps(
                        {"jsonrpc": "2.0", "id": request["id"], "result": result}
                    ).encode()
                    connection.sendall(struct.pack(">I", len(response)) + response)
                    if method == "stop_camera_preview":
                        return
            if not stopped.is_set():
                raise RuntimeError("Synthetic preview peer timed out")
        except BaseException as error:
            errors.append(error)
        finally:
            for key in list(selector.get_map().values()):
                if key.fileobj is not listener:
                    key.fileobj.close()
            selector.close()

    thread = threading.Thread(target=peer, daemon=True)
    thread.start()
    try:
        try:
            result = subprocess.run(
                [
                    str(root / "src-tauri/target/debug/oris"),
                    "--data-dir",
                    str(data),
                    "devices",
                    "preview",
                    "--count",
                    "2",
                ],
                capture_output=True,
                text=True,
                timeout=60,
                env={
                    key: value
                    for key, value in os.environ.items()
                    if not key.startswith("ORIS_")
                },
            )
        except subprocess.TimeoutExpired as error:
            raise RuntimeError(
                f"Preview fixture timeout; methods={seen}; peer_errors={errors}; output_bytes={len(error.stdout or b'')}"
            ) from error
    finally:
        stopped.set()
        thread.join(timeout=4)
        listener.close()
    assert not thread.is_alive(), "Synthetic preview peer did not stop"
    assert not errors, errors
    assert result.returncode == 0, result.stderr
    lines = [json.loads(line) for line in result.stdout.splitlines()]
    assert lines[-1] == {"frames": 2}
    assert sum(line.get("active") is True for line in lines) == 2
    assert seen.count("session.authenticate") == 2 and "stop_camera_preview" in seen
    assert (
        "synthetic-frame-capability" not in result.stdout
        and "owner-credential" not in result.stdout
    )
    report = {
        "checks": {
            "cli_uses_separate_owner_and_frame_connections": True,
            "bounded_json_lines_frames": True,
            "capability_is_not_printed": True,
            "normal_completion_requests_camera_stop": True,
        },
        "limits": [
            "Synthetic framed peer and fake frame bytes only; no camera, provider or business data."
        ],
    }
    (root / "docs/service-refactor/verification/preview-cli.json").write_text(
        json.dumps(report, indent=2) + "\n"
    )
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
