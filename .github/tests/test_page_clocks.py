#!/usr/bin/env python3
"""A page test (*.test.mjs) holds no work to the clock on the wall: on a busy
machine the same work takes many times as long, and the test is red for no
fault of the page's. What must not grow is counted (steps, items, calls), or
held to the processor's own time: process.cpuUsage().
Run: python3 -m unittest discover -s .github/tests -p 'test_page_clocks.py'"""
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
CLOCK = re.compile(r"\bperformance\.now\(|\bDate\.now\(|\bnew Date\(\)|\bprocess\.hrtime\b|\bconsole\.time\(")
# how often each read it when the rule came: a number may only fall
HAD = {
    "tests/web/computers.test.mjs": 3,
    "tests/web/drawings.test.mjs": 2,
    "tests/web/kicad.test.mjs": 6,
    "tests/web/markdown.test.mjs": 4,
    "tests/web/objs.test.mjs": 3,
    "tests/web/pictures.test.mjs": 7,
    "tests/web/preview.test.mjs": 4,
    "tests/web/robots.test.mjs": 3,
}


def readings(text):
    return len(CLOCK.findall(re.sub(r"(?m)^\s*//.*$", "", text)))


class PageClocks(unittest.TestCase):
    def test_none_reads_the_clock_more_than_it_did(self):
        now = {str(p.relative_to(ROOT)): readings(p.read_text())
               for top in ("app", "tests") for p in (ROOT / top).rglob("*.test.mjs") if "node_modules" not in p.parts}
        self.assertGreater(len(now), 30)
        more = [f"{f}: {n}, was {HAD.get(f, 0)}" for f, n in sorted(now.items()) if n > HAD.get(f, 0)]
        self.assertEqual(more, [], "count the work, or hold it to process.cpuUsage(): the clock on the wall runs on while a busy machine does other work")

    def test_a_clock_is_seen(self):
        self.assertEqual(readings("const t = performance.now();\nassert.ok(Date.now() - t < 5);\n// performance.now()\n"), 2)
        self.assertEqual(readings("const t = process.cpuUsage(); const d = new Date(0);"), 0)


if __name__ == "__main__":
    unittest.main()
