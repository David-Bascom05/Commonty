#!/usr/bin/env python3
# The public Git page (git.commonty.org) and the page a link opens get every
# file they ask for: from app/site/git.html and app/links-site/index.html on, each script, import, style, font and picture named by
# address is followed as a browser would, and has to be in what
# app/git-site.nix and app/links-site.nix pack.
#   python3 -B .github/tests/test_git_site.py
import posixpath
import re
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
START = "site/git.html"
PACK = re.compile(r"cp (?:-r )?\$\{\./([^}]+)\} \$out/(\S+)")
ASKS = {
    ".html": re.compile(r"""(?:src|href)=["'](/_/[^"'#?]+)"""),
    ".css": re.compile(r"""url\(\s*["']?([^"')#?]+)|@import\s+["']([^"']+)"""),
    # import "x", import a from "x", export a from "x", import("x"), script("x") (app/links-site/page.js), new URL("x", import.meta.url)
    ".js": re.compile(r"""^\s*import\s*["']([^"'\n]+)["']|^\s*(?:import|export)\b[^;"'()=]*?\bfrom\s*["']([^"'\n]+)["']"""
                      r"""|\b(?:import|script)\(\s*["'`]([^"'`\n]+)["'`]|\bnew URL\(\s*["']([^"'\n]+)["']\s*,\s*import\.meta\.url""", re.M),
}


def site(root=ROOT, pack="git-site.nix", start=START):
    """What the page reaches, each with who asks for it, and what of it is not packed"""
    packs = [(to, root / "app" / src) for src, to in PACK.findall((root / "app" / pack).read_text())]

    def packed(path):
        for to, src in packs:
            if path == to:
                return src
            if path.startswith(to + "/"):
                return src / path[len(to) + 1:]
        return None

    reached, missing, todo = {}, [], [(start, "")]
    while todo:
        path, by = todo.pop()
        if path in reached:
            continue
        reached[path] = by
        file = packed(path)
        if file is None or not file.is_file():
            missing.append(f"{path}, asked for by {by}")
            # what it asks for in turn is said in the same run
            file = root / "app/web" / path
            if not file.is_file():
                continue
        asks = ASKS.get(file.suffix)
        for found in asks.finditer(file.read_text()) if asks else ():
            ask = next(g for g in found.groups() if g)
            if ask.startswith("/_/"):
                todo.append((ask[3:], path))
            elif not re.match(r"[a-z]+:|/|#", ask):
                todo.append((posixpath.normpath(posixpath.join(posixpath.dirname(path), ask)), path))
    return reached, sorted(missing)


class GitSite(unittest.TestCase):
    def test_every_file_the_page_reaches_is_packed(self):
        reached, missing = site()
        # it did follow the page: its script, a screen, the kit, a font
        for path in ("site/public.js", "screens/git/git.js", "kit/kit.css", "fonts/PublicSans.woff2"):
            self.assertIn(path, reached)
        self.assertEqual(missing, [], "\nnot in what app/git-site.nix packs: add a cp there\n" + "\n".join(missing))

    def test_the_page_a_link_opens_has_its_files_too(self):
        # its index.html is at the top too (app/links-site.nix)
        reached, missing = site(pack="links-site.nix", start="site/index.html")
        for path in ("site/page.js", "site/save.js", "site/ask.js", "site/letters.css", "kit/field.js", "shared/kit/kinds.js", "kit/kit.css", "fonts/PublicSans.woff2"):
            self.assertIn(path, reached)
        self.assertEqual(missing, [], "\nnot in what app/links-site.nix packs: add a cp there\n" + "\n".join(missing))

    def test_a_file_left_out_is_named_with_who_asks_for_it(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            for name, text in {
                "app/git-site.nix": "  cp -r ${./web/kit} $out/kit\n  cp -r ${./site} $out/site\n",
                "app/site/git.html": '<script type="module" src="/_/site/git.js"></script><link href="/_/app.css">',
                "app/site/git.js": 'import {\n  a,\n} from "../kit/a.js";\nexport const Q = "b[href]";\nconst l = () => import("../shared/late.js");',
                "app/web/kit/a.js": 'import "./gone.js";',
                "app/web/app.css": "",
                "app/web/shared/late.js": 'export { b } from "./b.js";',
                "app/web/shared/b.js": "",
            }.items():
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).write_text(text)
            self.assertEqual(site(root)[1], [
                "app.css, asked for by site/git.html", "kit/gone.js, asked for by kit/a.js",
                "shared/b.js, asked for by shared/late.js", "shared/late.js, asked for by site/git.js"])


if __name__ == "__main__":
    unittest.main()
