"""Regression tests for the locked serde_json feature matrix."""

from __future__ import annotations

import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch


SCRIPT = Path(__file__).resolve().parents[1] / "check-json-feature-matrix.py"
SPEC = importlib.util.spec_from_file_location("check_json_feature_matrix", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
matrix = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(matrix)


REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"


def metadata(
    version: str,
    root_name: str = "qubit-json",
    source: str = REGISTRY,
) -> str:
    root_id = "path+file:///tmp/project#qubit-json@0.12.0"
    serde_id = f"{REGISTRY}#serde_json@{version}"
    return json.dumps(
        {
            "packages": [
                {"id": root_id, "name": root_name, "version": "0.12.0"},
                {
                    "id": serde_id,
                    "name": "serde_json",
                    "version": version,
                    "source": source,
                },
            ],
            "resolve": {
                "root": root_id,
                "nodes": [
                    {"id": root_id, "deps": [{"pkg": serde_id}]},
                    {"id": serde_id, "deps": []},
                ],
            },
        }
    )


class JsonFeatureMatrixTests(unittest.TestCase):
    def make_project(self, root: Path) -> None:
        root.mkdir(parents=True)
        (root / "Cargo.toml").write_text('[package]\nname = "qubit-json"\n')
        (root / "Cargo.lock").write_bytes(b"original lock bytes\n")

    def test_script_has_no_source_copy_path(self) -> None:
        source = SCRIPT.read_text()
        self.assertNotIn("copytree", source)
        self.assertNotIn("copy_project", source)

    def test_script_has_no_dependency_version_switching(self) -> None:
        source = SCRIPT.read_text()
        self.assertNotIn("cargo update", source)
        self.assertNotIn("--precise", source)
        self.assertNotIn("BASELINE_SERDE_JSON", source)

    def test_bilingual_matrix_documentation_describes_the_locked_version(self) -> None:
        root = SCRIPT.parents[2]
        english = (
            "README.md",
            "doc/json_design.md",
            "doc/user_guide.md",
        )
        chinese = (
            "README.zh_CN.md",
            "doc/json_design.zh_CN.md",
            "doc/user_guide.zh_CN.md",
        )
        for relative_path in english:
            with self.subTest(path=relative_path):
                text = (root / relative_path).read_text()
                self.assertIn("current", text)
                self.assertIn("`Cargo.lock`", text)
                self.assertNotIn("1.0.135", text)
                self.assertNotIn("--case", text)
        for relative_path in chinese:
            with self.subTest(path=relative_path):
                text = (root / relative_path).read_text()
                self.assertIn("当前", text)
                self.assertIn("`Cargo.lock`", text)
                self.assertNotIn("1.0.135", text)
                self.assertNotIn("--case", text)

    def test_cargo_target_dir_uses_override_and_temporary_fallback(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            temp_root = Path(temporary) / "matrix"
            configured = Path(temporary) / "shared-target"

            for value in (str(configured), "", None):
                with self.subTest(value=value), patch.dict(matrix.os.environ):
                    if value is None:
                        matrix.os.environ.pop("CARGO_TARGET_DIR", None)
                    else:
                        matrix.os.environ["CARGO_TARGET_DIR"] = value
                    expected = configured if value else temp_root / "target"
                    self.assertEqual(matrix.cargo_target_dir(temp_root), expected)

    def test_main_runs_one_matrix_from_the_project_root(self) -> None:
        calls: list[tuple[Path, Path]] = []

        def record(root: Path, target: Path) -> None:
            calls.append((root, target))

        configured = str(Path(tempfile.gettempdir()) / "matrix-target")
        with (
            patch.dict(os.environ, {"CARGO_TARGET_DIR": configured}),
            patch.object(sys, "argv", [str(SCRIPT)]),
            patch.object(matrix, "run_matrix", side_effect=record),
        ):
            matrix.main()

        self.assertEqual(calls, [(SCRIPT.parents[2], Path(configured))])

    def test_current_locked_version_runs_all_eight_feature_sets(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "project"
            self.make_project(root)
            lockfile = root / "Cargo.lock"
            lockfile.chmod(0o640)
            original_lock = lockfile.read_bytes()
            original_mode = lockfile.stat().st_mode
            commands: list[list[str]] = []
            metadata_commands: list[list[str]] = []

            def cargo(
                command: list[str], **kwargs: object
            ) -> subprocess.CompletedProcess[str]:
                self.assertEqual(command[0], "cargo")
                self.assertEqual(
                    Path(command[command.index("--manifest-path") + 1]), root / "Cargo.toml"
                )
                if command[1] == "metadata":
                    metadata_commands.append(command)
                    self.assertIn("--locked", command)
                    return subprocess.CompletedProcess(command, 0, metadata("1.0.154"), "")
                commands.append(command)
                return subprocess.CompletedProcess(command, 0, "", "")

            with patch.object(matrix.subprocess, "run", side_effect=cargo):
                matrix.run_matrix(root, Path(temporary) / "target")

            self.assertEqual(len(metadata_commands), 1)
            self.assertEqual(len(commands), 8)
            self.assertTrue(all(command[1] == "test" for command in commands))
            self.assertTrue(all("--locked" in command for command in commands))
            features = [
                command[command.index("--features") + 1] if "--features" in command else ""
                for command in commands
            ]
            self.assertEqual(features, list(matrix.FEATURE_SETS))
            self.assertEqual(lockfile.read_bytes(), original_lock)
            self.assertEqual(lockfile.stat().st_mode, original_mode)

    def test_external_lockfile_edit_during_matrix_is_preserved(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "project"
            self.make_project(root)
            lockfile = root / "Cargo.lock"
            external_edit = b"updated by another cargo process\n"
            commands: list[list[str]] = []

            def cargo(
                command: list[str], **kwargs: object
            ) -> subprocess.CompletedProcess[str]:
                if command[1] == "metadata":
                    return subprocess.CompletedProcess(command, 0, metadata("1.0.154"), "")
                commands.append(command)
                if len(commands) == 1:
                    lockfile.write_bytes(external_edit)
                return subprocess.CompletedProcess(command, 0, "", "")

            with patch.object(matrix.subprocess, "run", side_effect=cargo):
                matrix.run_matrix(root, Path(temporary) / "target")

            self.assertEqual(lockfile.read_bytes(), external_edit)

    def test_cargo_test_failure_does_not_rewrite_lockfile(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "project"
            self.make_project(root)
            lockfile = root / "Cargo.lock"
            original_lock = lockfile.read_bytes()

            def fail_first_test(
                command: list[str], **kwargs: object
            ) -> subprocess.CompletedProcess[str]:
                if command[1] == "metadata":
                    return subprocess.CompletedProcess(command, 0, metadata("1.0.154"), "")
                raise subprocess.CalledProcessError(101, command)

            with patch.object(matrix.subprocess, "run", side_effect=fail_first_test):
                with self.assertRaises(subprocess.CalledProcessError):
                    matrix.run_matrix(root, Path(temporary) / "target")

            self.assertEqual(lockfile.read_bytes(), original_lock)

    def test_path_override_is_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "project"
            self.make_project(root)

            def path_source(
                command: list[str], **kwargs: object
            ) -> subprocess.CompletedProcess[str]:
                return subprocess.CompletedProcess(
                    command,
                    0,
                    metadata("1.0.154", source="path+file:///tmp/serde_json"),
                    "",
                )

            with patch.object(matrix.subprocess, "run", side_effect=path_source):
                with self.assertRaisesRegex(RuntimeError, "must resolve from crates.io"):
                    matrix.run_matrix(root, Path(temporary) / "target")


if __name__ == "__main__":
    unittest.main()
