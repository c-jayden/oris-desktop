#!/usr/bin/env python3
"""Build/verify a disposable app from real binaries; never install or launch UI."""

import importlib.util
import json
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import tempfile


def main():
    root = Path(__file__).resolve().parent.parent
    module = importlib.util.spec_from_file_location(
        "oris_packager", root / "scripts/package-service-mac.py"
    )
    package = importlib.util.module_from_spec(module)
    module.loader.exec_module(package)
    with tempfile.TemporaryDirectory(
        prefix="oris-package-fixture-", dir="/tmp"
    ) as directory:
        check_package(root, package, Path(directory).resolve())


def check_package(root, package, fixture):
    service = root / "src-tauri/target/debug/oris-service"
    cli = root / "src-tauri/target/debug/oris"
    client = root / "src-tauri/target/debug/bundle/macos/ORISClient.app"
    resources = root / "src-tauri/resources"
    output = fixture / "ORIS.app"
    probes = fixture / "relative-runtime-inputs"
    probes.mkdir()
    for binary in [service, cli]:
        copied = probes / binary.name
        shutil.copy2(binary, copied)
        for rpath in re.findall(
            r"cmd LC_RPATH\s+cmdsize \d+\s+path (.+) \(offset \d+\)",
            package.run("/usr/bin/otool", "-l", copied),
        ):
            if rpath.startswith("/") and not rpath.startswith("/usr/lib/"):
                package.run(
                    "/usr/bin/install_name_tool", "-delete_rpath", rpath, copied
                )
        remaining = re.findall(
            r"cmd LC_RPATH\s+cmdsize \d+\s+path (.+) \(offset \d+\)",
            package.run("/usr/bin/otool", "-l", copied),
        )
        assert not any(
            value.startswith("/") and not value.startswith("/usr/lib/")
            for value in remaining
        )
        package.run("/usr/bin/codesign", "--force", "--sign", "-", copied)

    def assemble(**options):
        values = dict(
            service=probes / service.name,
            cli=probes / cli.name,
            client=client,
            resources=resources,
            output=output,
            signing_identity="-",
            development=True,
        )
        values.update(options)
        return package.assemble(**values)

    def refused(action, phrase):
        try:
            action()
        except RuntimeError as error:
            assert phrase in str(error), str(error)
        else:
            raise AssertionError("Unsafe package was accepted")

    def inspect(path, development):
        words = [str(cli), "service", "package-check", "--package", str(path)]
        if development:
            words.append("--allow-development-package")
        return subprocess.run(words, capture_output=True, text=True, timeout=120)

    refused(lambda: assemble(service=cli), "required standalone")
    refused(lambda: assemble(development=False), "Production package requires")
    wrong = fixture / "OldClient.app"
    (wrong / "Contents").mkdir(parents=True)
    (wrong / "Contents/Info.plist").write_bytes(
        plistlib.dumps({"CFBundleIdentifier": "com.jaydenh.oris.release"})
    )
    refused(lambda: assemble(client=wrong), "dedicated")
    occupied = fixture / "Existing.app"
    occupied.mkdir()
    (occupied / "keep").write_text("fixture")
    refused(lambda: assemble(output=occupied), "already exists")
    assert (occupied / "keep").read_text() == "fixture"
    manifest = assemble()
    verified = inspect(output, True)
    assert verified.returncode == 0, verified.stderr
    assert json.loads(verified.stdout)["package"] == manifest
    production = inspect(output, False)
    assert production.returncode and "Development packages" in production.stderr
    old = inspect(client, True)
    assert old.returncode and "identifier" in old.stderr
    path = output / "Contents/Resources/service-package.json"
    original = path.read_bytes()
    changed = json.loads(original)
    changed["build_id"] = "tampered-fixture"
    path.write_text(json.dumps(changed))
    tampered = inspect(output, True)
    assert tampered.returncode and "signature" in tampered.stderr
    path.write_bytes(original)
    assert inspect(output, True).returncode == 0
    # Changing a flag and re-signing ad-hoc cannot manufacture a production
    # certificate chain. Development inspection remains explicit and separate.
    claimed = json.loads(original)
    claimed.update(development=False, build_id="claimed-release-fixture")
    path.write_text(json.dumps(claimed))

    def resign():
        package.run(
            "/usr/bin/codesign",
            "--force",
            "--sign",
            "-",
            "--entitlements",
            resources.parent / "native/Entitlements.plist",
            output,
        )

    resign()
    assert inspect(output, True).returncode == 0
    forged = inspect(output, False)
    assert forged.returncode and "signature" in forged.stderr
    path.write_bytes(original)
    resign()
    assert inspect(output, True).returncode == 0
    packaged_service = output / "Contents/MacOS/oris-service"
    role = json.loads(package.run(packaged_service, "--runtime-role"))
    assert role["role"] == "service" and role["desktop"] is False
    libraries = package.run("/usr/bin/otool", "-L", packaged_service)
    assert "WebKit" not in libraries
    report = {
        "checks": {
            "real_headless_roles_and_embedded_client_assembled": True,
            "native_runtime_dependency_closure_and_architectures_verified": True,
            "outer_and_nested_signatures_verify": True,
            "production_rejects_development_package": True,
            "adhoc_resigning_cannot_manufacture_production_certificate_chain": True,
            "changed_sealed_manifest_rejected": True,
            "client_or_legacy_executor_cannot_substitute_for_service": True,
            "existing_output_never_replaced": True,
            "packaged_service_runs_without_desktop_feature": True,
        },
        "limits": [
            "Ad-hoc development package only; no Developer ID signing/notarization or installed permissions accepted.",
            "Only --runtime-role and read-only package inspection executed. No GUI, collectors, business storage, login items or installed app changed.",
            "Installation, launchd cutover and compatible-app rollback remain separate.",
        ],
    }
    report["checks"]["headless_identity_probe_uses_only_bundled_native_runtime"] = True
    (root / "docs/service-refactor/verification/service-package.json").write_text(
        json.dumps(report, indent=2) + "\n"
    )
    print(json.dumps({"package": str(output), "verification": report}, indent=2))


if __name__ == "__main__":
    main()
