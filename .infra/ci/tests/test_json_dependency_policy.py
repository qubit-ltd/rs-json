"""Keep runtime and development serde_json dependencies on the project policy."""

from __future__ import annotations

import tomllib
import unittest
from pathlib import Path


PROJECT_ROOT = Path(__file__).resolve().parents[3]


class JsonDependencyPolicyTests(unittest.TestCase):
    def test_runtime_and_development_dependencies_use_the_same_caret_requirement(self) -> None:
        manifest = tomllib.loads((PROJECT_ROOT / "Cargo.toml").read_text())

        runtime_requirement = manifest["dependencies"]["serde_json"]["version"]
        dev_requirement = manifest["dev-dependencies"]["serde_json"]

        self.assertEqual(runtime_requirement, "^1.0")
        self.assertEqual(dev_requirement, runtime_requirement)


if __name__ == "__main__":
    unittest.main()
