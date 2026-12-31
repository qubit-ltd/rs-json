#!/usr/bin/env python3
"""Test locked serde_json feature combinations and consumer compatibility."""

from __future__ import annotations

import argparse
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
FLOAT_ROUNDTRIP_CASES = (
    ("serde_json alone", "", False),
    ("qubit-json without default features", "compat", False),
    ("qubit-json with default features", "default-qubit", True),
    ("qubit-json without default features, external forwarding", "external-roundtrip", True),
)
FUZZ_FEATURE_SETS = (
    "",
    "arbitrary-precision",
    "preserve-order",
    "arbitrary-precision,preserve-order",
)
FUZZ_TEST_TARGETS = (
    (
        "fuzz_record_tests",
        "input_limit_tests",
        "jcs_decode_invariants_tests",
        "json_budget_invariants_tests",
        "json_decode_differential_oracle_tests",
        "json_encode_invariants_tests",
        "json_encode_output_tests",
        "json_extended_invariants_tests",
        "json_number_contract_tests",
        "json_reference_tests",
        "json_serde_protocol_invariants_tests",
        "json_syntax_reference_tests",
        "json_tree_invariants_tests",
        "json_unique_decode_invariants_tests",
        "unique_decode_reference_tests",
    ),
    (
        "json_reference_tests",
        "json_budget_invariants_tests",
        "json_tree_invariants_tests",
        "unique_decode_reference_tests",
        "json_unique_decode_invariants_tests",
        "json_encode_invariants_tests",
    ),
    (
        "json_reference_tests",
        "json_budget_invariants_tests",
        "json_tree_invariants_tests",
        "unique_decode_reference_tests",
        "json_unique_decode_invariants_tests",
        "json_encode_invariants_tests",
    ),
    (
        "json_reference_tests",
        "json_budget_invariants_tests",
        "json_tree_invariants_tests",
        "unique_decode_reference_tests",
        "json_unique_decode_invariants_tests",
        "json_encode_invariants_tests",
    ),
)


def run(command: list[str], *, env: dict[str, str]) -> subprocess.CompletedProcess[str]:
    print("$ " + " ".join(command), flush=True)
    try:
        return subprocess.run(command, check=True, text=True, env=env)
    except subprocess.CalledProcessError:
        print("Failed command: " + " ".join(command), flush=True)
        raise


def resolved_serde_json(
    manifest: Path, expected_root: str, *, env: dict[str, str]
) -> tuple[str, str | None]:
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
    if root_package is None or root_package["name"] != expected_root:
        name = None if root_package is None else root_package["name"]
        raise RuntimeError(f"expected root package {expected_root}, found {name!r}")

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

    version, source = resolved_serde_json(manifest, "qubit-json", env=environment)
    fuzz_manifest = project_root / "fuzz" / "Cargo.toml"
    fuzz_version, fuzz_source = resolved_serde_json(
        fuzz_manifest, "qubit-json-fuzz", env=environment
    )
    require_crates_io_source(source)
    require_crates_io_source(fuzz_source)
    if fuzz_version != version:
        raise RuntimeError(
            f"root and fuzz locks resolve different serde_json versions: {version} vs {fuzz_version}"
        )
    print(
        f"Locked serde_json {version}; source: {source or 'local path'}",
        flush=True,
    )

    feature_sets = [(features, True) for features in FEATURE_SETS]
    feature_sets.extend((("", False), ("jcs", False)))
    for features, default_features in feature_sets:
        label = features or "(default)"
        if not default_features:
            label = f"--no-default-features {features}".rstrip()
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
        if not default_features:
            command.append("--no-default-features")
        if features:
            command.extend(("--features", features))
        run(command, env=environment)

    for features, targets in zip(FUZZ_FEATURE_SETS, FUZZ_TEST_TARGETS, strict=True):
        label = features or "(default)"
        print(f"serde_json {version}; fuzz features: {label}", flush=True)
        command = [
            "cargo",
            "test",
            "--locked",
            "--manifest-path",
            str(fuzz_manifest),
            "--lib",
        ]
        if features:
            command.extend(("--features", features))
        for target in targets:
            command.extend(("--test", target))
        run(command, env=environment)


def run_float_roundtrip_fixture(project_root: Path, target_dir: Path) -> None:
    manifest = project_root / "tests" / "fixtures" / "float_roundtrip" / "Cargo.toml"
    environment = {**os.environ, "CARGO_TARGET_DIR": str(target_dir)}
    common = ["--locked", "--manifest-path", str(manifest)]
    for label, features, expected_roundtrip in FLOAT_ROUNDTRIP_CASES:
        print(f"Float roundtrip fixture: {label}", flush=True)
        selection = ["--features", features] if features else []
        tree_command = [
            "cargo", "tree", *common, *selection, "--color", "never", "-e", "features", "-i", "serde_json",
        ]
        print("$ " + " ".join(tree_command), flush=True)
        tree = subprocess.run(
            tree_command, check=True, stdout=subprocess.PIPE, text=True, env=environment,
        ).stdout
        print(tree, end="", flush=True)
        if tree.splitlines()[:1] != ["serde_json v1.0.157"]:
            raise RuntimeError("expected locked serde_json 1.0.157 in the compatibility fixture")
        if ('serde_json feature "float_roundtrip"' in tree) != expected_roundtrip:
            raise RuntimeError(f"unexpected float_roundtrip activation for {label}")
        run(
            ["cargo", "test", *common, *selection, "--test", "float_roundtrip_tests",
             "--", "--nocapture"],
            env=environment,
        )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--float-roundtrip-only", action="store_true")
    args = parser.parse_args()
    project_root = Path(__file__).resolve().parents[2]
    with tempfile.TemporaryDirectory(prefix="qubit-json-feature-matrix-") as temporary:
        target_dir = cargo_target_dir(Path(temporary))
        run_float_roundtrip_fixture(project_root, target_dir)
        if not args.float_roundtrip_only:
            run_matrix(project_root, target_dir)


if __name__ == "__main__":
    main()
