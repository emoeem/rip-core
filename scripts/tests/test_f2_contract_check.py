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

    def test_v2_sqlite_store_tables_are_declared_and_writable_only_from_their_file(self) -> None:
        """B3 的第二个 Knowledge Store 实现：v2 表必须声明归属，且写入只在其实现文件里。"""
        expected = {
            "knowledge_card_v2": "crates/knowledge-orchestrator/src/knowledge_store_v2_sqlite.rs",
            "knowledge_card_v2_review_log": "crates/knowledge-orchestrator/src/knowledge_store_v2_sqlite.rs",
        }
        sites = f2.production_write_sites()
        for table, path in expected.items():
            owner, allowed = f2.OWNERS.get(table, ("<unset>", set()))
            self.assertEqual(owner, "Knowledge Store", f"{table} 必须归属 Knowledge Store")
            self.assertEqual(allowed, {path}, f"{table} 的允许写入文件必须只有实现文件")
            writers = {rel for found, rel, *_ in sites if found == table}
            self.assertEqual(writers, {path}, f"{table} 的实测写入方必须只有 {path}")
            self.assertFalse(
                any(table in tbl_map for tbl_map in f2.BASELINE.values()),
                f"{table} 不该靠 BASELINE 豁免——它是正规归属，不是既存违规",
            )

    def test_undeclared_table_with_a_writer_fails_closed(self) -> None:
        """负控：把一张表从 OWNERS 摘掉，check_ownership 必须红并点名它。

        没有这条，「ownership 通过」只证明检查器跑了，不证明它看得见没声明的表。
        """
        table = "knowledge_card_v2"
        saved = f2.OWNERS.pop(table)
        try:
            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                code = f2.check_ownership()
            self.assertEqual(code, 1, "未声明归属的表有写入方时必须判 FAIL")
            self.assertIn(table, buf.getvalue())
            self.assertIn("未声明归属", buf.getvalue())
        finally:
            f2.OWNERS[table] = saved
        buf2 = io.StringIO()
        with contextlib.redirect_stdout(buf2):
            self.assertEqual(f2.check_ownership(), 0, "恢复声明后必须回到 OK")


if __name__ == "__main__":
    unittest.main(verbosity=2)
