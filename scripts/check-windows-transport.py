#!/usr/bin/env python3
"""Cross-typecheck actual transport modules without claiming Windows runtime.

Actual transport, token identity, private-file and DPAPI sources are included
directly. This checks Windows declarations/types, not runtime security.
"""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
from build_policy import build_environment, target_directory, typecheck_fixture


def source_digest(root):
    digest = hashlib.sha256()
    files = sorted((root / "src-tauri/src").rglob("*.rs")) + [
        root / "src-tauri/Cargo.toml"
    ]
    for path in files:
        digest.update(str(path.relative_to(root)).encode())
        digest.update(b"\0")
        digest.update(path.read_bytes())
        digest.update(b"\0")
    return digest.hexdigest()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--output", required=True)
    parser.add_argument("--target-dir")
    args = parser.parse_args()
    root = Path(__file__).resolve().parent.parent
    environment = build_environment(root)
    cache = target_directory(root, args.target_dir)
    with typecheck_fixture("oris-win-transport-", args.output) as fixture:
        (fixture / "src").mkdir()
        (fixture / "Cargo.toml").write_text("""[package]
    name = "oris-windows-transport-check"
    version = "0.0.0"
    edition = "2021"
    [dependencies]
    tokio = { version = "=1.53.1", features = ["net","rt","io-util","time","sync","macros"] }
    windows-sys = { version = "=0.61.2", features = ["Win32_Foundation","Win32_Security","Win32_Security_Authorization","Win32_System_Threading","Win32_System_Diagnostics_ToolHelp","Win32_System_Pipes","Win32_System_Memory","Win32_Storage_FileSystem","Win32_Security_Cryptography", "Win32_Security_WinTrust", "Win32_Security_Cryptography_Catalog", "Win32_Security_Cryptography_Sip","Win32_UI_WindowsAndMessaging","Win32_Graphics_Gdi","Win32_System_LibraryLoader"] }
    serde = { version = "1", features = ["derive"] }
    serde_json = "1"
    sha2 = "0.10"
    hex = "0.4"
    log = "0.4"
    uuid = { version = "1", features = ["v4"] }
    tempfile = "3"
    """)
        source = "pub mod platform {\n"
        platform_names = ["windows_security", "windows_files", "windows_credentials"]
        for name in platform_names:
            source += (
                "#[path = "
                + json.dumps(
                    str(root / "src-tauri/src/platform" / (name + ".rs")),
                    ensure_ascii=False,
                )
                + "] pub mod "
                + name
                + ";\n"
            )
        source += "pub mod windows { pub use super::windows_credentials::{read_protected,write_protected,delete_protected}; } }\npub mod control {\n"
        names = ["protocol", "framed_writer", "windows_pipe", "client", "shared_client"]
        for name in names:
            source += (
                "#[path = "
                + json.dumps(
                    str(root / "src-tauri/src/control" / (name + ".rs")),
                    ensure_ascii=False,
                )
                + "] pub mod "
                + name
                + ";\n"
            )
        (fixture / "src/lib.rs").write_text(source + "}\n")
        before = source_digest(root)
        log = fixture / "typecheck.log"
        with log.open("w") as output:
            result = subprocess.run(
                [
                    "cargo",
                    "check",
                    "--manifest-path",
                    str(fixture / "Cargo.toml"),
                    "--target",
                    "x86_64-pc-windows-msvc",
                    "--tests",
                    "-j",
                    "1",
                    "--target-dir",
                    str(cache),
                ],
                stdout=output,
                stderr=subprocess.STDOUT,
                env=environment,
            )
        if result.returncode:
            raise RuntimeError(
                "Windows transport typecheck failed; inspect "
                + str(Path(args.output).with_suffix(".log"))
            )
        if source_digest(root) != before:
            raise RuntimeError(
                "Rust sources changed during typecheck; rerun against a stable snapshot."
            )
        report = {
            "checks": {
                "actual_windows_pipe_module_typechecks": True,
                "actual_cli_client_and_gui_multiplexer_typecheck": True,
                "same_actual_framing_and_writer_typecheck": True,
                "actual_user_acl_file_and_dpapi_modules_typecheck": True,
            },
            "target": "x86_64-pc-windows-msvc",
            "modules": names + platform_names,
            "limits": [
                "Cross-typecheck only: no Windows execution, ACL/session denial or pipe runtime accepted.",
                "Actual Rust DPAPI/ACL adapters typecheck; Windows execution, legacy blob interoperability and file/credential runtime behavior remain unverified.",
                "Full Service host/lifecycle/CLI integration and Windows packaging remain unfinished; installation capability stays disabled.",
            ],
        }
        report["rust_sources_sha256"] = before
        Path(args.output).write_text(json.dumps(report, indent=2) + "\n")
        print(
            json.dumps(
                {
                    "temporary_fixture_removed_on_exit": True,
                    "diagnostics": str(Path(args.output).with_suffix(".log")),
                    "verification": report,
                },
                indent=2,
            )
        )


if __name__ == "__main__":
    main()
