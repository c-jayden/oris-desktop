#!/usr/bin/env python3
"""Run this workspace's Cargo checks with the shared disk/concurrency policy."""

from pathlib import Path
import subprocess
import sys
from build_policy import build_environment


def main():
    if len(sys.argv) < 2 or sys.argv[1] not in ("build", "check", "test", "clippy"):
        raise SystemExit(
            "Usage: python3 scripts/cargo-low-disk.py build|check|test|clippy [cargo options]"
        )
    root = Path(__file__).resolve().parent.parent
    environment = build_environment(root)
    command = [
        "cargo",
        sys.argv[1],
        "--manifest-path",
        str(root / "src-tauri/Cargo.toml"),
        *sys.argv[2:],
    ]
    raise SystemExit(subprocess.call(command, cwd=root, env=environment))


if __name__ == "__main__":
    main()
