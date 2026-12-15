"""Document list HTTP contract, with only the child process stubbed."""
import importlib.util
import unittest
from pathlib import Path
from unittest.mock import patch


SPEC = importlib.util.spec_from_file_location(
    "rp_document_server", Path(__file__).resolve().parents[2] / "apps/server/rp_server.py"
)
server = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(server)


class DocumentListTest(unittest.TestCase):
    def test_page_and_legacy_envelopes(self):
        page = {"items": [{"document_id": "doc-1"}], "has_more": True, "next_cursor": "next"}
        with patch.object(server, "_rp_doc_json", return_value=page) as child:
            result = server.handle_documents(None, {"workspace": ["docs"], "all": ["1"],
                                                    "limit": ["2"], "cursor": ["abc_-"]})
            child.assert_called_once_with(["list", "--workspace", "docs", "--all",
                                           "--limit", "2", "--cursor", "abc_-"])
            self.assertEqual(result, dict(page, workspace="docs"))
            child.reset_mock()
            child.return_value = {"items": []}
            self.assertEqual(server.handle_documents(None, {}), {"workspace": "default", "items": []})
            child.assert_called_once_with(["list", "--workspace", "default"])

    def test_invalid_parameters_are_client_errors(self):
        with patch.object(server, "_rp_doc_json") as child:
            for params in ({"limit": [val]} for val in ["0", "101", "-1", "", "2.0", "9" * 5000]):
                with self.assertRaises(server.ApiError) as exc:
                    server.handle_documents(None, params)
                self.assertEqual(exc.exception.status, 400)
            for params in ({"cursor": [""]}, {"cursor": ["bad\x00"]}, {"limit": ["2", "3"]}):
                with self.assertRaises(server.ApiError) as exc:
                    server.handle_documents(None, params)
                self.assertEqual(exc.exception.status, 400)
            child.assert_not_called()

    def test_bad_cursor_scope_is_400_and_runtime_failure_is_502(self):
        for code, status in [("invalid", 400), ("runtime_failed", 502)]:
            with patch.object(server, "_rp_doc_json", side_effect=server.ApiError(502, code, "failed")):
                with self.assertRaises(server.ApiError) as exc:
                    server.handle_documents(None, {"cursor": ["abc"]})
                self.assertEqual(exc.exception.status, status)


if __name__ == "__main__":
    unittest.main()
