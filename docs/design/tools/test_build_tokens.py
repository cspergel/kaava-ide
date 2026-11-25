"""Tests for build_tokens.py's app copy: only the tokens the app's CSS and TS name are emitted.

Run (from the repo root): python -m unittest docs/design/tools/test_build_tokens.py
"""
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_tokens  # noqa: E402


class Referenced(unittest.TestCase):
    def test_names_in_css_ts_tsx_and_html_count_and_tests_and_generated_files_do_not(self):
        with tempfile.TemporaryDirectory() as d:
            src = Path(d)
            (src / "ui").mkdir()
            (src / "design").mkdir()
            (src / "ui" / "a.css").write_text(".a { color: var(--k-text-primary); }", encoding="utf-8")
            (src / "ui" / "b.tsx").write_text("const s = 'var(--k-space-4)';", encoding="utf-8")
            (src / "ui" / "c.test.ts").write_text("'--k-text-muted'", encoding="utf-8")
            (src / "design" / "tokens.css").write_text("--k-space-0: 0;", encoding="utf-8")
            (src / "index.html").write_text('<div style="gap: var(--k-fs-xs)"></div>', encoding="utf-8")
            (src / "notes.md").write_text("--k-fs-sm", encoding="utf-8")
            got = build_tokens.referenced(src, not_uses={src / "design" / "tokens.css"})
            self.assertEqual(got, {"--k-text-primary", "--k-space-4", "--k-fs-xs"})


class AppCopy(unittest.TestCase):
    def test_an_unused_token_is_not_emitted_and_a_used_one_is_in_every_block(self):
        css = build_tokens.build_css({"--k-text-primary", "--k-space-4", "--k-dur-base"})
        self.assertNotIn("--k-text-muted:", css)
        self.assertNotIn("--k-space-0:", css)
        self.assertNotIn("--k-dur-fast", css)
        # The dark block, the light block, and auto's light block.
        self.assertEqual(css.count("--k-text-primary:"), 3)
        self.assertEqual(css.count("--k-space-4:"), 1)
        self.assertIn(":root { --k-dur-base: 0ms; }", css)

    def test_the_full_copy_keeps_every_token(self):
        full = build_tokens.build_css()
        for name in ("--k-text-muted:", "--k-space-0:", "--k-term-bright-white:", "--k-dur-fast: 0ms;"):
            self.assertIn(name, full)

    def test_the_contrast_report_still_checks_every_token(self):
        text, fails = build_tokens.report()
        self.assertEqual(fails, 0)
        self.assertIn("status.review", text, "status.review: a token the app does not use, still checked")


if __name__ == "__main__":
    unittest.main()
