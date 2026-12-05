#!/usr/bin/env python3
"""Test the root crate against selected serde_json versions and feature sets."""

from __future__ import annotations

import argparse
from contextlib import contextmanager
import hashlib
import json
import os
import signal
import subprocess
import tempfile
import time
from pathlib import Path
from typing import Callable, Iterator

if os.name == "nt":
    import msvcrt
else:
    import fcntl


BASELINE_SERDE_JSON = "1.0.135"
SERDE_JSON_REGISTRY_SOURCE = "registry+https://github.com/rust-lang/crates.io-index"
FEATURE_SETS = (
    "",
    "jcs",
    "serde_json/arbitrary_precision",
    "serde_json/preserve_order",
    "serde_json/arbitrary_precision,serde_json/preserve_order",
    "jcs,serde_json/arbitrary_precision",
    "jcs,serde_json/preserve_order",
    "jcs,serde_json/arbitrary_precision,serde_json/preserve_order",
)


def run(command: list[str], *, env: dict[str, str]) -> subprocess.CompletedProcess[str]:
    print("$ " + " ".join(command), flush=True)
    try:
        return subprocess.run(command, check=True, text=True, env=env)
    except subprocess.CalledProcessError:
        print("Failed command: " + " ".join(command), flush=True)
        raise


def resolved_serde_json(manifest: Path, *, env: dict[str, str]) -> tuple[str, str | None]:
    command = [
        "cargo",
        "metadata",
        "--locked",
        "--format-version",
        "1",
        "--manifest-path",
        str(manifest),
    ]
    print("$ " + " ".join(command), flush=True)
    result = subprocess.run(command, check=True, capture_output=True, text=True, env=env)
    metadata = json.loads(result.stdout)
    resolve = metadata.get("resolve")
    root_id = None if resolve is None else resolve.get("root")
    if root_id is None:
        raise RuntimeError("cargo metadata did not return the root package")

    packages = {package["id"]: package for package in metadata["packages"]}
    root_package = packages.get(root_id)
    if root_package is None or root_package["name"] != "qubit-json":
        name = None if root_package is None else root_package["name"]
        raise RuntimeError(f"expected root package qubit-json, found {name!r}")

    nodes = {node["id"]: node for node in resolve["nodes"]}
    reachable = set()
    pending = [root_id]
    while pending:
        package_id = pending.pop()
        if package_id in reachable:
            continue
        reachable.add(package_id)
        node = nodes.get(package_id)
        if node is not None:
            pending.extend(dependency["pkg"] for dependency in node["deps"])

    serde_json = [
        package for package_id, package in packages.items()
        if package_id in reachable and package["name"] == "serde_json"
    ]
    if len(serde_json) != 1:
        versions = sorted(package["version"] for package in serde_json)
        raise RuntimeError(f"expected exactly one reachable serde_json version, found {versions!r}")
    return serde_json[0]["version"], serde_json[0].get("source")


def require_crates_io_source(source: str | None) -> None:
    if source != SERDE_JSON_REGISTRY_SOURCE:
        raise RuntimeError(
            f"serde_json must resolve from crates.io, found {source or 'local path'}; "
            "refusing to label an overridden package as a registry version"
        )


@contextmanager
def project_lock(project_root: Path) -> Iterator[None]:
    """Serialize matrix runs that update the same checked-out Cargo.lock."""
    project_root = project_root.resolve()
    lock_name = hashlib.sha256(os.fsencode(project_root)).hexdigest()
    lock_path = Path(tempfile.gettempdir()) / f"qubit-json-feature-matrix-{lock_name}.lock"
    with lock_path.open("a+b") as lock_file:
        if os.name == "nt":
            lock_file.seek(0)
            if lock_file.read(1) == b"":
                lock_file.write(b"\0")
                lock_file.flush()
            lock_file.seek(0)
            while True:
                try:
                    msvcrt.locking(lock_file.fileno(), msvcrt.LK_LOCK, 1)
                    break
                except OSError:
                    time.sleep(0.05)
        else:
            fcntl.flock(lock_file.fileno(), fcntl.LOCK_EX)
        try:
            yield
        finally:
            if os.name == "nt":
                lock_file.seek(0)
                msvcrt.locking(lock_file.fileno(), msvcrt.LK_UNLCK, 1)
            else:
                fcntl.flock(lock_file.fileno(), fcntl.LOCK_UN)


