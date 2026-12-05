#!/usr/bin/env python3
"""Assemble an already-built Service/CLI/client into the final macOS layout.

This is a build-time tool, not an installer. It never opens user data or replaces
an existing app. The CLI and Service require no Python on the installed machine.
"""

import argparse
import ctypes
import os
import json
from pathlib import Path
import plistlib
import shutil
import subprocess
import tempfile

HOST_ID = "com.jaydenh.oris.release"
CLIENT_ID = HOST_ID + ".client"


def run(*arguments):
    result = subprocess.run(
        [str(value) for value in arguments], capture_output=True, text=True, timeout=120
    )
    if result.returncode:
        raise RuntimeError(
            "Package validation/signing command failed: " + str(arguments[0])
        )
    return result.stdout


def identity(binary, role):
    value = json.loads(run(binary, "--runtime-role"))
    if (
        value.get("product") != "ORIS"
        or value.get("role") != role
        or value.get("contract") != 1
        or value.get("installation_contract") != 1
        or not value.get("standalone")
    ):
        raise RuntimeError("Input is not the required standalone ORIS " + role)
    if value.get("desktop") != (role == "client"):
        raise RuntimeError("Service/CLI must be built without the desktop feature")
    return value


def native_closure(binary, native, architectures):
    if set(run("/usr/bin/lipo", "-archs", binary).split()) != architectures:
        raise RuntimeError("Package contains mixed executable architectures")
    for line in run("/usr/bin/otool", "-L", binary).splitlines()[1:]:
        dependency = line.strip().split(" (", 1)[0]
        if dependency.startswith(("/System/Library/", "/usr/lib/")):
            continue
        if dependency.startswith("@loader_path/"):
            resolved = binary.parent / dependency[len("@loader_path/") :]
        elif dependency.startswith("@rpath/"):
            resolved = native / dependency[len("@rpath/") :]
        else:
            raise RuntimeError("Package depends on an external native runtime")
        if not resolved.is_file() or not resolved.resolve().is_relative_to(
            native.resolve()
        ):
            raise RuntimeError(
                "Package native dependency is missing or escapes its bundle"
            )


