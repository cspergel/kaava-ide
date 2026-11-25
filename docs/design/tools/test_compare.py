"""Tests of compare.py's checks (plan Task 16). Run: python -m unittest docs/design/tools/test_compare.py"""
import sys
import unittest
from pathlib import Path

from PIL import Image, ImageDraw

sys.path.insert(0, str(Path(__file__).resolve().parent))
import compare  # noqa: E402


class ZoneCheck(unittest.TestCase):
    def test_passes_at_exactly_one_pixel_and_fails_at_two(self):
        self.assertTrue(compare.zone_ok(48, 48))
        self.assertTrue(compare.zone_ok(49, 48))
        self.assertTrue(compare.zone_ok(47, 48))
        self.assertTrue(compare.zone_ok(48.0, 49.0))
        self.assertFalse(compare.zone_ok(50, 48))
        self.assertFalse(compare.zone_ok(46, 48))
        self.assertFalse(compare.zone_ok(49.01, 48))

    def test_a_zone_absent_in_both_matches_and_in_one_does_not(self):
        self.assertTrue(compare.zone_ok(None, None))
        self.assertFalse(compare.zone_ok(None, 284))
        self.assertFalse(compare.zone_ok(284, None))


class ColourSampler(unittest.TestCase):
    def test_the_flat_colour_of_a_region_with_text_in_it(self):
        flat, ink = (14, 22, 40), (240, 212, 140)
        img = Image.new("RGB", (200, 60), flat)
        d = ImageDraw.Draw(img)
        # A bold line of "text": strokes covering a good share of the box, which would pull a mean.
        for x in range(10, 190, 6):
            d.rectangle((x, 15, x + 2, 45), fill=ink)
        self.assertEqual(compare.flat_colour(img, (0, 0, 200, 60)), flat)
        # The mean is far off the flat colour, so a mean would fail the same check.
        pixels = list(img.get_flattened_data() if hasattr(img, "get_flattened_data") else img.getdata())
        mean = tuple(round(sum(p[i] for p in pixels) / len(pixels)) for i in range(3))
        self.assertFalse(compare.colour_ok(mean, flat))
        self.assertTrue(compare.colour_ok(compare.flat_colour(img, (0, 0, 200, 60)), flat))

    def test_only_the_box_is_sampled(self):
        img = Image.new("RGB", (100, 100), (255, 255, 255))
        ImageDraw.Draw(img).rectangle((50, 0, 99, 99), fill=(10, 20, 30))
        self.assertEqual(compare.flat_colour(img, (50, 0, 100, 100)), (10, 20, 30))
        self.assertEqual(compare.flat_colour(img, (0, 0, 50, 100)), (255, 255, 255))

    def test_delta_e_at_the_tolerance(self):
        self.assertEqual(compare.delta_e((10, 20, 30), (10, 20, 30)), 0)
        self.assertTrue(compare.colour_ok((128, 128, 128), (129, 129, 129)))  # about 0.4
        self.assertFalse(compare.colour_ok((128, 128, 128), (134, 128, 128)))  # about 3.5
        # The tolerance itself counts as a match.
        a, b = (100, 100, 100), (100, 100, 101)
        self.assertTrue(compare.colour_ok(a, b, tolerance=compare.delta_e(a, b)))
        self.assertFalse(compare.colour_ok(a, b, tolerance=compare.delta_e(a, b) - 1e-9))


class History(unittest.TestCase):
    def test_appends_and_never_rewrites_an_earlier_run(self):
        first = {"commit": "aaa", "date": "2026-11-24 10:00", "counts": {"layout": [1, 2], "colour": [3, 4], "states": [5, 13]}}
        history = [first]
        snapshot = [dict(h) for h in history]
        again = {"commit": "aaa", "date": "2026-11-24 11:00", "counts": {"layout": [2, 2], "colour": [4, 4], "states": [6, 13]}}
        out = compare.append_history(history, again)
        self.assertEqual(out, [first, again])
        self.assertEqual(out[0], snapshot[0], "the earlier run, as it was")
        self.assertEqual(history, snapshot, "the list given is not changed")
        again["counts"]["layout"][0] = 99
        self.assertEqual(out[1]["commit"], "aaa")


