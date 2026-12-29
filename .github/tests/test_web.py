#!/usr/bin/env python3
# The window's own scripts, tested with node on a stand-in for the page.
#   python3 -B .github/tests/test_web.py
import json
import re
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# What a screen may not add, and what to do instead. A real exception says
# why in a comment on its line. What stood when the kit came is counted, a file
# each, in web_had/, one JSON file a folder (app/web/screens/git is in
# web-screens-git.json), so two apps' changes never meet in one file: a count
# is lowered when it falls, never raised
DECLARED = r":(?=[^;{}]*[;}])[^;{}]*?"
RULES = {
    # `catch {}`, `.catch(() => {})`, `, () => null)`. The engine's own are
    # among the recent errors whoever drops them (app.js, invoke)
    "dropped": ("*.js", re.compile(r"catch\s*(\(\w*\))?\s*\{\s*\}|(\.catch\(|, )\(\w*\) => (\{\s*\}|null|undefined|\[\])\)"),
                "an error dropped without a word: show it"),
    "made": ("*.js", re.compile(r"""el\("(button|input|select|textarea|dialog)\""""),
             "a control made by hand: c-button, c-field, c-select, c-check, c-search or another of app/web/kit"),
    "colour": ("*.css", re.compile(DECLARED + r"(#[0-9a-fA-F]{3,8}\b|\b(rgb|hsl)a?\()"), "a colour of its own: one of kit.css (var(--ink), var(--panel), ...)"),
    # `x ${kindOf(t)}`, `x ${b.state}`: what it says may be another screen's name
    "worked": ("*.js", re.compile(r"className(?::|\s*=)\s*`(?:[^`$]*\s)?\$\{[\w.]*(?:\w\(|\w\.\w)[^}\"'?]*\}(?=[\s`])"),
               "a style name made of what something says: dataset, or a prefix of its own (`cp-${...}`)"),
    "size": ("*.css", re.compile(r"\bfont(-size)?\s*" + DECLARED + r"\d(px|r?em)"), "a font size of its own: one of kit.css (var(--t), var(--t-sm), ...)"),
}
# the window's own questions: the dialog plugin answers them with a promise, which is always true
ASKS = re.compile(r"(?<![\w.$-])(?:(?:window|globalThis|self)\s*\??\.\s*)?(?:confirm|alert|prompt)\s*(?:\?\.)?\s*\(")
HAD = ".github/tests/web_had"
# until 2026-12-26 all the counts in one file
ONCE = ".github/tests/web_had.json"


def counted_in(name):
    """The file with the counts of a screen's file"""
    return f"{HAD}/{name.rsplit('/', 1)[0].removeprefix('app/').replace('/', '-')}.json"


def had(root=ROOT):
    """{rule: {file: count}} of every folder's counts, and what is wrong with them"""
    out, wrong = {rule: {} for rule in RULES}, []
    for path in sorted((root / HAD).glob("*.json")):
        here = path.relative_to(root).as_posix()
        for rule, files in json.loads(path.read_text()).items():
            for name, n in files.items():
                if rule not in RULES:
                    wrong.append(f"{here}: no rule is called {rule}")
                elif counted_in(name) != here:
                    wrong.append(f"{here}: {name} is counted in {counted_in(name)}")
                else:
                    out[rule][name] = n
    return out, wrong


def moved(root=ROOT):
    """What a change that still brings the one file of before has to do; "" without it"""
    if not (root / ONCE).exists():
        return ""
    now, lower = had(root)[0], []
    try:
        for rule, files in json.loads((root / ONCE).read_text()).items():
            lower += [f"  {counted_in(name)}: {rule}, {name}: {n} (now {now[rule][name]})"
                      for name, n in files.items() if n < now.get(rule, {}).get(name, 0)]
    except ValueError:
        lower = ["  (it does not read as JSON: a merge left its marks in it)"]
    return (f"{ONCE} is gone: each folder's counts are in a file of its own, {HAD}/<folder>.json.\n"
            f"1. git rm -f {ONCE}\n"
            "2. lower the counts your change made fall, and no others:\n"
            + ("\n".join(lower) or "  none is lower than what is counted now: nothing to do") + "\n"
            "Nothing else in it is needed: a count is never raised.")


# Names one screen styles wherever they stand and others use too, meaning the
# same by them, from before this was looked at: fewer, never more
SHARED = {"check-number", "files", "grow", "locked", "quiet", "state-word"}
ALONE = re.compile(r"\.([\w-]+)(?:::?[\w-]+(?:\([^)]*\))?|\[[^\]]*\])*")

IMPORT = re.compile(r"""^(?:import|export)\b(?:[^;"'()]*\bfrom)?\s*["'](\.[^"']+)["']""", re.M)


def count(rule, text):
    return sum(1 for line in text.split("\n") if "/*" not in line and "//" not in re.sub(r"\w://", "", line) for _ in RULES[rule][1].finditer(line))


