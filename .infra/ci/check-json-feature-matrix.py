#!/usr/bin/env python3
"""Test the root crate's serde_json feature combinations with its locked version."""

from __future__ import annotations

import json
import os
import subprocess
import tempfile
from pathlib import Path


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
        package
        for package_id, package in packages.items()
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


def cargo_target_dir(temp_root: Path) -> Path:
    configured = os.environ.get("CARGO_TARGET_DIR")
    return Path(configured) if configured else temp_root / "target"


def run_matrix(project_root: Path, target_dir: Path) -> None:
    manifest = project_root / "Cargo.toml"
    environment = dict(os.environ)
    environment["CARGO_TARGET_DIR"] = str(target_dir)

    version, source = resolved_serde_json(manifest, env=environment)
    require_crates_io_source(source)
    print(
        f"Locked serde_json {version}; source: {source or 'local path'}",
        flush=True,
    )

    for features in FEATURE_SETS:
        label = features or "(default)"
        print(f"serde_json {version}; features: {label}", flush=True)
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


def main() -> None:
    project_root = Path(__file__).resolve().parents[2]
    with tempfile.TemporaryDirectory(prefix="qubit-json-feature-matrix-") as temporary:
        run_matrix(project_root, cargo_target_dir(Path(temporary)))


if __name__ == "__main__":
    main()
