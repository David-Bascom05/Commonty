#!/usr/bin/env python3
# The wall in the window's page code (docs/design/layers.md; the Rust side is layers.py): the same
# direction, app -> shared -> kit, never back.
#   - a screen of one app never imports a screen of another app
#   - what is shared (app/web/shared/<name>) imports the kit (its parts in shared/kit too), vendored libraries and itself, and no app,
#     not the shell (app.js, space.js, apps.js): it is handed what it shows and what it may do
# The apps that still import one another are in STILL, and that list only gets shorter.
#   python3 -B .github/tests/test_web_layers.py
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WEB = ROOT / "app" / "web"

# the apps: a folder of screens each. settings, signin and the page's shell files are the shell's
APPS = {"computers", "images", "files", "games", "git", "mail", "movies", "pages", "passwords", "photos"}

# (importing app, imported folder): what still crosses. Take one out with the change that takes the
# import out; never add one
STILL = {
    ("movies", "photos"),    # the film player is Photos' (video.js)
    ("pages", "photos"),     # Pages embeds a photo through Photos' addresses
    ("passwords", "signin"), # the lock card
}

# what a shared part takes from another shared part, always this way round
USES = {("editor", "emoji")}
# a shared part that still reaches into the shell: only ever fewer
STILL_SHELL = {("editor", "app.js")}

IMPORT = re.compile(r"""(?:^|\n)\s*(?:import|export)\b[^;'"]*?\bfrom\s*["']([^"']+)["']|import\(\s*["']([^"']+)["']\s*\)|(?:^|\n)\s*import\s*["']([^"']+)["']""")


def imports(path):
    text = path.read_text(encoding="utf-8")
    for m in IMPORT.finditer(text):
        spec = m.group(1) or m.group(2) or m.group(3)
        if spec.startswith("."):
            yield (path.parent / spec).resolve()


class WebLayers(unittest.TestCase):
    def test_no_app_imports_another(self):
        found = set()
        for app in sorted(APPS):
            for f in (WEB / "screens" / app).rglob("*.js"):
                for target in imports(f):
                    try:
                        rel = target.relative_to(WEB / "screens")
                    except ValueError:
                        continue
                    other = rel.parts[0]
                    if other != app and (other in APPS or other == "signin"):
                        found.add((app, other))
        self.assertEqual(sorted(found - STILL), [], "an app imports another app: share it (app/web/shared/<name>) and hand it what it needs")
        self.assertEqual(sorted(STILL - found), [], "no longer imported: take it out of STILL")

    def test_shared_imports_the_kit_and_no_app(self):
        shared, shell = WEB / "shared", set()
        for f in sorted(shared.rglob("*.js")):
            mine = f.relative_to(shared).parts[0]
            for target in imports(f):
                ok = False
                for allowed in (WEB / "kit", WEB / "vendor", shared / "kit", shared / mine, *(shared / to for of, to in USES if of == mine)):
                    try:
                        target.relative_to(allowed)
                        ok = True
                    except ValueError:
                        pass
                if not ok and (mine, target.name) in STILL_SHELL and target.parent == WEB:
                    shell.add((mine, target.name))
                    continue
                self.assertTrue(ok, f"{f.relative_to(ROOT)} imports {target.relative_to(WEB) if WEB in target.parents else target}: shared code uses the kit and itself, and is handed the rest")
        self.assertEqual(shell, STILL_SHELL, "no longer imported: take it out of STILL_SHELL")

    def test_shared_css_reaches_only_itself(self):
        for f in sorted((WEB / "shared").rglob("*.css")):
            name = f.relative_to(WEB / "shared").parts[0]
            for rule in re.findall(r"(?m)^([^\s@/}][^{]*)\{", f.read_text(encoding="utf-8")):
                # a comma inside :is(...) parts no selector
                for sel in re.split(r",(?![^()]*\))", rule):
                    sel = sel.strip()
                    own = {"links.css": ".lk-", "pdf": ".pdfv", "photo": ".ph-", "editor": (".editor", ".pemo", ".etext", ".epic", ".eview")}.get(name, "." + name)
                    # :is(a, b) at the start: each of them
                    first = re.match(r":is\(([^()]*)\)", sel)
                    for one in (first[1].split(",") if first else [sel]):
                        self.assertTrue(one.strip().startswith(own), f"{f.name}: {sel!r} is not under the viewer's own class")


if __name__ == "__main__":
    unittest.main()
