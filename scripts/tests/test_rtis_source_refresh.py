#!/usr/bin/env python3
"""Regression tests for scripts/rtis_source_refresh.py (P1-2, stdlib only).

What can silently lie here:
  - `refresh` records a sync even when the builder failed (ledger says fresh
    while the package is stale);
  - `check` exits 0 when stale even with --fail-on-stale;
  - the source-sync request drops pinned_ref / source_url;
  - an unknown --only source is silently ignored.

Run: python3 scripts/tests/test_rtis_source_refresh.py
"""
from __future__ import annotations

import importlib.util
import json
import os
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "rtis_source_refresh.py"
SHA = "0123456789abcdef0123456789abcdef01234567"


def load_module():
    spec = importlib.util.spec_from_file_location("rtis_source_refresh", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    assert spec.loader is not None
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def write_stub(path: Path, response: dict, capture: Path) -> None:
    path.write_text(
        "#!/usr/bin/env python3\n"
        "import json, sys\n"
        f"open({str(capture)!r}, 'w').write(sys.stdin.read())\n"
        f"print(json.dumps({response!r}))\n",
        encoding="utf-8",
    )
    path.chmod(path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


class RtisSourceRefreshTest(unittest.TestCase):
    def setUp(self) -> None:
        self.mod = load_module()
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        self.capture = self.dir / "request.json"
        self.stub = self.dir / "rtis-search"

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def run_cli(self, response: dict, *argv: str) -> subprocess.CompletedProcess:
        write_stub(self.stub, response, self.capture)
        return subprocess.run(
            [sys.executable, str(SCRIPT), "--db", str(self.dir / "kb.db"),
             "--search-bin", str(self.stub), *argv],
            capture_output=True, text=True, timeout=60,
        )

    def test_sources_registry_and_builders_exist(self) -> None:
        self.assertEqual(
            set(self.mod.SOURCES),
            {"nuclei", "cisa-kev", "cve-v5", "attack-stix", "pat", "owasp-cheatsheets"},
        )
        self.assertEqual(set(self.mod.REFRESHERS), set(self.mod.SOURCES))
        for script in (
            "build_nuclei_metadata_package.py", "build_cisa_kev_package.py",
            "build_cve_v5_package.py", "build_attack_stix_package.py",
            "build_pat_package.py", "build_owasp_cheatsheets_package.py",
        ):
            self.assertTrue((self.mod.SECURITY_INTEL / script).is_file(), script)

    def test_record_forwards_all_ledger_fields(self) -> None:
        proc = self.run_cli(
            {"ok": True, "source": "cisa-kev", "last_synced": "2026-12-14T00:00:00Z"},
            "record", "--source", "cisa-kev",
            "--source-url", "https://example.invalid/kev",
            "--pinned-ref", SHA, "--note", "manual", "--at", "2026-12-14T00:00:00Z",
        )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        request = json.loads(self.capture.read_text(encoding="utf-8"))
        self.assertEqual(request["cmd"], "source-sync")
        self.assertEqual(request["source"], "cisa-kev")
        self.assertEqual(request["source_url"], "https://example.invalid/kev")
        self.assertEqual(request["pinned_ref"], SHA)
        self.assertEqual(request["note"], "manual")
        self.assertEqual(request["last_synced"], "2026-12-14T00:00:00Z")

    def test_refresh_records_only_successful_sources(self) -> None:
        calls = []

        def fake_search(binary, db, request):
            calls.append(request)
            return {"ok": True}

        def ok_refresher(ctx):
            return {"output": str(self.dir / "pkg"), "pinned_ref": SHA, "note": "rows=3"}

        def failing_refresher(ctx):
            raise self.mod.RefreshError("builder failed")

        with mock.patch.object(self.mod, "call_search", side_effect=fake_search), \
             mock.patch.dict(self.mod.REFRESHERS, {"nuclei": ok_refresher, "cisa-kev": failing_refresher}):
            rc = self.mod.main([
                "--db", str(self.dir / "kb.db"), "--search-bin", str(self.stub),
                "refresh", "--only", "nuclei,cisa-kev", "--json",
                "--cache-dir", str(self.dir / "cache"),
                "--output-dir", str(self.dir / "out"),
                "--nuclei-templates-dir", str(self.dir / "templates"),
            ])
        self.assertEqual(rc, 1)
        self.assertEqual(len(calls), 1)
        self.assertEqual(calls[0]["cmd"], "source-sync")
        self.assertEqual(calls[0]["source"], "nuclei")
        self.assertEqual(calls[0]["pinned_ref"], SHA)

    def test_refresh_unknown_only_source_is_rejected(self) -> None:
        with mock.patch.object(self.mod, "call_search", return_value={"ok": True}):
            with self.assertRaises(self.mod.RefreshError):
                self.mod.main([
                    "--db", str(self.dir / "kb.db"), "--search-bin", str(self.stub),
                    "refresh", "--only", "no-such-source",
                ])

    def test_check_fail_on_stale(self) -> None:
        response = {
            "ok": True, "stale_after_days": 30, "count": 2, "stale_count": 1,
            "items": [
                {"source": "nuclei", "last_synced": "2026-10-01T00:00:00Z", "age_days": 74.0,
                 "stale": True, "row_count": 14111, "pinned_ref": None},
                {"source": "self", "last_synced": "2026-12-13T00:00:00Z", "age_days": 1.0,
                 "stale": False, "row_count": 210, "pinned_ref": None},
            ],
        }
        proc = self.run_cli(response, "check", "--fail-on-stale")
        self.assertEqual(proc.returncode, 1)
        self.assertIn("nuclei", proc.stdout)
        self.assertIn("stale: 1/2", proc.stdout)
        ok = self.run_cli(response, "check")
        self.assertEqual(ok.returncode, 0)

    def test_builder_report_parse_handles_pretty_json(self) -> None:
        report = self.mod._parse_builder_report('log line\n{\n  "rows": 3\n}\n')
        self.assertEqual(report["rows"], 3)
        with self.assertRaises(self.mod.RefreshError):
            self.mod._parse_builder_report("no json here")


if __name__ == "__main__":
    unittest.main()