class States(unittest.TestCase):
    def test_a_state_the_app_lacks_is_not_built_not_failed(self):
        states = [("a", "", {"layout": "agents"}), ("b", "x=1", None)]
        self.assertEqual(compare.state_list(states), [("a", "built"), ("b", "not built")])
        listed = dict(compare.state_list())
        self.assertEqual(len(listed), 13, "every screenshot of the prototype")
        self.assertEqual(sum(v == "built" for v in listed.values()), 7, "Customize open at its layouts was added in the second polish pass")
        self.assertEqual(listed["customize-layout"], "built")
        self.assertEqual(set(listed.values()), {"built", "not built"})

    def test_counts_are_words_never_percentages(self):
        line = compare.counts_line({"layout": [11, 12], "colour": [9, 10], "states": [6, 13]})
        self.assertEqual(line, "Layout 11 of 12 · Colour 9 of 10 · States 6 of 13 built")
        page = compare.render_page([{"name": "s01-agents", "status": "built", "checks": {"layout": [{"check": "top bar height", "app": 48, "prototype": 48, "ok": True}], "colour": []}},
                                    {"name": "s01-dev", "status": "not built"}],
                                   {"layout": [1, 1], "colour": [0, 0], "states": [1, 2]}, [], None)
        self.assertNotIn("%", page.split("<style>")[0] + page.split("</style>")[1].split("<script>")[0])
        self.assertIn("not built in the app yet", page)

    def test_the_fit_count_follows_when_a_run_has_it(self):
        c = {"layout": [11, 12], "colour": [9, 10], "states": [7, 13], "fit": [8, 9]}
        self.assertEqual(compare.counts_line(c), "Layout 11 of 12 · Colour 9 of 10 · States 7 of 13 built · Fit 8 of 9")
        fit = [{"size": "640x400", "check": "Customize", "box": {"left": 600, "width": 36}, "ok": False}]
        page = compare.render_page([], c, [], None, fit)
        self.assertIn("Small windows", page)
        self.assertIn("cut off", page)


class Fit(unittest.TestCase):
    """The small-window check: the 640 px header, where Customize ran under the rail."""
    # 640x400: the header's room, from the work column's left edge (56, after the collapsed sidebar)
    # to the header's right edge (564; the slim rail starts at 580).
    work = {"left": 56, "width": 508}

    def test_a_control_whole_in_the_room_fits(self):
        self.assertTrue(compare.fits({"left": 528, "width": 36}, self.work))  # Customize, icon only, flush right
        self.assertTrue(compare.fits({"left": 66, "width": 150}, self.work))  # the project name, bleeding into the padding
        self.assertTrue(compare.fits({"left": 528.4, "width": 36}, self.work), "within half a pixel")

    def test_a_control_past_the_header_or_under_the_sidebar_does_not_fit(self):
        # The bug, as measured at 008bf9a: Customize with its word, 15 px past the header, cut off at the rail.
        self.assertFalse(compare.fits({"left": 465.6, "width": 113.6}, self.work))
        self.assertFalse(compare.fits({"left": 529, "width": 36}, self.work))
        self.assertFalse(compare.fits({"left": 50, "width": 100}, self.work), "under the sidebar")

    def test_a_control_squeezed_to_nothing_or_missing_does_not_fit(self):
        self.assertFalse(compare.fits({"left": 72, "width": 12}, self.work))
        self.assertFalse(compare.fits(None, self.work))
        self.assertFalse(compare.fits({"left": 72, "width": 40}, None))


if __name__ == "__main__":
    unittest.main()
