"""Compare onboarding commands with the checked-out repo, without running builds."""

import json
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WEB = ROOT / "web"


class ReadmeConsistency(unittest.TestCase):
    def test_root_native_locked_build(self):
        text = (ROOT / "README.md").read_text(encoding="utf-8")
        commands = [line.split("#")[0].strip() for line in text.splitlines()]
        for command in (
            "cargo metadata --offline --locked --format-version 1 > /dev/null",
            "cargo test --offline --locked --workspace",
            "cargo clippy --offline --locked --workspace --all-targets -- -D warnings",
            "python3 scripts/verify_gates.py",
        ):
            self.assertIn(command, commands)
        self.assertIn("Native-first", text)
        self.assertNotIn("构建与测试在 podman 容器", text.lower())
        for script in re.findall(r"\bpython3 ([\w./-]+\.py)\b", text):
            self.assertTrue((ROOT / script).is_file(), f"README.md: {script}")

    def test_local_links(self):
        for doc in (ROOT / "README.md", WEB / "README.md"):
            for path in re.findall(r"\]\(([^)#]+)", doc.read_text(encoding="utf-8")):
                if "://" not in path:
                    self.assertTrue((doc.parent / path).exists(), f"{doc}: {path}")

    def test_web_commands(self):
        package = json.loads((WEB / "package.json").read_text(encoding="utf-8"))
        text = (WEB / "README.md").read_text(encoding="utf-8")
        documented = set(re.findall(r"\bnpm run ([\w:-]+)", text))
        self.assertIn("npm ci", text)
        self.assertIn(package["engines"]["node"], text)
        self.assertEqual(documented - package["scripts"].keys(), set())
        for name in ("build", "typecheck", "test", "format:check", "test:visual:gate"):
            with self.subTest(script=name):
                self.assertIn(name, documented)
                self.assertIn(f'`{package["scripts"][name]}`', text, name)

    def test_visual_baseline(self):
        doc = (WEB / "README.md").read_text(encoding="utf-8")
        self.assertIn("qa/visual/baseline/", doc)
        self.assertNotIn("无快照基线", doc)
        self.assertTrue(any((WEB / "qa/visual/baseline").rglob("*.png")))


if __name__ == "__main__":
    unittest.main()
