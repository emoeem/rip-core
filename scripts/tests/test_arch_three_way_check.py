#!/usr/bin/env python3
"""Regression tests for the existing three-way architecture vocabulary scanner."""

from __future__ import annotations

import re
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import arch_three_way_check as checker


class TestVocabularyScanner(unittest.TestCase):
    def test_external_test_module_marks_itself_as_test_only(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "src"
            ingest = src / "ingest"
            ingest.mkdir(parents=True)
            (src / "ingest.rs").write_text(
                "#[cfg(test)]\nmod tests;\nmod live;\n",
                encoding="utf-8",
            )
            (ingest / "tests.rs").write_text(
                "#[cfg(test)]\n"
                "use super::*;\n"
                'const TEST_FIXTURE: &str = "rtis";\n',
                encoding="utf-8",
            )
            (ingest / "live.rs").write_text(
                'const LIVE_SOURCE: &str = "rtis";\n'
                "#[cfg(test)]\n"
                'const INLINE_TEST: &str = "rtis";\n',
                encoding="utf-8",
            )

            hits = checker.vocab_hits(src, re.compile("rtis", re.I))

        self.assertEqual(hits, 1)

    def test_unmarked_external_test_source_is_not_silently_ignored(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "src"
            src.mkdir(parents=True)
            (src / "tests.rs").write_text(
                'const TEST_FIXTURE: &str = "rtis";\n',
                encoding="utf-8",
            )

            hits = checker.vocab_hits(src, re.compile("rtis", re.I))

        self.assertEqual(hits, 1)


if __name__ == "__main__":
    unittest.main(verbosity=2)
