#!/usr/bin/env python3
"""Regression tests for the compile-time asset closure audit."""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import core_compile_asset_audit as audit


class TestCompileAssetAudit(unittest.TestCase):
    def test_inline_test_module_is_removed_without_hiding_later_production(self) -> None:
        source = """
const BEFORE: &str = include_str!("../assets/before.json");

#[cfg(test)]
mod tests {
    const FIXTURE: &str = include_str!("../tests/fixtures/main-report.json");
}

const AFTER: &str = include_str!("../assets/after.json");
"""
        production = audit._strip_cfg_test_items(source)

        self.assertIn("assets/before.json", production)
        self.assertNotIn("tests/fixtures/main-report.json", production)
        self.assertIn("assets/after.json", production)

    def test_cfg_test_function_is_removed_without_hiding_later_code(self) -> None:
        source = """
#[cfg(test)]
fn test_helper() {
    let _fixture = include_str!("../tests/fixture.json");
}

const PRODUCTION: &str = include_str!("../assets/runtime.json");
"""
        production = audit._strip_cfg_test_items(source)

        self.assertNotIn("tests/fixture.json", production)
        self.assertIn("assets/runtime.json", production)

    def test_external_cfg_test_module_is_detected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "src"
            ingest = src / "ingest"
            ingest.mkdir(parents=True)
            (src / "ingest.rs").write_text(
                "#[cfg(test)]\nmod tests;\n",
                encoding="utf-8",
            )
            (ingest / "tests.rs").write_text(
                'const FIXTURE: &str = include_str!("../tests/fixture.json");\n',
                encoding="utf-8",
            )

            excluded = audit._external_test_modules(src)

        self.assertIn((ingest / "tests.rs").resolve(), excluded)

    def test_manifest_relative_path_keeps_parent_segments(self) -> None:
        source = audit.WORKSPACE / "crates" / "report-engine" / "src" / "lib.rs"
        expression = 'concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/report-ir/report-ir-v1.schema.json")'
        target, scope = audit._resolve_asset(source, expression)

        self.assertEqual(scope, "manifest-relative")
        self.assertEqual(
            target,
            (audit.WORKSPACE / "schemas" / "report-ir" / "report-ir-v1.schema.json").resolve(),
        )

    def test_workspace_compile_assets_all_resolve(self) -> None:
        assets, errors = audit.scan()

        self.assertGreater(len(assets), 0)
        self.assertEqual(errors, [])
        self.assertFalse(
            any("tests/fixtures" in asset.target.as_posix() for asset in assets)
        )


if __name__ == "__main__":
    unittest.main(verbosity=2)
