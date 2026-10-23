#!/usr/bin/env python3
"""Execute portable package-contract tests, never Windows trust/install behavior."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess
from build_policy import build_environment, target_directory, typecheck_fixture


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--output", required=True)
    args = parser.parse_args()
    root = Path(__file__).resolve().parent.parent
    environment = build_environment(root)
    output = Path(args.output)
    module = root / "src-tauri/src/platform/windows_package.rs"
    before = hashlib.sha256(module.read_bytes()).hexdigest()
    with typecheck_fixture("oris-win-package-model-", output) as fixture:
        (fixture / "src").mkdir()
        (fixture / "Cargo.toml").write_text(
            '[package]\nname="oris-windows-package-contract"\nversion="0.0.0"\nedition="2021"\n[dependencies]\nserde={version="1",features=["derive"]}\nserde_json="1"\nsha2="0.10"\nhex="0.4"\nlibc="0.2"\ntempfile="3"\n'
        )
        (fixture / "src/lib.rs").write_text(
            "pub mod platform { #[path="
            + json.dumps(str(root / "src-tauri/src/platform/windows_package.rs"))
            + "] pub mod windows_package; }\n"
        )
        with (fixture / "typecheck.log").open("w") as log:
            result = subprocess.run(
                [
                    "cargo",
                    "test",
                    "--manifest-path",
                    str(fixture / "Cargo.toml"),
                    "--target-dir",
                    str(target_directory(root)),
                    "-j",
                    "1",
                    "--",
                    "--test-threads=1",
                ],
                env=environment,
                stdout=log,
                stderr=subprocess.STDOUT,
            )
        if result.returncode:
            raise RuntimeError(
                "Portable contract test failed; inspect "
                + str(output.with_suffix(".log"))
            )
        if hashlib.sha256(module.read_bytes()).hexdigest() != before:
            raise RuntimeError(
                "Package contract source changed during testing; rerun against a stable snapshot."
            )
        report = {
            "source_sha256": before,
            "checks": {
                "portable_inventory_roles_paths_tamper_and_preview_tests_pass": True
            },
            "scope": "Actual package contract module; certificate/identity readers are explicitly injected test simulations. No Windows trust, MSIX API, SDK, native process or installation is accepted.",
        }
        output.write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
