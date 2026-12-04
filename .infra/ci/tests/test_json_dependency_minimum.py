"""Keep the manifest constraint aligned with the tested serde_json minimum."""

from __future__ import annotations

import tomllib
import unittest
from pathlib import Path


PROJECT_ROOT = Path(__file__).resolve().parents[3]
MATRIX_SCRIPT = PROJECT_ROOT / ".infra/ci/check-json-feature-matrix.py"


class JsonDependencyMinimumTests(unittest.TestCase):
    def test_root_manifest_requires_the_matrix_baseline(self) -> None:
        manifest = tomllib.loads((PROJECT_ROOT / "Cargo.toml").read_text())
        matrix_source = MATRIX_SCRIPT.read_text()
        baseline_line = next(
            line for line in matrix_source.splitlines()
            if line.startswith("BASELINE_SERDE_JSON = ")
        )
        baseline = baseline_line.split('"')[1]
        expected = f"^{baseline}"

        self.assertEqual(manifest["dependencies"]["serde_json"]["version"], expected)
        self.assertEqual(manifest["dev-dependencies"]["serde_json"], expected)


if __name__ == "__main__":
    unittest.main()
