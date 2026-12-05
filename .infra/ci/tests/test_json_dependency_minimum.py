"""Keep the manifest constraint compatible with the tested serde_json minimum."""

from __future__ import annotations

import tomllib
import unittest
from pathlib import Path


PROJECT_ROOT = Path(__file__).resolve().parents[3]
MATRIX_SCRIPT = PROJECT_ROOT / ".infra/ci/check-json-feature-matrix.py"


class JsonDependencyMinimumTests(unittest.TestCase):
    def test_root_manifest_caret_requirement_admits_matrix_baseline(self) -> None:
        manifest = tomllib.loads((PROJECT_ROOT / "Cargo.toml").read_text())
        matrix_source = MATRIX_SCRIPT.read_text()
        baseline_line = next(
            line for line in matrix_source.splitlines()
            if line.startswith("BASELINE_SERDE_JSON = ")
        )
        baseline = baseline_line.split('"')[1]
        runtime_requirement = manifest["dependencies"]["serde_json"]["version"]
        dev_requirement = manifest["dev-dependencies"]["serde_json"]

        self.assertEqual(runtime_requirement, "^1.0")
        self.assertEqual(dev_requirement, runtime_requirement)
        required_major = int(runtime_requirement.removeprefix("^").split(".")[0])
        baseline_major = int(baseline.split(".")[0])
        self.assertEqual(baseline_major, required_major)


if __name__ == "__main__":
    unittest.main()
