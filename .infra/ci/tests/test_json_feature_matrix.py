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
        fuzz = root / "fuzz"
        fuzz.mkdir()
        (fuzz / "Cargo.toml").write_text('[package]\nname = "qubit-json-fuzz"\n')
        (fuzz / "Cargo.lock").write_bytes(b"original fuzz lock bytes\n")

    def metadata_for_manifest(self, command: list[str], version: str) -> str:
        manifest = Path(command[command.index("--manifest-path") + 1])
        name = "qubit-json-fuzz" if manifest.parent.name == "fuzz" else "qubit-json"
        return metadata(version, root_name=name)

    def test_script_has_no_source_copy_path(self) -> None:
        source = SCRIPT.read_text()
        self.assertNotIn("copytree", source)
        self.assertNotIn("copy_project", source)

    def test_script_has_no_dependency_version_switching(self) -> None:
        source = SCRIPT.read_text()
        self.assertNotIn("cargo update", source)
        self.assertNotIn("--precise", source)
        self.assertNotIn("BASELINE_SERDE_JSON", source)

    def test_ci_runs_the_shared_feature_matrix_and_additional_miri_checks(self) -> None:
        workflow = (SCRIPT.parents[2] / ".github/workflows/ci.yml").read_text()
        self.assertIn("uses: qubit-ltd/rs-infra-ci/.github/workflows/github-ci.yml@main", workflow)
        self.assertNotIn("feature-matrix-enabled: false", workflow)
        self.assertIn("verify-extra-script:", workflow)
        self.assertIn("check-json-feature-matrix.py --float-roundtrip-only", workflow)
        self.assertIn(
            "miri test --locked --test tests --features serde_json/preserve_order "
            "value::traverse::json_tree_mutator_tests",
            workflow,
        )
        self.assertIn("miri test --locked --lib test_owner_drop_fallback_", workflow)
        self.assertIn(
            "miri test --locked --lib --features serde_json/preserve_order test_owner_drop_fallback_",
            workflow,
        )

    def test_local_ci_entrypoint_runs_the_locked_matrix_once(self) -> None:
        root = SCRIPT.parents[2]
        config = (root / ".infra/ci/ci.toml").read_text()
        entrypoint = (root / ".infra/bin/ci-check.sh").read_text()
        self.assertEqual(config.count(".infra/ci/check-json-feature-matrix.py"), 1)
        tasks = next(line for line in config.splitlines() if line.startswith("tasks ="))
        self.assertNotIn('"feature-matrix"', tasks)

        with tempfile.TemporaryDirectory() as temporary:
            project = Path(temporary).resolve()
            infra = project / ".infra"
            (infra / "bin").mkdir(parents=True)
            (infra / "ci").mkdir()
            matrix_script = infra / "ci/check-json-feature-matrix.py"
            matrix_script.write_text("# temporary matrix entrypoint\n")
            local_entrypoint = infra / "bin/ci-check.sh"
            local_entrypoint.write_text(entrypoint)
            local_entrypoint.chmod(0o755)
            bootstrap = infra / "bootstrap.sh"

            fake_bin = project / "bin"
            fake_bin.mkdir()
            fake_python = fake_bin / "python3"
            fake_python.write_text(
                '#!/bin/sh\nprintf "matrix|%s|%s|%s\\n" "$0" "$1" "${2-}" >> "$CALL_LOG"\n'
            )
            fake_python.chmod(0o755)
            call_log = project / "calls.log"
            environment = dict(os.environ)
            environment.pop("RUNNER_ENVIRONMENT", None)
            environment.pop("_RS_INFRA_CI_CHECK_LOCK_WRAPPED", None)
            environment.update(
                {
                    "PATH": f"{fake_bin}:{os.environ['PATH']}",
                    "CALL_LOG": str(call_log),
                }
            )
            # The temporary Python and bootstrap stubs share one log so order is observable.
            bootstrap.write_text(
                '#!/bin/sh\nprintf "bootstrap|%s|%s\\n" "$0" "$*" >> "$CALL_LOG"\n'
            )
            bootstrap.chmod(0o755)

            subprocess.run(
                ["bash", str(local_entrypoint)], cwd=project, env=environment, check=True
            )
            self.assertEqual(
                call_log.read_text().splitlines(),
                [
                    f"matrix|{fake_python}|{matrix_script}|",
                    f"bootstrap|{bootstrap}|.infra/bin/ci-check.sh",
                ],
            )
            subprocess.run(
                ["bash", str(local_entrypoint), "--only=verify"],
                cwd=project,
                env=environment,
                check=True,
            )
            hosted_environment = dict(environment, RUNNER_ENVIRONMENT="github-hosted")
            subprocess.run(
                ["bash", str(local_entrypoint)],
                cwd=project,
                env=hosted_environment,
                check=True,
            )
            matrix_script.unlink()
            subprocess.run(
                ["bash", str(local_entrypoint)], cwd=project, env=environment, check=True
            )
            self.assertEqual(
                call_log.read_text().splitlines(),
                [
                    f"matrix|{fake_python}|{matrix_script}|",
                    f"bootstrap|{bootstrap}|.infra/bin/ci-check.sh",
                    f"bootstrap|{bootstrap}|.infra/bin/ci-check.sh --only=verify",
                    f"bootstrap|{bootstrap}|.infra/bin/ci-check.sh",
                    f"bootstrap|{bootstrap}|.infra/bin/ci-check.sh",
                ],
            )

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

    def test_main_runs_both_matrices_from_the_project_root(self) -> None:
        calls: list[tuple[Path, Path]] = []

        def record(root: Path, target: Path) -> None:
            calls.append((root, target))

        configured = str(Path(tempfile.gettempdir()) / "matrix-target")
        with (
            patch.dict(os.environ, {"CARGO_TARGET_DIR": configured}),
            patch.object(sys, "argv", [str(SCRIPT)]),
            patch.object(matrix, "run_float_roundtrip_fixture", side_effect=record) as fixture,
            patch.object(matrix, "run_matrix", side_effect=record) as full,

        ):
            matrix.main()

        expected = (SCRIPT.parents[2], Path(configured))
        self.assertEqual(calls, [expected, expected])
        fixture.assert_called_once_with(*expected)
        full.assert_called_once_with(*expected)

    def test_float_roundtrip_only_runs_the_consumer_matrix(self) -> None:
        with (
            patch.object(sys, "argv", [str(SCRIPT), "--float-roundtrip-only"]),
            patch.object(matrix, "run_float_roundtrip_fixture") as fixture,
            patch.object(matrix, "run_matrix") as full,
        ):
            matrix.main()

        fixture.assert_called_once()
        full.assert_not_called()


    def test_locked_version_runs_all_root_and_fuzz_groups(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary) / "project"
            self.make_project(root)
            lockfile = root / "Cargo.lock"
            fuzz_lockfile = root / "fuzz" / "Cargo.lock"
            lockfile.chmod(0o640)
            original_lock = lockfile.read_bytes()
            original_mode = lockfile.stat().st_mode
            commands: list[list[str]] = []
            metadata_commands: list[list[str]] = []

            def cargo(
                command: list[str], **kwargs: object
            ) -> subprocess.CompletedProcess[str]:
                self.assertEqual(command[0], "cargo")
                manifest = Path(command[command.index("--manifest-path") + 1])
                if command[1] == "metadata":
                    self.assertIn(manifest, (root / "Cargo.toml", root / "fuzz" / "Cargo.toml"))
                    metadata_commands.append(command)
                    self.assertIn("--locked", command)
                    return subprocess.CompletedProcess(
                        command, 0, self.metadata_for_manifest(command, "1.0.154"), ""
                    )
                self.assertEqual(manifest, root / "Cargo.toml" if len(commands) < 10 else root / "fuzz" / "Cargo.toml")
                commands.append(command)
                return subprocess.CompletedProcess(command, 0, "", "")

            with patch.object(matrix.subprocess, "run", side_effect=cargo):
                matrix.run_matrix(root, Path(temporary) / "target")

            self.assertEqual(len(metadata_commands), 2)
            self.assertEqual(len(commands), 14)
            self.assertTrue(all(command[1] == "test" for command in commands))
            self.assertTrue(all("--locked" in command for command in commands))
            root_commands = commands[:10]
            fuzz_commands = commands[10:]
            self.assertTrue(
                all(
                    Path(command[command.index("--manifest-path") + 1]) == root / "Cargo.toml"
                    for command in root_commands
                )
            )
            self.assertTrue(
                all(
                    Path(command[command.index("--manifest-path") + 1]) == root / "fuzz" / "Cargo.toml"
                    for command in fuzz_commands
                )
            )
            self.assertTrue(all("--lib" in command for command in commands))
            root_features = [
                command[command.index("--features") + 1] if "--features" in command else ""
                for command in root_commands
            ]
            fuzz_features = [
                command[command.index("--features") + 1] if "--features" in command else ""
                for command in fuzz_commands
            ]
            self.assertEqual(root_features, [*matrix.FEATURE_SETS, "", "jcs"])
            self.assertEqual(
                ["--no-default-features" in command for command in root_commands],
                [False] * 8 + [True, True],
            )
            self.assertEqual(fuzz_features, list(matrix.FUZZ_FEATURE_SETS))
            self.assertEqual(
                [
                    [
                        command[index + 1]
                        for index, argument in enumerate(command[:-1])
                        if argument == "--test"
                    ]
                    for command in fuzz_commands
                ],
                [list(targets) for targets in matrix.FUZZ_TEST_TARGETS],
            )
            expected_root = []
            for index, features in enumerate(root_features):
                command = [
                    "cargo",
                    "test",
                    "--locked",
                    "--manifest-path",
                    str(root / "Cargo.toml"),
                    "--lib",
                    "--test",
                    "tests",
                ]
                if index >= 8:
                    command.append("--no-default-features")
                if features:
                    command.extend(("--features", features))
                expected_root.append(command)
            expected_fuzz = []
            for features, targets in zip(
                matrix.FUZZ_FEATURE_SETS, matrix.FUZZ_TEST_TARGETS, strict=True
            ):
                command = [
                    "cargo",
                    "test",
                    "--locked",
                    "--manifest-path",
                    str(root / "fuzz" / "Cargo.toml"),
                    "--lib",
                ]
                if features:
                    command.extend(("--features", features))
                for target in targets:
                    command.extend(("--test", target))
                expected_fuzz.append(command)
            self.assertEqual(commands, expected_root + expected_fuzz)
            self.assertEqual(lockfile.read_bytes(), original_lock)
            self.assertEqual(lockfile.stat().st_mode, original_mode)
            self.assertEqual(fuzz_lockfile.read_bytes(), b"original fuzz lock bytes\n")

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
                    return subprocess.CompletedProcess(
                        command, 0, self.metadata_for_manifest(command, "1.0.154"), ""
                    )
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
                    return subprocess.CompletedProcess(
                        command, 0, self.metadata_for_manifest(command, "1.0.154"), ""
                    )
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
                    metadata(
                        "1.0.154",
                        root_name=(
                            "qubit-json-fuzz"
                            if Path(command[command.index("--manifest-path") + 1]).parent.name
                            == "fuzz"
                            else "qubit-json"
                        ),
                        source="path+file:///tmp/serde_json",
                    ),
                    "",
                )

            with patch.object(matrix.subprocess, "run", side_effect=path_source):
                with self.assertRaisesRegex(RuntimeError, "must resolve from crates.io"):
                    matrix.run_matrix(root, Path(temporary) / "target")


if __name__ == "__main__":
    unittest.main()
