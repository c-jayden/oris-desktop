#!/usr/bin/env python3
# Optional local OpenCV build for machines without a working system installation.
"""Build a project-local, pinned OpenCV without modifying Homebrew.

Run explicitly before the first application build. Requires Xcode command-line
tools, CMake, and Python 3. The script downloads source, verifies its SHA-256,
builds CPU-only shared libraries and bundles their complete runtime closure.
It never starts the application or accesses camera/notification data.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tarfile
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
VERSION = "4.12.0"
COMMIT = "49486f61fb25722cbcf586b7f4320921d46fb38e"
ARCHIVE_URL = f"https://github.com/opencv/opencv/archive/refs/tags/{VERSION}.tar.gz"
ARCHIVE_SHA256 = "44c106d5bb47efec04e531fd93008b3fcd1d27138985c5baf4eafac0e1ec9e9d"


def run(*arguments: str) -> None:
    subprocess.run(arguments, check=True)


def prepare(architecture: str, minimum_macos: str, jobs: int) -> None:
    if platform.system() != "Darwin":
        raise SystemExit("The ORIS macOS native layer must be prepared on macOS.")
    for tool in ["cmake", "xcrun", "codesign", "otool", "lipo"]:
        if shutil.which(tool) is None:
            raise SystemExit(
                f"Required build tool is missing: {tool}. Install it before running native:prepare."
            )
    cache = ROOT / ".native-build"
    cache.mkdir(exist_ok=True)
    archive = cache / f"opencv-{VERSION}.tar.gz"
    if (
        not archive.is_file()
        or hashlib.sha256(archive.read_bytes()).hexdigest() != ARCHIVE_SHA256
    ):
        partial = archive.with_suffix(".download")
        request = urllib.request.Request(
            ARCHIVE_URL, headers={"User-Agent": "ORIS-native-prepare/1"}
        )
        with (
            urllib.request.urlopen(request, timeout=90) as response,
            partial.open("wb") as target,
        ):
            shutil.copyfileobj(response, target)
        # Check the downloaded source before unpacking or compiling it.
        actual = hashlib.sha256(partial.read_bytes()).hexdigest()
        if actual != ARCHIVE_SHA256:
            partial.unlink(missing_ok=True)
            raise SystemExit(
                f"OpenCV source checksum mismatch: expected {ARCHIVE_SHA256}, received {actual}"
            )
        partial.replace(archive)
    # Unpack only a verified archive and reject entries that could escape the cache folder.
    source = cache / f"opencv-{VERSION}"
    if not (source / "CMakeLists.txt").is_file():
        with tarfile.open(archive, "r:gz") as content:
            for member in content.getmembers():
                member_path = Path(member.name)
                if (
                    member_path.is_absolute()
                    or ".." in member_path.parts
                    or member.issym()
                    or member.islnk()
                ):
                    raise SystemExit(
                        f"Unsafe entry in verified source archive: {member.name}"
                    )
            content.extractall(cache)
    target_name = f"opencv-{VERSION}-{architecture}-macos{minimum_macos}"
    build = cache / (target_name + "-build")
    install = cache / (target_name + "-install")
    sdk = subprocess.check_output(
        ["xcrun", "--sdk", "macosx", "--show-sdk-path"], text=True
    ).strip()
    # Build only the CPU modules used here and avoid linking to unrelated Homebrew libraries.
    options = {
        "CMAKE_BUILD_TYPE": "Release",
        "CMAKE_INSTALL_PREFIX": str(install),
        "CMAKE_OSX_ARCHITECTURES": architecture,
        "CMAKE_OSX_DEPLOYMENT_TARGET": minimum_macos,
        "CMAKE_OSX_SYSROOT": sdk,
        "CMAKE_INSTALL_NAME_DIR": "@rpath",
        "CMAKE_INSTALL_RPATH": "@loader_path",
        "CMAKE_SHARED_LINKER_FLAGS": "-Wl,-headerpad_max_install_names",
        "CMAKE_C_COMPILER": "/usr/bin/clang",
        "CMAKE_CXX_COMPILER": "/usr/bin/clang++",
        "CMAKE_IGNORE_PREFIX_PATH": "/opt/homebrew;/usr/local",
        "CMAKE_PREFIX_PATH": "",
        "CMAKE_FIND_USE_PACKAGE_REGISTRY": "OFF",
        "CMAKE_FIND_USE_SYSTEM_PACKAGE_REGISTRY": "OFF",
        "BUILD_LIST": "core,imgproc,dnn,objdetect",
        "BUILD_SHARED_LIBS": "ON",
        "BUILD_PROTOBUF": "ON",
        "WITH_PROTOBUF": "ON",
        "PROTOBUF_UPDATE_FILES": "OFF",
        "BUILD_ZLIB": "ON",
        "WITH_FLATBUFFERS": "OFF",
        "WITH_CAROTENE": "OFF",
        "OPENCV_GENERATE_PKGCONFIG": "ON",
        "OPENCV_ENABLE_NONFREE": "OFF",
        "BUILD_TESTS": "OFF",
        "BUILD_PERF_TESTS": "OFF",
        "BUILD_EXAMPLES": "OFF",
        "BUILD_DOCS": "OFF",
        "BUILD_JAVA": "OFF",
        "BUILD_opencv_apps": "OFF",
        "BUILD_opencv_python2": "OFF",
        "BUILD_opencv_python3": "OFF",
        "BUILD_opencv_world": "OFF",
        "WITH_OPENVINO": "OFF",
        "WITH_INF_ENGINE": "OFF",
        "WITH_NGRAPH": "OFF",
        "WITH_OPENCL": "OFF",
        "WITH_OPENCLAMDBLAS": "OFF",
        "WITH_OPENCLAMDFFT": "OFF",
        "WITH_LAPACK": "OFF",
        "WITH_EIGEN": "OFF",
        "WITH_TBB": "OFF",
        "WITH_OPENMP": "OFF",
        "WITH_IPP": "OFF",
        "WITH_ITT": "OFF",
        "WITH_VULKAN": "OFF",
        "WITH_CUDA": "OFF",
        "WITH_FFMPEG": "OFF",
        "WITH_GSTREAMER": "OFF",
        "WITH_AVFOUNDATION": "OFF",
        "WITH_JPEG": "OFF",
        "WITH_PNG": "OFF",
        "WITH_TIFF": "OFF",
        "WITH_WEBP": "OFF",
        "WITH_OPENEXR": "OFF",
        "WITH_OPENJPEG": "OFF",
        "WITH_JASPER": "OFF",
        "WITH_AVIF": "OFF",
        "WITH_QUIRC": "OFF",
        "WITH_OBSENSOR": "OFF",
        "WITH_1394": "OFF",
        "WITH_VTK": "OFF",
        "WITH_ADE": "OFF",
        "OPENCV_DNN_OPENCL": "OFF",
        "OPENCV_DNN_CUDA": "OFF",
        "OPENCV_DNN_TFLITE": "OFF",
        "OPENCV_DOWNLOAD_PATH": str(cache / "downloads"),
    }
    generator = "Ninja" if shutil.which("ninja") else "Unix Makefiles"
    run(
        "cmake",
        "-S",
        str(source),
        "-B",
        str(build),
        "-G",
        generator,
        *[f"-D{key}={value}" for key, value in options.items()],
    )
    run("cmake", "--build", str(build), "--config", "Release", "--parallel", str(jobs))
    run("cmake", "--install", str(build), "--config", "Release")
    license_root = install / "share/licenses/opencv"
    license_root.mkdir(parents=True, exist_ok=True)
    for directory in [source, source / "3rdparty/protobuf", source / "3rdparty/zlib"]:
        if directory.is_dir():
            for item in directory.iterdir():
                if item.is_file() and item.name.upper().startswith(
                    ("LICENSE", "COPYING", "COPYRIGHT", "NOTICE")
                ):
                    label = "opencv" if directory == source else directory.name
                    shutil.copy2(item, license_root / f"{label}-{item.name}")
    for filename in ["README", "zlib.h"]:
        item = source / "3rdparty/zlib" / filename
        if item.is_file():
            shutil.copy2(item, license_root / f"zlib-{filename}")
    # Publish the prefix only after successful build, install, and closure checks.
    run(
        "python3",
        str(ROOT / "scripts/bundle-native.py"),
        "--libdir",
        str(install / "lib"),
        "--architecture",
        architecture,
        "--minimum-macos",
        minimum_macos,
    )
    manifest = {
        "opencv_version": VERSION,
        "opencv_commit": COMMIT,
        "source_sha256": ARCHIVE_SHA256,
        "architecture": architecture,
        "minimum_macos": minimum_macos,
        "prefix": str(install),
        "cmake_options": options,
    }
    (cache / f"opencv-{architecture}.json").write_text(
        json.dumps(manifest, indent=2) + "\n"
    )
    (cache / f"opencv-{architecture}.prefix").write_text(str(install) + "\n")
    print(
        f"Prepared OpenCV {VERSION} for {architecture}, macOS {minimum_macos}+: {install}"
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--architecture", choices=["arm64", "x86_64"], default=platform.machine()
    )
    parser.add_argument(
        "--minimum-macos", default=os.environ.get("MACOSX_DEPLOYMENT_TARGET", "26.0")
    )
    parser.add_argument("--jobs", type=int, default=min(os.cpu_count() or 2, 8))
    arguments = parser.parse_args()
    if arguments.jobs < 1:
        parser.error("--jobs must be positive")
    prepare(arguments.architecture, arguments.minimum_macos, arguments.jobs)
