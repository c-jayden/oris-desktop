#!/usr/bin/env python3
# Check native libraries and copy the needed files into the app bundle.
"""Vendor OpenCV's complete Mach-O dependency closure for a relocatable app.

This is a build step. It never starts ORIS, opens a camera, or reads user data.
Homebrew is a development input only; distributable libraries are rewritten to
@loader_path dependencies and signed after all Mach-O changes.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
MODELS = {
    "face_detection_yunet_2023mar.onnx": "8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4",
    "face_recognition_sface_2021dec.onnx": "0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79",
}


def run(*args: str) -> str:
    return subprocess.check_output(args, text=True).strip()


def dependencies(path: Path) -> list[str]:
    return [
        line.strip().split(" (compatibility", 1)[0]
        for line in run("otool", "-L", str(path)).splitlines()[1:]
    ]


def identifier(path: Path) -> str:
    lines = run("otool", "-D", str(path)).splitlines()
    return lines[1].strip() if len(lines) > 1 else str(path)


def system_library(path: str) -> bool:
    return path.startswith(("/usr/lib/", "/System/Library/"))


def raw_rpaths(path: Path) -> list[str]:
    commands = run("otool", "-l", str(path))
    return re.findall(r"cmd LC_RPATH\n\s+cmdsize \d+\n\s+path (.+?) \(offset", commands)


def rpaths(path: Path) -> list[Path]:
    return [
        Path(value.replace("@loader_path", str(path.parent)))
        for value in raw_rpaths(path)
    ]


# Find the real file behind a library path used by the macOS loader.
def resolve_dependency(value: str, parent: Path, libdir: Path) -> Path:
    if value.startswith("@loader_path/"):
        return (parent.parent / value.removeprefix("@loader_path/")).resolve(
            strict=True
        )
    if value.startswith("@rpath/"):
        suffix = value.removeprefix("@rpath/")
        for root in [parent.parent, libdir, *rpaths(parent)]:
            candidate = root / suffix
            if candidate.is_file():
                return candidate.resolve()
        raise RuntimeError(f"Cannot resolve {value} required by {parent}")
    if value.startswith("@"):
        raise RuntimeError(f"Unsupported runtime path {value} in {parent}")
    try:
        return Path(value).resolve(strict=True)
    except FileNotFoundError as error:
        raise RuntimeError(
            f"OpenCV's installed dependency is missing: {value} (required by {parent}). "
            "Run pnpm native:prepare for a project-local OpenCV build, or select a compatible ORIS_OPENCV_PREFIX. "
            "Do not rename a newer library to the missing ABI version."
        ) from error


def license_files(prefix: Path) -> list[Path]:
    def license_name(path: Path) -> bool:
        return path.name.upper().startswith(
            ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE")
        )

    files = [item for item in prefix.iterdir() if item.is_file() and license_name(item)]
    license_directory = prefix / "share/licenses"
    if license_directory.exists():
        files += [item for item in license_directory.rglob("*") if item.is_file()]
    documentation = prefix / "share/doc"
    if documentation.exists():
        files += [
            item
            for item in documentation.rglob("*")
            if item.is_file() and license_name(item)
        ]
    return files


def compute_cache_key(
    libdir: Path,
    architecture: str,
    min_os: str,
    seeds: list[Path],
) -> str | None:
    model_records = []
    for filename, expected in sorted(MODELS.items()):
        model = ROOT / "src-tauri/resources/models" / filename
        if not model.is_file():
            return None
        st = model.stat()
        model_records.append([filename, expected, st.st_size, st.st_mtime_ns])
    seed_records = []
    for seed in seeds:
        if not seed.exists():
            return None
        resolved = seed.resolve()
        if not resolved.is_file():
            return None
        st = resolved.stat()
        seed_records.append([seed.name, str(resolved), st.st_size, st.st_mtime_ns])
    payload = {
        "version": 1,
        "script_sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
        "libdir": str(libdir.resolve()),
        "architecture": architecture,
        "min_os": min_os,
        "signing_identity": os.environ.get("APPLE_SIGNING_IDENTITY", "-"),
        "models": model_records,
        "seeds": seed_records,
    }
    return hashlib.sha256(
        json.dumps(payload, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()


def is_bundle_cached(output: Path, cache_key: str, seeds: list[Path]) -> bool:
    manifest_path = output / "manifest.json"
    if not manifest_path.is_file() or not (output / "licenses").is_dir():
        return False
    try:
        existing = json.loads(manifest_path.read_text())
    except (OSError, json.JSONDecodeError):
        return False
    if existing.get("cache_key") != cache_key:
        return False
    libraries = existing.get("libraries")
    if not isinstance(libraries, list) or not libraries:
        return False
    for entry in libraries:
        name = entry.get("name") if isinstance(entry, dict) else None
        if not name or not (output / name).is_file():
            return False
    for seed in seeds:
        if not (output / seed.name).exists():
            return False
    return True


# Validate model files and follow every required non-system library before copying anything.
def bundle(
    libdir: Path,
    output: Path,
    architecture: str,
    min_os: str,
    check_only: bool = False,
    force: bool = False,
) -> None:
    seeds = [
        libdir / f"libopencv_{name}.dylib"
        for name in ("core", "imgproc", "dnn", "objdetect")
    ]
    cache_key = compute_cache_key(libdir, architecture, min_os, seeds)
    if not force and cache_key and is_bundle_cached(output, cache_key, seeds):
        return
    for filename, expected in MODELS.items():
        model = ROOT / "src-tauri/resources/models" / filename
        if (
            not model.is_file()
            or hashlib.sha256(model.read_bytes()).hexdigest() != expected
        ):
            raise RuntimeError(f"Missing or modified official model: {model}")
    pending = [path.resolve(strict=True) for path in seeds]
    graph: dict[Path, list[tuple[str, Path]]] = {}
    names: dict[Path, str] = {}
    maximum_minimum = (0, 0)
    while pending:
        source = pending.pop()
        if source in graph:
            continue
        arches = run("lipo", "-archs", str(source)).split()
        if architecture not in arches:
            raise RuntimeError(
                f"{source.name} does not contain {architecture}; install/build matching OpenCV"
            )
        commands = run("otool", "-l", str(source))
        versions = re.findall(r"\bminos (\d+(?:\.\d+){0,2})", commands)
        versions += re.findall(
            r"cmd LC_VERSION_MIN_MACOSX\n\s+cmdsize \d+\n\s+version (\d+(?:\.\d+){0,2})",
            commands,
        )
        for version in versions:
            parts = tuple(int(part) for part in version.split("."))
            maximum_minimum = max(maximum_minimum, (parts + (0, 0, 0))[:3])
        own_id = identifier(source)
        name = Path(own_id).name
        if name in names.values():
            raise RuntimeError(f"Two libraries have the same runtime name: {name}")
        names[source] = name
        edges = []
        for value in dependencies(source):
            if value == own_id or system_library(value):
                continue
            target = resolve_dependency(value, source, libdir)
            if target == source:
                continue
            edges.append((value, target))
            pending.append(target)
        graph[source] = edges
    requested = (tuple(int(part) for part in min_os.split(".")) + (0, 0, 0))[:3]
    if maximum_minimum > requested:
        raise RuntimeError(
            f"Bundled native libraries require macOS {'.'.join(map(str, maximum_minimum))}; deployment target is {min_os}"
        )
    # This mode ends before file copies, path changes, or signing.
    if check_only:
        return

    output.parent.mkdir(parents=True, exist_ok=True)
    # Work outside the source tree. Signing creates temporary files, and the
    # development watcher must not treat those files as source changes.
    with tempfile.TemporaryDirectory(prefix="oris-native-") as temporary:
        stage = Path(temporary)
        manifest = {
            "cache_key": cache_key,
            "architecture": architecture,
            "minimum_macos": ".".join(map(str, maximum_minimum)),
            "libraries": [],
        }
        license_prefixes: set[Path] = set()
        # Copy into a temporary folder first, so a failed build does not publish partial files.
        for source, edges in graph.items():
            target = stage / names[source]
            shutil.copy2(source, target)
            target.chmod(0o755)
            subprocess.run(
                ["codesign", "--remove-signature", str(target)],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                check=False,
            )
            subprocess.run(
                ["install_name_tool", "-id", "@rpath/" + target.name, str(target)],
                check=True,
            )
            for old, dependency in edges:
                subprocess.run(
                    [
                        "install_name_tool",
                        "-change",
                        old,
                        "@loader_path/" + names[dependency],
                        str(target),
                    ],
                    check=True,
                )
            # Absolute Homebrew rpaths are unnecessary after dependency rewriting.
            for old in raw_rpaths(source):
                if old.startswith(("/opt/homebrew/", "/usr/local/")):
                    subprocess.run(
                        ["install_name_tool", "-delete_rpath", old, str(target)],
                        check=True,
                    )
            for dep in dependencies(target):
                if not (
                    system_library(dep) or dep.startswith(("@loader_path/", "@rpath/"))
                ):
                    raise RuntimeError(
                        f"External dependency remains: {target.name} -> {dep}"
                    )
            identity = os.environ.get("APPLE_SIGNING_IDENTITY", "-")
            signing = ["codesign", "--force", "--sign", identity]
            if identity != "-":
                signing += ["--timestamp", "--options", "runtime"]
            subprocess.run([*signing, str(target)], check=True)
            manifest["libraries"].append(
                {
                    "name": target.name,
                    "source": str(source),
                    "sha256": hashlib.sha256(target.read_bytes()).hexdigest(),
                }
            )
            parts = source.parts
            if "Cellar" in parts:
                index = parts.index("Cellar")
                license_prefixes.add(Path(*parts[: index + 3]))
            else:
                # Project-local OpenCV installs keep licenses alongside lib/.
                license_prefixes.add(source.parent.parent)
        for seed in seeds:
            (stage / seed.name).symlink_to(names[seed.resolve()])
        license_root = stage / "licenses"
        license_root.mkdir()
        for prefix in sorted(license_prefixes):
            package = prefix.parent.name if "Cellar" in prefix.parts else "opencv"
            files = license_files(prefix)
            if not files:
                raise RuntimeError(
                    f"No redistribution license found for {package}: {prefix}"
                )
            destination = license_root / package
            destination.mkdir(exist_ok=True)
            for item in files:
                relative = str(item.relative_to(prefix)).replace("/", "__")
                shutil.copy2(item, destination / relative)
        (stage / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
        output.mkdir(parents=True, exist_ok=True)
        # Replace only generated native files. No application or user data lives here.
        for old in output.iterdir():
            if old.is_symlink() or old.is_file():
                old.unlink()
            elif old.name == "licenses":
                shutil.rmtree(old)
        for item in stage.iterdir():
            shutil.move(str(item), str(output / item.name))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--libdir", type=Path, required=True)
    parser.add_argument(
        "--output", type=Path, default=ROOT / "src-tauri/resources/native"
    )
    parser.add_argument("--architecture", choices=["arm64", "x86_64"], required=True)
    parser.add_argument("--minimum-macos", default="26.0")
    parser.add_argument(
        "--check-only",
        action="store_true",
        help="Inspect dependency closure without copying, patching, or signing libraries",
    )
    parser.add_argument(
        "--force",
        action="store_true",
        help="Rebuild and re-sign native bundle even when cached manifest matches",
    )
    args = parser.parse_args()
    bundle(
        args.libdir,
        args.output,
        args.architecture,
        args.minimum_macos,
        args.check_only,
        args.force,
    )
