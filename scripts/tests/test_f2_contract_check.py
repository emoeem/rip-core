#!/usr/bin/env python3
"""Regression tests for F2 ownership scanning after module extraction."""

from __future__ import annotations

import contextlib
import importlib.util
import io
import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "f2_contract_check.py"
SPEC = importlib.util.spec_from_file_location("f2_contract_check", SCRIPT)
assert SPEC and SPEC.loader
f2 = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(f2)


class F2OwnershipRegression(unittest.TestCase):
    def test_out_of_line_test_module_contains_no_direct_production_write_sql(self) -> None:
        sites = f2.production_write_sites()
        self.assertFalse(
            any(rel == "crates/plugin-runtime/src/ingest/tests.rs" for _, rel, *_ in sites)
        )

    def test_extracted_database_writers_stay_inside_intel_db(self) -> None:
        sites = f2.production_write_sites()
        allowed = {
            "knowledge_card_vectors": "crates/intel-db/src/embed_worker.rs",
            "knowledge_ingestion_candidate_vectors": "crates/intel-db/src/candidate_semantic.rs",
            "knowledge_ingestion_candidate_similarity_suggestions": "crates/intel-db/src/candidate_semantic.rs",
        }
        for table, expected_path in allowed.items():
            writers = {rel for found, rel, *_ in sites if found == table}
            self.assertTrue(writers, f"{table} must retain a production writer")
            self.assertEqual(writers, {expected_path})

    def test_ownership_and_matrix_contracts_pass_without_new_baseline_entries(self) -> None:
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            self.assertEqual(f2.check_ownership(), 0)
            self.assertEqual(f2.check_matrix(), 0)
        self.assertIn("9 处已登记违规未扩散", output.getvalue())


if __name__ == "__main__":
    unittest.main(verbosity=2)
