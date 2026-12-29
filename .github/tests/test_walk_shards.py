#!/usr/bin/env python3
# The walk's split over machines (.github/walk-shards.py): nothing asked for
# is left out or walked twice.  Run: python3 -B .github/tests/test_walk_shards.py
import importlib.util
import os
import re
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
spec = importlib.util.spec_from_file_location("walk_shards", os.path.join(ROOT, ".github", "walk-shards.py"))
ws = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ws)

with open(os.path.join(ROOT, "app/tauri/src/walk.rs")) as f:
    WALK = f.read()


def names(const):
    body = WALK[WALK.index(f"const {const}"):]
    body = body[body.index("="):body.index("];")]
    return re.findall(r'"([a-z]+)"', body)


def walked(shards):
    return [s for x in shards for s in x["sections"].split(",")]


class Shards(unittest.TestCase):
    def test_every_section_of_the_walk_has_a_time(self):
        self.assertEqual(set(ws.SECONDS) | {"shell"}, set(names("SECTIONS")))

    def test_the_whole_walk_is_each_section_once(self):
        got = ws.shards("")
        self.assertEqual(len(got), ws.SHARDS)
        self.assertEqual(sorted(walked(got)), sorted(ws.SECONDS))

    def test_a_part_of_the_walk(self):
        got = ws.shards("shell,mail,git")
        self.assertEqual(sorted(walked(got)), ["git", "mail"])
        self.assertEqual(ws.shards("shell"), [{"shard": 1, "sections": "shell", "agent": True}])

    def test_the_agent_test_runs_once(self):
        for asked in ("", "shell", "mail,photos,movies,files"):
            self.assertEqual([x["agent"] for x in ws.shards(asked)].count(True), 1, asked)

    def test_what_a_section_needs_is_walked_with_it(self):
        needs = re.findall(r'\("([a-z]+)", "([a-z]+)"\)', WALK[WALK.index("const NEEDS"):].split("\n")[0])
        self.assertIn(("org", "home"), needs)
        self.assertEqual({s for pair in needs for s in pair}, {s for pair in ws.TOGETHER.items() for s in pair})
        for shard in ws.shards(""):
            have = shard["sections"].split(",")
            for section, needed in needs:
                if section in have:
                    self.assertIn(needed, have)

    def test_a_section_that_does_not_exist_is_refused(self):
        with self.assertRaises(SystemExit):
            ws.shards("mail,nothing")


if __name__ == "__main__":
    unittest.main()
