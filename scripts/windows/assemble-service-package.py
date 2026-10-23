#!/usr/bin/env python3
"""Seal already-built Windows roles into a new, read-only checked package.

No install, catalog registration, certificate creation/import or Service start.
Production requires actual installation-contract-1 binaries; contract-0 builds
can only produce an explicitly requested development preview.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from build_policy import build_environment


def checked_input(path, directory=False):
    path = Path(path)
    metadata = path.lstat()
    if (
        path.is_symlink()
        or getattr(metadata, "st_file_attributes", 0) & 1024
        or (path.is_dir() != directory)
        or (
            not directory
            and (
                not path.is_file()
                or metadata.st_nlink != 1
                or metadata.st_size > 512 * 1024 * 1024
            )
        )
    ):
        raise RuntimeError(
            "Package inputs may not contain aliases, hard links or unexpected types."
        )
    return path


def json_input(path):
    path = checked_input(path)
    if path.stat().st_size > 65536:
        raise RuntimeError("Package input metadata exceeds its size bound.")
    return json.loads(path.read_bytes())


def digest(path):
    result = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(65536), b""):
            result.update(block)
    return result.hexdigest()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--artifacts", required=True)
    parser.add_argument("--identity-package", required=True)
    parser.add_argument("--identity-metadata", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--development", action="store_true")
    parser.add_argument("--certificate-thumbprint")
    parser.add_argument("--timestamp-url")
    args = parser.parse_args()
    if os.name != "nt":
        parser.error(
            "Actual Windows SDK/trust tooling is required; no native success stub is available."
        )
    root = Path(__file__).resolve().parents[2]
    environment = build_environment(root)
    source = Path(args.artifacts).resolve()
    output = Path(args.output)
    if not output.is_absolute() or output.exists():
        parser.error("Output must be a new absolute package directory.")
    checked_input(source, True)
    checked_input(args.identity_package)
    checked_input(args.identity_metadata)
    checked_input(source / "development-artifacts.json")
    for candidate in source.rglob("*"):
        checked_input(candidate, candidate.is_dir())
    identity = json_input(args.identity_metadata)
    built = json_input(source / "development-artifacts.json")
    if (
        identity.get("name") != "JaydenH.ORIS"
        or identity.get("applicationId") != "OrisDesktop"
    ):
        raise RuntimeError("Unexpected primary package identity.")
    roles = {}
    for filename, role in [
        ("oris-service.exe", "service"),
        ("oris.exe", "cli"),
        ("oris-desktop.exe", "client"),
    ]:
        metadata = json_input((source / filename).with_suffix(".runtime.json"))
        actual = metadata["identity"]
        if (
            metadata.get("schema") != 1
            or metadata["sha256"] != digest(source / filename)
            or actual["role"] != role
            or actual["build_id"] != built["build_id"]
            or actual["desktop"] != (role == "client")
            or actual["standalone"] is not True
        ):
            raise RuntimeError("Source artifacts changed or mix executable roles.")
        roles[filename] = metadata
    first = roles["oris-service.exe"]["identity"]
    contract = first["installation_contract"]
    if not args.development and contract != 1:
        raise RuntimeError(
            "This actual Windows build does not implement installed startup/migration. Production packaging refused before signing."
        )
    if any(
        value["identity"]["installation_contract"] != contract
        or value["identity"]["package_version"] != first["package_version"]
        for value in roles.values()
    ):
        raise RuntimeError("Actual runtime contracts/versions differ.")
    thumb = args.certificate_thumbprint
    if not args.development and not thumb:
        parser.error(
            "Production packaging requires an existing code-signing certificate."
        )
    if thumb and (
        len(thumb) != 40 or any(c not in "0123456789abcdefABCDEF" for c in thumb)
    ):
        parser.error("Certificate thumbprint must be 40 hexadecimal characters.")
    if thumb and not args.timestamp_url:
        parser.error("A timestamp URL is required for a signed release/catalog.")
    if args.timestamp_url:
        from urllib.parse import urlparse

        url = urlparse(args.timestamp_url)
        if url.scheme != "https" or not url.netloc or url.username or url.password:
            parser.error("Use an HTTPS timestamp URL without credentials.")

    # Fixed script and environment data avoid shell interpolation of paths/names.
    def powershell(script, extra):
        import base64

        env = environment.copy()
        env.update(extra)
        return subprocess.run(
            [
                "powershell.exe",
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-EncodedCommand",
                base64.b64encode(script.encode("utf-16le")).decode(),
            ],
            env=env,
            capture_output=True,
            encoding="utf-8",
            timeout=180,
            check=True,
        )

    signer = None
    if thumb:
        cert = powershell(
            "$ErrorActionPreference='Stop'; $c=Get-Item -LiteralPath ('Cert:\\CurrentUser\\My\\'+$env:ORIS_SIGNING_THUMBPRINT); if(-not $c.HasPrivateKey){throw 'Existing private signing key required'}; $sha=[Security.Cryptography.SHA256]::Create(); [Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); @{subject=$c.Subject;sha256=([BitConverter]::ToString($sha.ComputeHash($c.RawData))).Replace('-','').ToLowerInvariant()} | ConvertTo-Json -Compress",
            {"ORIS_SIGNING_THUMBPRINT": thumb},
        )
        cert = json.loads(cert.stdout)
        if cert["subject"] != identity["publisher"]:
            raise RuntimeError(
                "Signing certificate must match the sparse package publisher."
            )
        signer = cert["sha256"]
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(
        prefix="oris-package-stage-", dir=output.parent
    ) as temporary:
        stage = Path(temporary) / "package"
        stage.mkdir()
        for filename in roles:
            shutil.copy2(source / filename, stage / filename)
        for dll in source.glob("*.dll"):
            shutil.copy2(dll, stage / dll.name)
        shutil.copytree(source / "resources", stage / "resources")
        (stage / "identity").mkdir()
        shutil.copy2(args.identity_package, stage / "identity/OrisIdentity.msix")
        if thumb:
            for filename in roles:
                subprocess.run(
                    [
                        "signtool.exe",
                        "sign",
                        "/fd",
                        "SHA256",
                        "/sha1",
                        thumb,
                        "/s",
                        "My",
                        "/tr",
                        args.timestamp_url,
                        "/td",
                        "SHA256",
                        str(stage / filename),
                    ],
                    env=environment,
                    check=True,
                    timeout=180,
                )
        for filename, metadata in roles.items():
            metadata = dict(metadata)
            metadata["sha256"] = digest(stage / filename)
            (stage / filename).with_suffix(".runtime.json").write_text(
                json.dumps(metadata, indent=2) + "\n", encoding="utf-8"
            )
        files = {}
        for path in sorted(stage.rglob("*")):
            if path.is_symlink():
                raise RuntimeError("Package source may not contain aliases.")
            if path.is_file():
                files[path.relative_to(stage).as_posix()] = {
                    "sha256": digest(path),
                    "bytes": path.stat().st_size,
                }
        manifest = {
            "schema": 1,
            "layout": "windows-user-session-service",
            "contract": 1,
            "installation_contract": contract,
            "identifier": "com.jaydenh.oris.release",
            "client_identifier": "com.jaydenh.oris.release.client",
            "version": first["package_version"],
            "build_id": first["build_id"],
            "development": args.development,
            "signer_sha256": signer,
            "service": "oris-service.exe",
            "cli": "oris.exe",
            "client": "oris-desktop.exe",
            "resources": "resources",
            "identity": {
                "name": identity["name"],
                "publisher": identity["publisher"],
                "version": identity["version"],
                "application_id": identity["applicationId"],
                "executable": "oris-service.exe",
            },
            "supported_database_schemas": [6],
            "files": files,
        }
        (stage / "service-package.json").write_text(
            json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
        )
        if thumb:
            catalog = Path(temporary) / "service-package.cat"
            powershell(
                "$ErrorActionPreference='Stop'; New-FileCatalog -Path $env:ORIS_PACKAGE_STAGE -CatalogFilePath $env:ORIS_PACKAGE_CATALOG -CatalogVersion 2 | Out-Null",
                {
                    "ORIS_PACKAGE_STAGE": str(stage),
                    "ORIS_PACKAGE_CATALOG": str(catalog),
                },
            )
            subprocess.run(
                [
                    "signtool.exe",
                    "sign",
                    "/fd",
                    "SHA256",
                    "/sha1",
                    thumb,
                    "/s",
                    "My",
                    "/tr",
                    args.timestamp_url,
                    "/td",
                    "SHA256",
                    str(catalog),
                ],
                env=environment,
                check=True,
                timeout=180,
            )
            shutil.move(catalog, stage / "service-package.cat")
        build_environment(root)
        # The trusted verifier remains the workspace build output, not a program
        # taken from the candidate package. It never starts the Service/collectors.
        verifier = root / "src-tauri/target/x86_64-pc-windows-msvc/release/oris.exe"
        if digest(verifier) != roles["oris.exe"]["sha256"]:
            raise RuntimeError(
                "Workspace verifier differs from the captured CLI build."
            )
        command = [
            str(verifier),
            "service",
            "package-check",
            "--package",
            str(stage.resolve()),
        ]
        if args.development:
            command.append("--allow-development-package")
        result = subprocess.run(
            command,
            env=environment,
            capture_output=True,
            encoding="utf-8",
            timeout=180,
            check=True,
        )
        inspection = json.loads(result.stdout)
        if (
            inspection.get("installed") is not False
            or inspection.get("workers_started") is not False
        ):
            raise RuntimeError("Unexpected verifier side effect contract.")
        # Windows rename does not replace an existing destination. Publish only
        # after native trust/metadata verification succeeds; preserve no stage.
        os.rename(stage, output)
    print(
        json.dumps(
            {
                "package": str(output),
                "installed": False,
                "workers_started": False,
                "native_runtime_accepted": False,
                "installation_contract": contract,
            },
            indent=2,
        )
    )


if __name__ == "__main__":
    main()
