#!/usr/bin/env python3
# The window's own scripts, tested with node on a stand-in for the page.
#   python3 -B .github/tests/test_web.py
import json
import re
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# What a screen may not add, and what to do instead. A real exception says
# why in a comment on its line. What stood when the kit came is counted, a file
# each, in web_had.json: a count is lowered when it falls, never raised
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
HAD = json.loads((ROOT / ".github/tests/web_had.json").read_text())

# Names one screen styles wherever they stand and others use too, meaning the
# same by them, from before this was looked at: fewer, never more
SHARED = {"bucket-line", "check-number", "files", "grow", "locked", "quiet", "settings", "state-word"}
ALONE = re.compile(r"\.([\w-]+)(?:::?[\w-]+(?:\([^)]*\))?|\[[^\]]*\])*")

IMPORT = re.compile(r"""^(?:import|export)\b(?:[^;"'()]*\bfrom)?\s*["'](\.[^"']+)["']""", re.M)


def count(rule, text):
    return sum(1 for line in text.split("\n") if "/*" not in line and "//" not in re.sub(r"\w://", "", line) for _ in RULES[rule][1].finditer(line))


# the screens' own files: not the kit, what others wrote, or the tests
def screens(pattern):
    for top in ("app/web", "app/site"):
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


class Web(unittest.TestCase):
    def run_node(self, test):
        r = subprocess.run(["node", "--test", test], cwd=ROOT, capture_output=True, text=True, timeout=60)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_the_kits_parts(self):
        for test in sorted((ROOT / "tests/kit").glob("*.test.mjs")):
            self.run_node(test.relative_to(ROOT).as_posix())

    def test_the_film_player(self):
        self.run_node("tests/movies/player.test.mjs")

    def test_the_example_screen(self):
        self.run_node("tests/web/example_screen.test.mjs")

    def test_the_photos_editor(self):
        self.run_node("tests/web/photos_editor.test.mjs")

    def test_the_photos_filters(self):
        self.run_node("tests/web/photos_filters.test.mjs")

    def test_marking_up_a_photo(self):
        self.run_node("tests/web/photos_markup.test.mjs")

    def test_the_photos_map_kept_between_visits(self):
        self.run_node("tests/web/photos_map.test.mjs")

    def test_markdown_from_anyone(self):
        self.run_node("tests/web/markdown.test.mjs")

    def test_file_previews_of_any_bytes(self):
        self.run_node("tests/web/preview.test.mjs")
        self.run_node("tests/web/pictures.test.mjs")
        self.run_node("tests/web/kicad.test.mjs")
        self.run_node("tests/web/drawings.test.mjs")
        self.run_node("tests/web/robots.test.mjs")
        self.run_node("tests/web/objs.test.mjs")
        self.run_node("tests/web/shapes.test.mjs")

    def test_movies_refresh_behind_the_page(self):
        self.run_node("tests/web/movies.test.mjs")

    def test_the_screen_a_state_gives_and_the_settings_race(self):
        self.run_node("tests/web/app.test.mjs")

    def test_the_runs_of_a_repositorys_page(self):
        self.run_node("tests/web/git_runs.test.mjs")

    def test_musics_late_answers(self):
        self.run_node("tests/web/music.test.mjs")
    def test_computers_numbers(self):
        self.run_node("tests/web/computers.test.mjs")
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
        more = []
        for rule, (pattern, _, instead) in RULES.items():
            for name, text in screens(pattern):
                now, had = count(rule, text), HAD[rule].get(name, 0)
                if now > had:
                    more.append(f"{name}: {now}, {had} before. {instead}, or say why in a comment on its line")
        self.assertEqual(more, [], "\n" + "\n".join(more))

    def test_no_two_screens_share_a_style_name(self):
        mail, files = ("app/web/screens/mail/mail.css", ".x, .mail:hover { }"), "app/web/screens/files/view.js"
        self.assertEqual(shared([mail, (files, 'el("div", { className: "stage mail" })')]), {"mail"})
        self.assertEqual(shared([mail, ("app/web/screens/files/files.css", ".mail { }")]), {"mail"})
        self.assertEqual(shared([mail, (files, 'el("div", { className: "fv-mail" })'), ("app/web/screens/files/files.css", ".fv .mail { }")]), set())
        now = shared([f for pattern in ("*.css", "*.js") for f in screens(pattern) if "/screens/" in f[0]])
        self.assertEqual(sorted(now - SHARED), [], "a name that another screen styles for itself: give it one of its own")
        self.assertEqual(sorted(SHARED - now), [], "shared no longer: take it out of SHARED")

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

    def test_the_terminals_reader(self):
        self.run_node("tests/web/terminal.test.mjs")

    def test_the_terminal_on_the_page(self):
        self.run_node("tests/web/terminal_view.test.mjs")

    def test_projects_filters(self):
        self.run_node("tests/web/projects_filters.test.mjs")

    def test_projects_descriptions_and_comments(self):
        self.run_node("tests/web/projects_written.test.mjs")
        self.run_node("tests/web/projects_finder.test.mjs")

    def test_projects_moved_rows(self):
        self.run_node("tests/web/projects_order.test.mjs")

    def test_the_extensions_finder_of_login_fields(self):
        self.run_node("tests/extension/find.test.mjs")


if __name__ == "__main__":
    unittest.main()
