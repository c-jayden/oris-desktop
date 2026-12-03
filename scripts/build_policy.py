"""Bounded build resources for this workspace; never cleans source/user data."""

from contextlib import contextmanager
import os
from pathlib import Path
import shutil
import tempfile

MINIMUM_FREE_BYTES = 12 * 1024**3
LOW_DISK_THRESHOLD_BYTES = 20 * 1024**3
BUILD_ENVIRONMENT_KEYS = (
    "CARGO_BUILD_JOBS",
    "CARGO_INCREMENTAL",
    "CARGO_PROFILE_DEV_DEBUG",
    "CARGO_PROFILE_TEST_DEBUG",
    "CARGO_TARGET_DIR",
    "RUST_TEST_THREADS",
)


def _bounded_jobs(free_bytes):
    cpus = os.cpu_count() or 4
    explicit_low_disk = os.environ.get("ORIS_LOW_DISK") == "1"
    low_disk = explicit_low_disk or free_bytes < LOW_DISK_THRESHOLD_BYTES
    max_jobs = min(max(cpus, 1), 8)
    if explicit_low_disk:
        default_jobs = 1
    elif low_disk:
        default_jobs = min(2, max_jobs)
    else:
        default_jobs = min(max(cpus - 2, 2), 6)
    requested = os.environ.get("ORIS_BUILD_JOBS")
    if requested is not None:
        try:
            parsed = int(requested)
            if parsed >= 1:
                return min(parsed, max_jobs), low_disk
        except ValueError:
            pass
    return min(default_jobs, max_jobs), low_disk


def build_environment(root):
    root = Path(root).resolve()
    free = shutil.disk_usage(root).free
    if free < MINIMUM_FREE_BYTES:
        raise RuntimeError(
            f"Build refused: {free / 1024**3:.1f} GiB free; at least 12 GiB is required. Clean regenerable caches before retrying."
        )
    jobs, low_disk = _bounded_jobs(free)
    debug_setting = "0" if low_disk else "line-tables-only"
    test_threads = "1" if (low_disk or os.name == "nt") else str(min(jobs, 4))
    environment = os.environ.copy()
    environment.update(
        {
            "CARGO_BUILD_JOBS": str(jobs),
            "CARGO_INCREMENTAL": "0" if low_disk else "1",
            "CARGO_PROFILE_DEV_DEBUG": debug_setting,
            "CARGO_PROFILE_TEST_DEBUG": debug_setting,
            "CARGO_TARGET_DIR": str(root / "src-tauri/target"),
            "RUST_TEST_THREADS": test_threads,
        }
    )
    if (
        os.environ.get("ORIS_DISABLE_SCCACHE") != "1"
        and not environment.get("RUSTC_WRAPPER")
        and shutil.which("sccache")
    ):
        environment["RUSTC_WRAPPER"] = "sccache"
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
    payload = {key: environment[key] for key in BUILD_ENVIRONMENT_KEYS}
    if environment.get("RUSTC_WRAPPER"):
        payload["RUSTC_WRAPPER"] = environment["RUSTC_WRAPPER"]
    print(json.dumps(payload))