# the screens' own files: not the kit, what others wrote, or the tests
def screens(pattern):
    for top in ("app/web", "app/site", "app/links-site"):
        for path in sorted((ROOT / top).rglob(pattern)):
            name = path.relative_to(ROOT).as_posix()
            if "/vendor/" not in name and "/kit/" not in name:
                yield name, path.read_text()


# the style names that more than one screen means something by: one of them
# styles it with nothing around it (`.mail { }`), so it holds on every screen
def shared(files):
    styled, used = {}, {}
    for name, text in files:
        at = name.split("/screens/")[1].split("/")[0].split(".")[0]
        if name.endswith(".css"):
            for selectors in re.findall(r"([^{}]+)\{", re.sub(r"/\*.*?\*/", "", text, flags=re.S)):
                for m in filter(None, (ALONE.fullmatch(s.strip()) for s in selectors.split(","))):
                    styled.setdefault(m[1], set()).add(at)
        else:
            for words in re.findall(r"""className(?::|\s*=)\s*["`]([^"`]*)["`]""", text):
                for word in re.sub(r"\S*\$\{[^}]*\}\S*", " ", words).split():
                    used.setdefault(word, set()).add(at)
    return {n for n, by in styled.items() if len(by | used.get(n, set())) > 1}


# the scripts the window reads before its first screen: app.js and all it
# imports, but not what it asks for later, import("...")
def at_start():
    seen, todo = set(), [ROOT / "app/web/app.js"]
    while todo:
        path = todo.pop()
        if path not in seen:
            seen.add(path)
            todo += [(path.parent / m).resolve() for m in IMPORT.findall(path.read_text())]
    return seen


def scripts_tests():
    """The *.test.mjs under tests/ that test_the_windows_scripts runs"""
    found = [t.relative_to(ROOT).as_posix() for d in ("tests/kit", "tests/movies", "tests/web") for t in sorted((ROOT / d).rglob("*.test.mjs"))]
    assert found, "no test found"
    return found


