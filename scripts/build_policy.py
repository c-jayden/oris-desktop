"""Bounded build resources for this workspace; never cleans source/user data."""

from contextlib import contextmanager
import os
from pathlib import Path
import shutil
import tempfile

MINIMUM_FREE_BYTES = 12 * 1024**3
BUILD_ENVIRONMENT_KEYS = (
    "CARGO_BUILD_JOBS",
    "CARGO_INCREMENTAL",
    "CARGO_PROFILE_DEV_DEBUG",
    "CARGO_PROFILE_TEST_DEBUG",
    "CARGO_TARGET_DIR",
    "RUST_TEST_THREADS",
)


def build_environment(root):
    root = Path(root).resolve()
    free = shutil.disk_usage(root).free
    if free < MINIMUM_FREE_BYTES:
        raise RuntimeError(
            f"Build refused: {free / 1024**3:.1f} GiB free; at least 12 GiB is required. Clean regenerable caches before retrying."
        )
    environment = os.environ.copy()
    environment.update(
        {
            "CARGO_BUILD_JOBS": "1",
            "CARGO_INCREMENTAL": "0",
            "CARGO_PROFILE_DEV_DEBUG": "0",
            "CARGO_PROFILE_TEST_DEBUG": "0",
            "CARGO_TARGET_DIR": str(root / "src-tauri/target"),
            "RUST_TEST_THREADS": "1",
        }
    )
    return environment


def target_directory(root, requested=None):
    target = (Path(root) / "src-tauri/target").resolve()
    if requested is not None and Path(requested).resolve() != target:
        raise RuntimeError(
            "Independent temporary Cargo target directories are disabled; reuse this workspace src-tauri/target."
        )
    return target


@contextmanager
def typecheck_fixture(prefix, output):
    output = Path(output).resolve()
    diagnostic = output.with_suffix(".log")
    with tempfile.TemporaryDirectory(prefix=prefix) as directory:
        fixture = Path(directory)
        try:
            yield fixture
        finally:
            log = fixture / "typecheck.log"
            if log.is_file():
                # Keep bounded diagnostics, never copied target trees or fixtures.
                with log.open("rb") as stream:
                    size = log.stat().st_size
                    if size > 2 * 1024**2:
                        stream.seek(-2 * 1024**2, 2)
                    diagnostic.write_bytes(stream.read())


if __name__ == "__main__":
    import json
    import sys

    if len(sys.argv) != 1:
        raise SystemExit("Usage: python3 scripts/build_policy.py")
    try:
        environment = build_environment(Path(__file__).resolve().parent.parent)
    except RuntimeError as error:
        raise SystemExit(str(error))
    # Other entry points need only these public overrides, never inherited
    # provider credentials or the complete process environment.
    print(json.dumps({key: environment[key] for key in BUILD_ENVIRONMENT_KEYS}))
