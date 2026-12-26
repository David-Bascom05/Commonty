#!/usr/bin/env python3
"""commonty-shapes, which draws STEP files on Linux, is built in one place,
core/shapes/build.sh: whatever makes the app for Linux calls it and takes the
program along, and nothing builds it in a way of its own.
Run: python3 -m unittest discover -s .github/tests -p 'test_shapes.py'"""
import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
CALL = "core/shapes/build.sh"


def jobs(text):
    """{name: its text} of a workflow"""
    body = text[text.index("\njobs:\n") + 7:]
    parts = re.split(r"(?m)^  ([A-Za-z0-9_-]+):\n", body)
    return dict(zip(parts[1::2], parts[2::2]))


def linux(job):
    return re.search(r"(?m)^    runs-on:.*(ubuntu|matrix)", job) is not None


def lacks(text):
    """The jobs that make the app for Linux without its program for STEP"""
    out = []
    for name, job in jobs(text).items():
        # comments build nothing
        job = re.sub(r"(?m)^\s*#.*\n", "", job)
        at = job.find("cargo tauri build")
        if at < 0 or not linux(job):
            continue
        call = job.find(f"{CALL} tauri/binaries")
        if not 0 <= call < at or "binaries/commonty-shapes" not in job:
            out.append(name)
    return out


class Shapes(unittest.TestCase):
    def test_every_app_for_linux_has_it(self):
        made = 0
        for w in sorted((ROOT / ".github/workflows").glob("*.yml")):
            text = w.read_text()
            self.assertEqual(lacks(text), [], w.name)
            made += sum("cargo tauri build" in j and linux(j) for j in jobs(text).values())
        self.assertGreaterEqual(made, 2, "package.yml and release.yml make one")

    def test_one_that_forgets_it_is_found(self):
        job = "\njobs:\n  app:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: |\n{}"
        build = "          cargo tauri build --config binaries/commonty-shapes\n"
        call = "          bash ../core/shapes/build.sh tauri/binaries\n"
        self.assertEqual(lacks(job.format(build)), ["app"])
        self.assertEqual(lacks(job.format("          # " + call.strip() + "\n" + build)), ["app"])
        self.assertEqual(lacks(job.format(build + call)), ["app"])
        self.assertEqual(lacks(job.format(call + build.replace("commonty-shapes", "x"))), ["app"])
        self.assertEqual(lacks(job.format(call + build)), [])

    def test_nobody_builds_it_another_way(self):
        for w in sorted((ROOT / ".github/workflows").glob("*.yml")):
            self.assertNotRegex(w.read_text(), r"shapes/(fetch\.sh|program)", w.name)

    def test_it_is_tried_when_it_changes(self):
        app = (ROOT / ".github/workflows/app.yml").read_text()
        step = next(s for s in app.split("\n      - ") if f"bash ../{CALL}" in s)
        self.assertIn("contains(needs.changes.outputs.linux, 'commonty-shapes')", step)
        self.assertNotIn("continue-on-error", step)

    def test_what_is_kept_is_mains_and_under_all_it_is_made_of(self):
        steps = (ROOT / ".github/workflows/app.yml").read_text().split("\n      - ")
        key = next(s for s in steps if "id: shapes\n" in s)
        for made_of in ("rustc -vV", "cargo -V", " fetch.sh ", " forgecad.patch ", " program/Cargo.toml ", " program/Cargo.lock "):
            self.assertIn(made_of, key)
        kept = [s for s in steps if "steps.shapes.outputs.key }}" in s]
        self.assertEqual(len(kept), 2)
        # another key's build is never taken for this one's
        self.assertNotIn("restore-keys", "".join(kept))
        self.assertIn("needs.changes.outputs.mode == 'cache' && github.ref == 'refs/heads/main'", kept[1])
        # only main's run that tests nothing may leave it out
        run = next(s for s in steps if f"bash ../{CALL}" in s)
        self.assertIn("!(env.MODE == 'cache' && steps.shapes-kept.outputs.cache-hit == 'true')", run)

    def test_it_is_tried_before_it_ships(self):
        lines = (ROOT / CALL).read_text().splitlines()
        tried = lines.index("cargo test --locked --release --features probe")
        self.assertIn("set -euo pipefail", lines)
        self.assertGreater(lines.index("cargo build --locked --release"), tried)


if __name__ == "__main__":
    unittest.main()