class Web(unittest.TestCase):
    # a test in another folder; open changes also bring some for files that are
    # found (each had its own until 2026-12-26), which run below already
    def run_node(self, test):
        if test not in scripts_tests():
            r = subprocess.run(["node", "--test", test], cwd=ROOT, capture_output=True, text=True, timeout=60)
            self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    # every one there is, found: a new one needs no line here. The guides'
    # (guide.test.mjs) too, which test_guide.py runs alone as well
    def test_the_windows_scripts(self):
        r = subprocess.run(["node", "--test", *scripts_tests()], cwd=ROOT, capture_output=True, text=True, timeout=180)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_the_start_reads_no_late_part(self):
        kit = ROOT / "app/web/kit"
        late = {kit / m for m in ("late.js", "menu.js", "layer.js")}
        late |= {(kit / m).resolve() for m in IMPORT.findall((kit / "late.js").read_text())}
        read = at_start()
        self.assertIn(kit / "button.js", read)
        self.assertIn(kit / "select.js", late)
        self.assertEqual(sorted(p.name for p in late & read), [], "read before login: leave it to kit/late.js, or import() it when it is needed")

    def test_a_screen_adds_nothing_the_kit_has(self):
        for rule, bad, good in (
            ("dropped", ["try { a(); } catch {}", "try { a(); } catch (e) { }", "a().catch(() => {});", "a().catch(() => null);", "a().then(b, () => {});"],
             ["a().catch(fail);", "try { a(); } catch { /* no clipboard here */ }", "a().catch(() => {}); // the pointer is gone"]),
            ("made", ['el("button", { text: "Go" })', 'x(el("input", {}))'], ['el("c-button", { label: "Go" })', 'el("button", {}) // a whole card']),
            ("colour", [".a { color: #E9EDF2; }", ".a { box-shadow: 0 1px 2px rgba(0, 0, 0, .3); }", "  background: #fff;"],
             [".a { color: var(--ink); }", "#add:hover { color: var(--ink); }", ".a { color: #fff; } /* on a picture */"]),
            ("worked", ["s.className = `fv-stage ${kindOf(t.name)}`;", "className: `word ${b.state}`"],
             ["className: `cp-${b.state}`", "className: `row${b.on ? \" on\" : \"\"}`", "className: `btn ${cls}`"]),
            ("size", [".a { font-size: 13px; }", ".a { font: 600 14px var(--sans); }"], [".a { font-size: var(--t-sm); }", ".a { font: 600 var(--t)/1.4 var(--sans); }", ".a { height: 14px; }"]),
        ):
            for line in bad:
                self.assertEqual(count(rule, line), 1, line)
            for line in good:
                self.assertEqual(count(rule, line), 0, line)
        self.assertEqual(moved(), "", "\n" + moved())
        before, wrong = had()
        self.assertEqual(wrong, [], "\n" + "\n".join(wrong))
        more = []
        for rule, (pattern, _, instead) in RULES.items():
            for name, text in screens(pattern):
                now, was = count(rule, text), before[rule].get(name, 0)
                if now > was:
                    more.append(f"{name}: {now}, {was} before ({counted_in(name)}). {instead}, or say why in a comment on its line")
        self.assertEqual(more, [], "\n" + "\n".join(more))

    def test_no_two_screens_share_a_style_name(self):
        mail, files = ("app/web/screens/mail/mail.css", ".x, .mail:hover { }"), "app/web/screens/files/view.js"
        self.assertEqual(shared([mail, (files, 'el("div", { className: "stage mail" })')]), {"mail"})
        self.assertEqual(shared([mail, ("app/web/screens/files/files.css", ".mail { }")]), {"mail"})
        self.assertEqual(shared([mail, (files, 'el("div", { className: "fv-mail" })'), ("app/web/screens/files/files.css", ".fv .mail { }")]), set())
        now = shared([f for pattern in ("*.css", "*.js") for f in screens(pattern) if "/screens/" in f[0]])
        self.assertEqual(sorted(now - SHARED), [], "a name that another screen styles for itself: give it one of its own")
        self.assertEqual(sorted(SHARED - now), [], "shared no longer: take it out of SHARED")

    def test_the_one_file_of_before_says_where_its_counts_went(self):
        with tempfile.TemporaryDirectory() as d:
            root, git, pages = Path(d), "app/web/screens/git/git.js", "app/web/screens/pages/pages.js"
            for name, n in ((git, 9), (pages, 4)):
                (root / counted_in(name)).parent.mkdir(parents=True, exist_ok=True)
                (root / counted_in(name)).write_text(json.dumps({"made": {name: n}}))
            self.assertEqual(moved(root), "")
            # lowered by the change; stale, and so higher than now; never counted
            (root / ONCE).write_text(json.dumps({"made": {git: 7, pages: 6, "app/web/x.js": 1}}))
            said = moved(root)
            self.assertIn(f"{HAD}/web-screens-git.json: made, {git}: 7 (now 9)", said)
            self.assertNotIn(pages, said)
            self.assertNotIn("x.js", said)
            (root / ONCE).write_text("<<<<<<< HEAD")
            self.assertIn("a merge left its marks", moved(root))
            # a count in another folder's file counts for nothing
            (root / HAD / "web-screens-git.json").write_text(json.dumps({"made": {pages: 50}}))
            self.assertEqual(had(root)[0]["made"], {pages: 4})
            self.assertEqual(len(had(root)[1]), 1)

    def test_sizes_are_watched_by_the_kit(self):
        # a page that acts while sizes are told is told of it as an error, on a
        # busy machine and seldom: app/web/kit/sizes.js acts a frame later
        bare = [str(p.relative_to(ROOT)) for p in (ROOT / "app/web").rglob("*") if p.suffix in (".js", ".mjs", ".html") and "vendor" not in p.parts
                and p.name != "sizes.js" and not p.name.endswith(".test.mjs") and re.search(r"\bnew\s+(?:\w+\.)?ResizeObserver\b|=\s*(?:\w+\.)?ResizeObserver\b", p.read_text())]
        self.assertEqual(bare, [], "watch sizes with watchSizes of app/web/kit/sizes.js")

    def test_no_popover_of_the_browsers_own(self):
        # the web view of an Android phone that has not updated it (before
        # Chrome 114) knows none: a hidden one is an ordinary box there
        own = re.compile(r"\bpopover=|\.(toggle|show|hide)Popover\b|:popover-open")
        files = subprocess.run(["git", "ls-files", "app/web/*.html", "app/web/*.js", "app/web/*.css"], cwd=ROOT, capture_output=True, text=True, check=True).stdout.split()
        self.assertEqual([f for f in files if "/vendor/" not in f and own.search((ROOT / f).read_text())], [])

    def test_questions_are_the_kits(self):
        for bad in ('if (!confirm("Go?")) return;', 'window.confirm("Go?")', "alert(1)", 'const n = window.prompt("Name")', "globalThis.alert (x)"):
            self.assertRegex(bad, ASKS)
        for good in ("confirmPopup({ title })", "x.confirm(1)", "app-confirm(1)", 'el("c-prompt")', "askConfirm(y)"):
            self.assertNotRegex(good, ASKS)
        found = []
        for path in sorted((ROOT / "app/web").rglob("*")):
            name = path.relative_to(ROOT).as_posix()
            if path.suffix not in (".js", ".mjs", ".html") or "/vendor/" in name or name.endswith(".test.mjs"):
                continue
            for n, line in enumerate(path.read_text().split("\n"), 1):
                if ASKS.search(re.sub(r"(^|\s)//.*", "", line)):
                    found.append(f"{name}:{n}: ask with confirmPopup (kit/popup.js), or say it with toast")
        self.assertEqual(found, [], "\n" + "\n".join(found))

    def test_the_extensions_finder_of_login_fields(self):
        self.run_node("tests/extension/find.test.mjs")
        self.run_node("tests/extension/details.test.mjs")
        self.run_node("tests/extension/ownframe.test.mjs")


if __name__ == "__main__":
    unittest.main()