@contextmanager
def restore_lockfile(project_root: Path, temp_root: Path) -> Iterator[Callable[[], None]]:
    """Restore Cargo.lock unless it changed after the matrix's final update."""
    project_root = project_root.resolve()
    temp_root = temp_root.resolve()
    if temp_root.is_relative_to(project_root):
        raise ValueError("matrix backup directory must be outside the project source tree")

    lockfile = project_root / "Cargo.lock"
    backup = temp_root / "Cargo.lock.backup"
    original = lockfile.read_bytes()
    original_mode = lockfile.stat().st_mode
    backup.write_bytes(original)
    expected = original

    def record_expected() -> None:
        nonlocal expected
        expected = lockfile.read_bytes()

    try:
        yield record_expected
    finally:
        current = lockfile.read_bytes()
        if current != expected:
            raise RuntimeError(
                "Cargo.lock changed outside the feature matrix; preserving the concurrent edit"
            )
        lockfile.write_bytes(backup.read_bytes())
        os.chmod(lockfile, original_mode)


@contextmanager
def restore_lockfile_on_termination() -> Iterator[None]:
    """Turn termination signals into exceptions so lockfile cleanup can run."""
    previous = {signum: signal.getsignal(signum) for signum in (signal.SIGINT, signal.SIGTERM)}

    def terminate(signum: int, _frame: object) -> None:
        raise InterruptedError(f"feature matrix interrupted by signal {signum}")

    try:
        for signum in previous:
            signal.signal(signum, terminate)
        yield
    finally:
        for signum, handler in previous.items():
            signal.signal(signum, handler)


@contextmanager
def defer_termination_during_update() -> Iterator[Callable[[], int | None]]:
    """Defer termination until a completed Cargo update can be recorded."""
    previous = {signum: signal.getsignal(signum) for signum in (signal.SIGINT, signal.SIGTERM)}
    received: int | None = None

    def defer(signum: int, _frame: object) -> None:
        nonlocal received
        if received is None:
            received = signum

    try:
        for signum in previous:
            signal.signal(signum, defer)
        yield lambda: received
    finally:
        for signum, handler in previous.items():
            signal.signal(signum, handler)


def run_case(
    case: str,
    project_root: Path,
    temp_root: Path,
    target_dir: Path | None = None,
) -> None:
    if target_dir is None:
        target_dir = cargo_target_dir(temp_root)

    manifest = project_root / "Cargo.toml"
    with project_lock(project_root), restore_lockfile(project_root, temp_root) as record_expected:
        environment = dict(os.environ)
        environment["CARGO_TARGET_DIR"] = str(target_dir)

        original_version, original_source = resolved_serde_json(manifest, env=environment)
        require_crates_io_source(original_source)
        print(
            f"Case {case}: starting serde_json {original_version}; "
            f"source: {original_source or 'local path'}",
            flush=True,
        )

        update = [
            "cargo",
            "update",
            "--manifest-path",
            str(manifest),
            "-p",
            "serde_json",
        ]
        if case == "minimum":
            update.extend(("--precise", BASELINE_SERDE_JSON))
        with defer_termination_during_update() as pending_signal:
            run(update, env=environment)
            record_expected()
            signum = pending_signal()
        if signum is not None:
            raise InterruptedError(f"feature matrix interrupted by signal {signum}")

        resolved_version, resolved_source = resolved_serde_json(manifest, env=environment)
        if resolved_source != original_source:
            raise RuntimeError(
                f"case {case} changed serde_json source from {original_source!r} "
                f"to {resolved_source!r}; refusing to test a different dependency source"
            )
        require_crates_io_source(resolved_source)
        if case == "minimum" and resolved_version != BASELINE_SERDE_JSON:
            raise RuntimeError(
                f"baseline case resolved serde_json {resolved_version}, "
                f"expected test baseline {BASELINE_SERDE_JSON}"
            )

        print(
            f"Case {case}: serde_json {resolved_version}; "
            f"meaning: {'test baseline' if case == 'minimum' else 'latest compatible'}",
            flush=True,
        )
        for features in FEATURE_SETS:
            label = features or "(default)"
            print(f"Case {case}; serde_json {resolved_version}; features: {label}", flush=True)
            command = [
                "cargo",
                "test",
                "--locked",
                "--manifest-path",
                str(manifest),
                "--lib",
                "--test",
                "tests",
            ]
            if features:
                command.extend(("--features", features))
            run(command, env=environment)


def cargo_target_dir(temp_root: Path) -> Path:
    configured = os.environ.get("CARGO_TARGET_DIR")
    return Path(configured) if configured else temp_root / "target"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--case", choices=("minimum", "latest", "all"), default="all")
    arguments = parser.parse_args()

    project_root = Path(__file__).resolve().parents[2]
    cases = ("minimum", "latest") if arguments.case == "all" else (arguments.case,)
    with tempfile.TemporaryDirectory(prefix="qubit-json-feature-matrix-") as temporary:
        temp_root = Path(temporary)
        target_dir = cargo_target_dir(temp_root)
        with restore_lockfile_on_termination():
            for case in cases:
                run_case(case, project_root, temp_root, target_dir)


if __name__ == "__main__":
    main()
