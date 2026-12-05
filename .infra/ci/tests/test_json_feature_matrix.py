"""Regression tests for the root-crate serde_json feature matrix."""

from __future__ import annotations

import importlib.util
import json
import os
import signal
import subprocess
import sys
import tempfile
import time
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
        (root / "src").mkdir()
        (root / "src" / "marker.rs").write_text("must stay in the source tree")

    def test_script_has_no_source_copy_path(self) -> None:
        source = SCRIPT.read_text()
        self.assertNotIn("copytree", source)
        self.assertNotIn("copy_project", source)
        self.assertFalse(hasattr(matrix, "copy_project"))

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

    def test_main_runs_both_cases_from_project_root(self) -> None:
        calls: list[tuple[str, Path, Path, Path]] = []

        def record(case: str, root: Path, temporary: Path, target: Path) -> None:
            calls.append((case, root, temporary, target))

        configured = str(Path(tempfile.gettempdir()) / "matrix-target")
        with (
            patch.dict(os.environ, {"CARGO_TARGET_DIR": configured}),
            patch.object(sys, "argv", [str(SCRIPT)]),
            patch.object(matrix, "run_case", side_effect=record),
        ):
            matrix.main()

        self.assertEqual([call[0] for call in calls], ["minimum", "latest"])
        for _, root, temporary, target in calls:
            self.assertEqual(root, SCRIPT.parents[2])
            self.assertFalse(temporary.is_relative_to(root))
            self.assertEqual(target, Path(configured))

    def test_two_versions_run_all_eight_feature_sets_on_root_manifest(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "project"
            temp_root = Path(temporary) / "matrix-temp"
            temp_root.mkdir()
            self.make_project(root)
            lockfile = root / "Cargo.lock"
            lockfile.chmod(0o640)
            original_lock = lockfile.read_bytes()
            original_mode = lockfile.stat().st_mode
            current_version = "1.0.154"
            resolved_versions: list[str] = []

            def completed(command: list[str], **kwargs: object) -> subprocess.CompletedProcess[str]:
                nonlocal current_version
                manifest = Path(command[command.index("--manifest-path") + 1])
                self.assertEqual(manifest, root / "Cargo.toml")
                if command[1] == "metadata":
                    resolved_versions.append(current_version)
                    return subprocess.CompletedProcess(command, 0, metadata(current_version), "")
                if command[1] == "update":
                    current_version = "1.0.135" if "--precise" in command else "1.0.154"
                    lockfile.write_bytes(f"updated to {current_version}".encode())
                return subprocess.CompletedProcess(command, 0, "", "")

            commands: list[list[str]] = []

            def record(command: list[str], **kwargs: object) -> subprocess.CompletedProcess[str]:
                commands.append(command)
                return completed(command, **kwargs)

            with patch.object(matrix.subprocess, "run", side_effect=record):
                matrix.run_case("minimum", root, temp_root)
                self.assertEqual(lockfile.read_bytes(), original_lock)
                current_version = "1.0.154"
                matrix.run_case("latest", root, temp_root)

            self.assertEqual(lockfile.read_bytes(), original_lock)
            self.assertEqual(lockfile.stat().st_mode, original_mode)
            self.assertEqual((root / "src" / "marker.rs").read_text(), "must stay in the source tree")
            self.assertEqual(
                resolved_versions,
                ["1.0.154", "1.0.135", "1.0.154", "1.0.154"],
            )
            updates = [command for command in commands if command[1] == "update"]
            tests = [command for command in commands if command[1] == "test"]
            self.assertEqual(len(updates), 2)
            self.assertIn("--precise", updates[0])
            self.assertEqual(updates[0][updates[0].index("--precise") + 1], "1.0.135")
            self.assertNotIn("--precise", updates[1])
            self.assertEqual(len(tests), 16)
            for command in tests:
                self.assertEqual(
                    Path(command[command.index("--manifest-path") + 1]), root / "Cargo.toml"
                )
                self.assertIn("--lib", command)
                self.assertIn("tests", command)
            features = [
                command[command.index("--features") + 1] if "--features" in command else ""
                for command in tests
            ]
            self.assertEqual(features[:8], list(matrix.FEATURE_SETS))
            self.assertEqual(features[8:], list(matrix.FEATURE_SETS))

    def test_lockfile_is_restored_when_a_matrix_command_fails(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "project"
            temp_root = Path(temporary) / "matrix-temp"
            temp_root.mkdir()
            self.make_project(root)
            lockfile = root / "Cargo.lock"
            lockfile.chmod(0o640)
            original_lock = lockfile.read_bytes()
            original_mode = lockfile.stat().st_mode

            def fail_test(command: list[str], **kwargs: object) -> subprocess.CompletedProcess[str]:
                if command[1] == "metadata":
                    return subprocess.CompletedProcess(command, 0, metadata("1.0.135"), "")
                if command[1] == "update":
                    lockfile.write_bytes(b"modified by update")
                if command[1] == "test":
                    raise subprocess.CalledProcessError(101, command)
                return subprocess.CompletedProcess(command, 0, "", "")

            with patch.object(matrix.subprocess, "run", side_effect=fail_test):
                with self.assertRaises(subprocess.CalledProcessError):
                    matrix.run_case("minimum", root, temp_root)

            self.assertEqual(lockfile.read_bytes(), original_lock)
            self.assertEqual(lockfile.stat().st_mode, original_mode)

    def test_external_lockfile_edit_is_preserved_and_reported(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "project"
            temp_root = Path(temporary) / "matrix-temp"
            temp_root.mkdir()
            self.make_project(root)
            lockfile = root / "Cargo.lock"
            external_edit = b"updated by another cargo process\n"

            with self.assertRaisesRegex(RuntimeError, "Cargo.lock changed outside the feature matrix"):
                with matrix.restore_lockfile(root, temp_root) as record_expected:
                    lockfile.write_bytes(b"generated by feature matrix\n")
                    record_expected()
                    lockfile.write_bytes(external_edit)

            self.assertEqual(lockfile.read_bytes(), external_edit)

    def test_lockfile_is_restored_on_sigint_and_sigterm(self) -> None:
        for signum in (signal.SIGINT, signal.SIGTERM):
            with self.subTest(signal=signum), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary) / "project"
                temp_root = Path(temporary) / "matrix-temp"
                temp_root.mkdir()
                self.make_project(root)
                lockfile = root / "Cargo.lock"
                original_lock = lockfile.read_bytes()

                with self.assertRaisesRegex(InterruptedError, str(signum)):
                    with matrix.restore_lockfile_on_termination():
                        with matrix.restore_lockfile(root, temp_root) as record_expected:
                            lockfile.write_bytes(b"partially updated")
                            record_expected()
                            handler = signal.getsignal(signum)
                            handler(signum, None)

                self.assertEqual(lockfile.read_bytes(), original_lock)

    def test_interruption_after_update_restores_original_lockfile(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "project"
            temp_root = Path(temporary) / "matrix-temp"
            temp_root.mkdir()
            self.make_project(root)
            lockfile = root / "Cargo.lock"
            lockfile.chmod(0o640)
            original_lock = lockfile.read_bytes()
            original_mode = lockfile.stat().st_mode
            updated_lock = b"updated by the matrix Cargo invocation\n"

            def interrupt_after_update(
                command: list[str], **kwargs: object
            ) -> subprocess.CompletedProcess[str]:
                if command[1] == "metadata":
                    return subprocess.CompletedProcess(command, 0, metadata("1.0.154"), "")
                if command[1] == "update":
                    lockfile.write_bytes(updated_lock)
                    handler = signal.getsignal(signal.SIGTERM)
                    handler(signal.SIGTERM, None)
                return subprocess.CompletedProcess(command, 0, "", "")

            with patch.object(matrix.subprocess, "run", side_effect=interrupt_after_update):
                with self.assertRaisesRegex(InterruptedError, str(signal.SIGTERM)):
                    matrix.run_case("latest", root, temp_root)

            self.assertEqual(lockfile.read_bytes(), original_lock)
            self.assertEqual(lockfile.stat().st_mode, original_mode)

    def test_backup_directory_must_be_outside_project(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "project"
            self.make_project(root)
            with self.assertRaisesRegex(ValueError, "outside the project source tree"):
                with matrix.restore_lockfile(root, root / "temporary"):
                    self.fail("an in-project backup must be rejected")

    def test_project_lock_serializes_independent_processes(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "project"
            root.mkdir()
            ready = Path(temporary) / "ready"
            acquired = Path(temporary) / "acquired"
            child_code = "\n".join(
                (
                    "import importlib.util, pathlib",
                    f"script = pathlib.Path({str(SCRIPT)!r})",
                    "spec = importlib.util.spec_from_file_location('matrix_child', script)",
                    "matrix = importlib.util.module_from_spec(spec)",
                    "spec.loader.exec_module(matrix)",
                    f"root = pathlib.Path({str(root)!r})",
                    f"pathlib.Path({str(ready)!r}).write_text('ready')",
                    "with matrix.project_lock(root):",
                    f"    pathlib.Path({str(acquired)!r}).write_text('acquired')",
                )
            )

            with matrix.project_lock(root):
                child = subprocess.Popen([sys.executable, "-c", child_code])
                deadline = time.monotonic() + 5
                while not ready.exists() and time.monotonic() < deadline:
                    time.sleep(0.01)
                self.assertTrue(ready.exists(), "child did not reach lock acquisition")
                time.sleep(0.2)
                self.assertFalse(acquired.exists(), "child entered while parent held lock")
            self.assertEqual(child.wait(timeout=5), 0)
            self.assertTrue(acquired.exists(), "child did not enter after parent released lock")

    def test_path_override_is_rejected_before_version_update(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "project"
            temp_root = Path(temporary) / "matrix-temp"
            temp_root.mkdir()
            self.make_project(root)

            def path_source(command: list[str], **kwargs: object) -> subprocess.CompletedProcess[str]:
                return subprocess.CompletedProcess(
                    command, 0, metadata("1.0.154", source="path+file:///tmp/serde_json"), ""
                )

            with patch.object(matrix.subprocess, "run", side_effect=path_source) as mocked_run:
                with self.assertRaisesRegex(RuntimeError, "must resolve from crates.io"):
                    matrix.run_case("latest", root, temp_root)

            self.assertEqual(mocked_run.call_count, 1)
            self.assertEqual(mocked_run.call_args.args[0][1], "metadata")

    def test_baseline_case_requires_exact_version(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "project"
            temp_root = Path(temporary) / "matrix-temp"
            temp_root.mkdir()
            self.make_project(root)

            def wrong_version(command: list[str], **kwargs: object) -> subprocess.CompletedProcess[str]:
                return subprocess.CompletedProcess(command, 0, metadata("1.0.134"), "")

            with patch.object(matrix.subprocess, "run", side_effect=wrong_version):
                with self.assertRaisesRegex(RuntimeError, "expected test baseline 1.0.135"):
                    matrix.run_case("minimum", root, temp_root)


if __name__ == "__main__":
    unittest.main()
