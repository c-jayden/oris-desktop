#!/usr/bin/env python3
"""Build independent Windows development artifacts; never install or register them.

Requires the real Windows SDK/OpenCV toolchain. Runtime role probes run only on
executables produced by these successful builds, before any Service is started.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import uuid
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from build_policy import build_environment


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--output", required=True)
    parser.add_argument("--build-id", default=None)
    args = parser.parse_args()
    if os.name != "nt":
        parser.error(
            "Run this builder on Windows with the real MSVC/SDK toolchain; no native build bypass is provided."
        )
    root = Path(__file__).resolve().parents[2]
    output = Path(args.output)
    if not output.is_absolute() or output.exists():
        parser.error("Output must be a new absolute directory.")
    environment = build_environment(root)
    environment["CARGO_INCREMENTAL"] = "0"  # Both builds use the release profile.
    build_id = (args.build_id or os.environ.get("ORIS_BUILD_ID") or "").strip() or str(
        uuid.uuid4()
    )
    environment["ORIS_BUILD_ID"] = build_id

    def run(command):
        build_environment(root)
        subprocess.run(command, cwd=root, env=environment, check=True)

    # Use a file so cmd.exe does not reinterpret the JSON quotes.
    with tempfile.TemporaryDirectory() as temporary:
        config = Path(temporary) / "beta.conf.json"
        config.write_text(
            json.dumps({"identifier": "com.jaydenh.oris.release.client"}),
            encoding="utf-8",
        )
        # Tauri may rebuild all bins with desktop features. Headless bins are rebuilt
        # last, then each executable must report its actual compiled role/features.
        run(
            [
                "pnpm.cmd",
                "exec",
                "tauri",
                "build",
                "--target",
                "x86_64-pc-windows-msvc",
                "--no-bundle",
                "--features",
                "isolated-release",
                "--config",
                str(config),
            ]
        )
    run(
        [
            "cargo",
            "build",
            "--manifest-path",
            "src-tauri/Cargo.toml",
            "--target",
            "x86_64-pc-windows-msvc",
            "--release",
            "--no-default-features",
            "--features",
            "isolated-release",
            "--bins",
            "-j",
            "1",
        ]
    )
    binaries = root / "src-tauri/target/x86_64-pc-windows-msvc/release"
    identities = {}
    for filename, role in [
        ("oris-desktop.exe", "client"),
        ("oris-service.exe", "service"),
        ("oris.exe", "cli"),
    ]:
        result = subprocess.run(
            [str(binaries / filename), "--runtime-role"],
            env=environment,
            capture_output=True,
            timeout=10,
            check=True,
        )
        if len(result.stdout) > 65536:
            raise RuntimeError("Runtime role output exceeds its bound.")
        identity = json.loads(result.stdout)
        if (
            identity.get("product") != "ORIS"
            or identity.get("role") != role
            or identity.get("contract") != 1
            or identity.get("build_id") != build_id
            or identity.get("standalone") is not True
            or identity.get("desktop") != (role == "client")
        ):
            raise RuntimeError("Actual compiled role/features differ: " + filename)
        if role == "client" and (
            identity.get("identifier") != "com.jaydenh.oris.release.client"
            or identity.get("frontend_embedded") is not True
        ):
            raise RuntimeError("GUI must have its own identity and embedded frontend.")
        identities[filename] = identity
    output.mkdir(parents=True, exist_ok=False)
    for filename, identity in identities.items():
        target = output / filename
        shutil.copy2(binaries / filename, target)
        digest = hashlib.sha256()
        with target.open("rb") as source:
            for chunk in iter(lambda: source.read(1024 * 1024), b""):
                digest.update(chunk)
        digest = digest.hexdigest()
        target.with_suffix(".runtime.json").write_text(
            json.dumps({"schema": 1, "sha256": digest, "identity": identity}, indent=2)
            + "\n",
            encoding="utf-8",
        )
    dlls = sorted((root / "src-tauri/resources/native-windows").glob("*.dll"))
    if not dlls:
        raise RuntimeError("No staged OpenCV/MSVC runtime DLLs; output is incomplete.")
    for dll in dlls:
        shutil.copy2(dll, output / dll.name)
    resources = output / "resources"
    resources.mkdir()
    shutil.copytree(root / "src-tauri/resources/models", resources / "models")
    shutil.copy2(
        root / "src-tauri/resources/MODEL_LICENSES.md", resources / "MODEL_LICENSES.md"
    )
    shutil.copy2(
        root / "src-tauri/icons/tray-pending/72x72.png",
        resources / "code-alert-mark.png",
    )
    shutil.copytree(
        root / "src-tauri/resources/native-windows/native-licenses",
        resources / "native-licenses",
    )
    contracts = {value["installation_contract"] for value in identities.values()}
    if len(contracts) != 1:
        raise RuntimeError("Built executable installation contracts differ.")
    (output / "development-artifacts.json").write_text(
        json.dumps(
            {
                "schema": 1,
                "build_id": build_id,
                "installed": False,
                "signed_release": False,
                "runtime_accepted": False,
                "windows_installation_contract": contracts.pop(),
                "roles": identities,
                "resources": str(resources),
                "limits": [
                    "Build and role metadata only. No Service, GUI workflow, devices, permissions, login task or production migration was started.",
                    "This is not a signed installer or notification identity package.",
                ],
            },
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    print(
        json.dumps(
            {
                "development_artifacts": str(output),
                "installed": False,
                "runtime_accepted": False,
            },
            indent=2,
        )
    )


if __name__ == "__main__":
    main()
