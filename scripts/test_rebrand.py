"""Tests for `rebrand.py`: `python3 -m unittest scripts/test_rebrand.py`."""

from __future__ import annotations

import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import rebrand  # noqa: E402

RULES = rebrand.Rules(HERE.parent / ".github" / "rebrand.toml")


class KeptText(unittest.TestCase):
    def test_a_link_inside_another_kept_span_comes_back(self) -> None:
        # The rule for version notes runs to the end of the word, over the link's placeholder.
        for line in (
            '<link title="From Godot 4.0 to 4.3">https://example.org/from-godot-4-0/</link>\n',
            '<link title="WebXR with Godot 4">https://example.org/webxr-godot-4</link>\n',
        ):
            self.assertEqual(RULES.line(line), line)

    def test_names_beside_a_kept_link_are_still_renamed(self) -> None:
        self.assertEqual(
            RULES.line("Godot Engine, see https://godotengine.org/a\n"),  # rebrand: keep
            "Orbe, see https://godotengine.org/a\n",
        )


class LeftPlaceholders(unittest.TestCase):
    def check(self, text: str) -> int:
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "a.xml").write_bytes(text.encode())
            subprocess.run(["git", "init", "-q"], cwd=root, check=True)
            subprocess.run(["git", "add", "a.xml"], cwd=root, check=True)
            return rebrand.check(RULES, root)

    def test_check_reports_a_placeholder_left_in_a_file(self) -> None:
        self.assertEqual(self.check("<link>\0" + "0\0</link>\n"), 1)
        self.assertEqual(self.check("<link>https://example.org</link>\n"), 0)


if __name__ == "__main__":
    unittest.main()