def assemble(
    service, cli, client, resources, output, signing_identity, development=False
):
    service, cli, client, resources, output = map(
        Path, [service, cli, client, resources, output]
    )
    if not all(
        path.is_absolute() for path in [service, cli, client, resources, output]
    ):
        raise RuntimeError("Package paths must be absolute")
    if output.exists() or output.is_symlink():
        raise RuntimeError("Package output already exists; it will not be replaced")
    if not output.parent.is_dir():
        raise RuntimeError("Package output parent is missing")
    document = plistlib.loads((client / "Contents/Info.plist").read_bytes())
    if document.get("CFBundleIdentifier") != CLIENT_ID:
        raise RuntimeError("Build the dedicated .release.client bundle first")
    if not development and signing_identity == "-":
        raise RuntimeError(
            "Production package requires an explicit release build and signing identity"
        )
    for relative in ["models", "native", "MODEL_LICENSES.md"]:
        if not (resources / relative).exists():
            raise RuntimeError("Native runtime/model resources are incomplete")
    staging = Path(tempfile.mkdtemp(prefix=".oris-package-", dir=str(output.parent)))
    app = staging / "ORIS.app"
    try:
        executable = app / "Contents/MacOS"
        payload = app / "Contents/Resources"
        helpers = app / "Contents/Helpers"
        executable.mkdir(parents=True)
        payload.mkdir()
        helpers.mkdir()
        shutil.copy2(service, executable / "oris-service")
        shutil.copy2(cli, executable / "oris")
        shutil.copytree(client, helpers / "ORISClient.app", symlinks=True)
        for relative in ["models", "native"]:
            shutil.copytree(resources / relative, payload / relative, symlinks=False)
        shutil.copy2(resources / "MODEL_LICENSES.md", payload / "MODEL_LICENSES.md")
        icon = resources.parent / "icons/icon.icns"
        if icon.is_file():
            shutil.copy2(icon, payload / "icon.icns")
        alert = resources.parent / "icons/tray-pending/72x72.png"
        if alert.is_file():
            shutil.copy2(alert, payload / "code-alert-mark.png")
        for relative in ["en.lproj", "zh-Hans.lproj"]:
            if (resources / relative).is_dir():
                shutil.copytree(resources / relative, payload / relative)
        # Release executables resolve native libraries relative to their bundle.
        # Probe only after staging that closure, never via a development rpath
        # or a DYLD override that could hide an incomplete distribution.
        versions = [
            identity(executable / "oris-service", "service"),
            identity(executable / "oris", "cli"),
            identity(
                helpers
                / "ORISClient.app/Contents/MacOS"
                / document["CFBundleExecutable"],
                "client",
            ),
        ]
        if versions[2].get("identifier") != CLIENT_ID or not versions[2].get(
            "frontend_embedded"
        ):
            raise RuntimeError(
                "Client must embed its production frontend under the dedicated identity"
            )
        if len({(item["build_id"], item["package_version"]) for item in versions}) != 1:
            raise RuntimeError("Mixed executable builds cannot be packaged together")
        if not development and versions[0]["build_id"] == "development":
            raise RuntimeError(
                "Production package requires an explicit release build and signing identity"
            )
        host = dict(document)
        host.update(
            CFBundleIdentifier=HOST_ID,
            CFBundleExecutable="oris-service",
            CFBundleName="ORIS",
            CFBundleDisplayName="ORIS",
            CFBundleIconFile="icon.icns",
            LSUIElement=True,
        )
        host.pop("LSEnvironment", None)
        (app / "Contents/Info.plist").write_bytes(plistlib.dumps(host))
        manifest = {
            "schema": 1,
            "layout": "user-session-service",
            "contract": 1,
            "installation_contract": 1,
            "identifier": HOST_ID,
            "client_identifier": CLIENT_ID,
            "build_id": versions[0]["build_id"],
            "version": versions[0]["package_version"],
            "development": development,
            "service": "Contents/MacOS/oris-service",
            "cli": "Contents/MacOS/oris",
            "client": "Contents/Helpers/ORISClient.app",
            "resources": "Contents/Resources",
            "supported_database_schemas": [1, 2, 3, 4, 5, 6],
        }
        (payload / "service-package.json").write_text(
            json.dumps(manifest, indent=2) + "\n"
        )
        architectures = set(
            run("/usr/bin/lipo", "-archs", executable / "oris-service").split()
        )
        client_payload = helpers / "ORISClient.app/Contents/Resources/native"
        native_closure(executable / "oris-service", payload / "native", architectures)
        native_closure(executable / "oris", payload / "native", architectures)
        native_closure(
            helpers / "ORISClient.app/Contents/MacOS" / document["CFBundleExecutable"],
            client_payload,
            architectures,
        )
        for directory in [payload / "native", client_payload]:
            for library in sorted(directory.glob("*.dylib")):
                native_closure(library, directory, architectures)
        # Sign inner code first. The outer signature seals the manifest and all
        # resources; do not put a circular hash of that signature in the manifest.
        signing = ["--force", "--sign", signing_identity]
        if not development:
            signing += ["--options", "runtime", "--timestamp"]
        for directory in [payload / "native", client_payload]:
            for library in sorted(directory.glob("*.dylib")):
                run("/usr/bin/codesign", *signing, library)
        run("/usr/bin/codesign", *signing, executable / "oris")
        run("/usr/bin/codesign", *signing, "--deep", helpers / "ORISClient.app")
        entitlements = resources.parent / "native/Entitlements.plist"
        if not entitlements.is_file():
            raise RuntimeError("Service entitlements are missing")
        run(
            "/usr/bin/codesign", *signing, "--deep", "--entitlements", entitlements, app
        )
        run("/usr/bin/codesign", "--verify", "--strict", "--deep", app)
        if not development:
            for signed, identifier in [
                (app, HOST_ID),
                (helpers / "ORISClient.app", CLIENT_ID),
            ]:
                run(
                    "/usr/bin/codesign",
                    "--verify",
                    "--strict",
                    "--deep",
                    "--test-requirement",
                    '=identifier "' + identifier + '" and anchor apple generic',
                    signed,
                )
        if output.exists():
            raise RuntimeError(
                "Package output appeared during build; it was not replaced"
            )
        libc = ctypes.CDLL(None, use_errno=True)
        rename = libc.renamex_np
        rename.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint]
        rename.restype = ctypes.c_int
        if rename(os.fsencode(app), os.fsencode(output), 0x00000004) != 0:
            raise RuntimeError(
                "Package output exists or could not be published exclusively"
            )
        return manifest
    finally:
        shutil.rmtree(staging, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser()
    for flag in ["service", "cli", "client-app", "resources", "output", "identity"]:
        parser.add_argument("--" + flag, required=True)
    parser.add_argument("--development", action="store_true")
    args = parser.parse_args()
    manifest = assemble(
        args.service,
        args.cli,
        args.client_app,
        args.resources,
        args.output,
        args.identity,
        args.development,
    )
    print(
        json.dumps(
            {"package": args.output, "manifest": manifest, "installed": False}, indent=2
        )
    )


if __name__ == "__main__":
    main()
