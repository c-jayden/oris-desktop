#!/usr/bin/env python3
"""Typecheck actual Windows config/DB/credential/mail code without running it.

SQLite is declaration-only (no bundled C/link); the provider client is compiled
without a TLS backend. Native host/device/packaging are outside this harness.
No production module is replaced with a successful behavioral stub.
"""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
from build_policy import build_environment, target_directory, typecheck_fixture


def module(root, folder, name):
    return (
        "#[path = "
        + json.dumps(str(root / "src-tauri/src" / folder / (name + ".rs")))
        + "] pub mod "
        + name
        + ";\n"
    )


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
    parser.add_argument("--core", action="store_true")
    parser.add_argument("--target-dir")
    args = parser.parse_args()
    root = Path(__file__).resolve().parent.parent
    environment = build_environment(root)
    cache = target_directory(root, args.target_dir)
    with typecheck_fixture("oris-win-storage-", args.output) as fixture:
        (fixture / "src").mkdir()
        (fixture / "Cargo.toml").write_text("""[package]
    name = "oris-windows-storage-check"
    version = "0.0.0"
    edition = "2021"
    [features]
    default = ["isolated-release"]
    isolated-release = []
    desktop = []
    [dependencies]
    tokio = { version = "=1.53.1", features = ["net","rt-multi-thread","io-util","time","sync","macros","process"] }
    windows-sys = { version = "=0.61.2", features = ["Win32_Foundation","Win32_Security","Win32_Security_Authorization","Win32_System_Threading","Win32_System_Diagnostics_ToolHelp","Win32_System_Pipes","Win32_System_Memory","Win32_Storage_FileSystem","Win32_Security_Cryptography", "Win32_Security_WinTrust", "Win32_Security_Cryptography_Catalog", "Win32_Security_Cryptography_Sip","Win32_UI_WindowsAndMessaging","Win32_Graphics_Gdi","Win32_System_LibraryLoader","Win32_System_Registry","Win32_UI_Shell"] }
    serde = { version = "1", features = ["derive"] }
    serde_json = "1"
    sha2 = "0.10"
    hex = "0.4"
    log = "0.4"
    uuid = { version = "1", features = ["v4","serde"] }
    tempfile = "3"
    toml = "1.1.6"
    dotenvy = "0.15"
    rusqlite = { version = "0.32", features = ["backup"] }
    chrono = { version = "0.4", features = ["serde"] }
    reqwest = { version = "0.12", default-features = false, features = ["json"] }
    native-tls = "0.2"
    imap = "2.4.1"
    imap-proto = "0.10.2"
    mailparse = "0.16"
    encoding_rs = "0.8"
    plist = "1.7"
    libc = "0.2"
    axum = "0.8"
    rodio = { version = "0.20.1", default-features = false, features = ["mp3","wav"] }
    cpal = "0.15"
    argon2 = "0.5"
    rand_core = { version = "0.6", features = ["getrandom"] }
    tower-http = { version = "0.6", features = ["limit","trace"] }
    tower = { version = "0.5", features = ["util"] }
    http-body-util = "0.1"
    windows-future = "=0.2.1"
    windows = { version = "0.61", features = ["Win32_Foundation","Win32_UI_WindowsAndMessaging","Win32_UI_Shell","Win32_System_WinRT","Win32_Storage_Packaging_Appx","Win32_System_Com","Win32_System_TaskScheduler","Win32_System_Variant","Win32_System_Ole","Win32_Storage_FileSystem","Win32_UI_Shell_Common","Management_Deployment","ApplicationModel","Foundation","Storage_Search"] }
    global-hotkey = "0.8.0"
    tray-icon = { version = "0.24.2", default-features = false }
    base64 = "0.22"
    png = "0.17"
    """)
        source = module(root, "", "instance") + module(root, "domain", "mod").replace(
            "pub mod mod;", "pub mod domain;"
        )
        source += (
            "pub mod app {\n"
            + "".join(
                module(root, "app", name)
                for name in ["context", "diagnostics", "mail_setup"]
            )
            + "}\n"
        )
        source += "pub mod platform {\n" + "".join(
            module(root, "platform", name)
            for name in [
                "windows_security",
                "windows_files",
                "windows_credentials",
                "sms",
                "sms_body",
            ]
        )
        source += "pub mod windows { pub use super::windows_credentials::{read_protected,write_protected,delete_protected}; } }\n"
        source += (
            "pub mod integrations {\n"
            + "".join(
                module(root, "integrations", name) for name in ["mail", "services"]
            )
            + "}\n"
        )
        source += "pub mod control {\n" + module(root, "control", "protocol") + "}\n"
        source += module(root, "storage", "mod").replace(
            "pub mod mod;", "pub mod storage;"
        )
        if args.core:
            import re

            source = (root / "src-tauri/src/lib.rs").read_text()
            source = re.sub(
                r"^mod ([a-z_]+);$",
                lambda match: (
                    "#[path = "
                    + json.dumps(str(root / "src-tauri/src" / (match.group(1) + ".rs")))
                    + "] mod "
                    + match.group(1)
                    + ";"
                ),
                source,
                flags=re.MULTILINE,
            )
            source = (
                source.replace(
                    str(root / "src-tauri/src/app.rs"),
                    str(root / "src-tauri/src/app/mod.rs"),
                )
                .replace(
                    str(root / "src-tauri/src/domain.rs"),
                    str(root / "src-tauri/src/domain/mod.rs"),
                )
                .replace(
                    str(root / "src-tauri/src/integrations.rs"),
                    str(root / "src-tauri/src/integrations/mod.rs"),
                )
                .replace(
                    str(root / "src-tauri/src/platform.rs"),
                    str(root / "src-tauri/src/platform/mod.rs"),
                )
                .replace(
                    str(root / "src-tauri/src/storage.rs"),
                    str(root / "src-tauri/src/storage/mod.rs"),
                )
                .replace(
                    str(root / "src-tauri/src/control.rs"),
                    str(root / "src-tauri/src/control/mod.rs"),
                )
            )
        (fixture / "src/lib.rs").write_text(source)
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
                "Windows storage typecheck failed; inspect "
                + str(Path(args.output).with_suffix(".log"))
            )
        if source_digest(root) != before:
            raise RuntimeError(
                "Rust sources changed during typecheck; rerun against a stable snapshot."
            )
        report = {
            "checks": {
                "actual_config_env_and_full_db_modules_typecheck": True,
                "actual_guarded_mail_ownership_cleanup_and_leases_typecheck": True,
                "actual_windows_dpapi_and_private_files_typecheck": True,
                "test_bodies_compile_without_platform_success_stubs": True,
            },
            "target": "x86_64-pc-windows-msvc",
            "limits": [
                "Typecheck only; no Windows test body or native runtime was executed.",
                "SQLite has no bundled C/link in this harness; provider HTTP code has no TLS backend here. Product SQLite/TLS linkage and provider execution are not accepted.",
                "Core/device/native host and install/legacy migration are not included; Windows installation capability remains disabled.",
            ],
        }
        if args.core:
            report["checks"][
                "actual_headless_core_actions_workers_and_control_typecheck"
            ] = True
            report["checks"][
                "actual_windows_service_session_loop_and_cli_lifecycle_typecheck"
            ] = True
            report["checks"][
                "actual_windows_catalog_msix_and_package_contract_typecheck"
            ] = True
            report["checks"][
                "shared_windows_offline_prepare_backup_and_startup_fence_typecheck"
            ] = True
            report["checks"][
                "windows_legacy_image_fence_import_and_copy_migration_typecheck"
            ] = True
            report["checks"][
                "windows_installed_binding_journal_tasks_and_dev_installer_typecheck"
            ] = True
            report["checks"]["windows_exact_legacy_run_value_transaction_typecheck"] = (
                True
            )
            report["checks"][
                "windows_sparse_identity_transition_native_deployment_and_host_gate_typecheck"
            ] = True
            report["checks"][
                "windows_known_folder_default_publication_cli_and_primary_launcher_typecheck"
            ] = True
            report["checks"][
                "windows_journaled_uninstall_exact_identity_and_resumable_code_cleanup_typecheck"
            ] = True
            report["checks"][
                "windows_offline_production_preparation_migration_and_publication_orchestration_typecheck"
            ] = True
            report["checks"][
                "windows_owned_shell_launcher_streams_and_shared_folder_acl_preservation_typecheck"
            ] = True
            report["checks"][
                "windows_exact_arp_ui_helper_and_deployed_legacy_guard_handoff_typecheck"
            ] = True
            report["limits"][-1] = (
                "Actual headless Rust library/test bodies compile. Native C++/SDK/link, Tauri GUI, live execution and install/legacy migration remain unverified; Windows installation capability stays disabled."
            )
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
