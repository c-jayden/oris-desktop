"""Install a nonblocking hook; Codex still requires the user's trust review."""

import argparse
import json
import os
from pathlib import Path
import secrets
import shlex
import shutil
import time


def write_private(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(path.name + ".tmp")
    fd = os.open(temporary, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    os.fchmod(fd, 0o600)
    with os.fdopen(fd, "w") as stream:
        json.dump(value, stream, ensure_ascii=False, indent=2)
        stream.write("\n")
    temporary.replace(path)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--session", required=True)
    parser.add_argument("--endpoint", default="http://127.0.0.1:17653")
    args = parser.parse_args()
    root = Path(__file__).resolve().parent
    config_path = (
        Path.home() / "Library/Application Support/com.jaydenh.oris/codex-hook.json"
    )
    config = (
        json.loads(config_path.read_text())
        if config_path.exists()
        else {"token": secrets.token_urlsafe(48)}
    )
    config.update(endpoint=args.endpoint, session_ids=[args.session])
    hooks_path = (
        Path(os.environ.get("CODEX_HOME", str(Path.home() / ".codex"))) / "hooks.json"
    )
    hooks = json.loads(hooks_path.read_text()) if hooks_path.exists() else {}
    command = (
        "python3 "
        + shlex.quote(str(root / "codex_to_oris.py"))
        + " --config "
        + shlex.quote(str(config_path))
    )
    groups = hooks.setdefault("hooks", {}).setdefault("Stop", [])
    # Update our own entry only; leave other hook definitions unchanged.
    kept = []
    for group in groups:
        handlers = [
            handler
            for handler in group.get("hooks", [])
            if str(root / "codex_to_oris.py") not in handler.get("command", "")
        ]
        if handlers:
            kept.append({**group, "hooks": handlers})
    groups[:] = kept
    groups.append({"hooks": [{"type": "command", "command": command, "timeout": 5}]})
    if hooks_path.exists():
        backup = hooks_path.with_name("hooks.json.backup-" + str(time.time_ns()))
        shutil.copy2(hooks_path, backup)
    write_private(config_path, config)
    write_private(hooks_path, hooks)
    print(
        "Hook installed. Review and trust it in Codex Hooks settings, then restart ORIS."
    )


if __name__ == "__main__":
    main()
