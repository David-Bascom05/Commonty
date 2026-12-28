# The lists every new screen or test had to be added to, read from the tree
# instead: app.js's screens, units.py's sections, test_checks_run.py's test
# files. Pure functions of the texts, like walk.py. What a list said that
# cannot be found stays in it, line for line.
import re

APP = "app/web/app.js"
UNITS = ".github/units.py"
RUN = ".github/tests/test_checks_run.py"


def once(text, old, new):
    assert text.count(old) == 1, f"{text.count(old)} times, not once: {old[:90]!r}"
    return text.replace(old, new)


# ---- app.js: a module says which screens it has ----

def app(read):
    """{path: text}: `name: module.fn` in app.js becomes a line of the module's own `screens`"""
    text = read(APP)
    m = re.search(r"(?s)(?<=\nconst screens = \{\n).*?(?=\n\};\n)", text)
    if not m:
        return {APP: text}
    at = {name: "app/web/" + path for name, path in re.findall(r'(?m)^import \* as (\w+) from "\./([^"]+)";', text)}
    taken, lines = {}, []
    for line in m[0].split("\n"):
        entries = re.findall(r"(\w+): (\w+)\.(\w+),?", line)
        if line.strip().startswith(("//", "...")) or not entries:
            lines.append(line)
            continue
        assert re.sub(r"\w+: \w+\.\w+,?", "", line).strip() == "", f"app.js's screens: {line}"
        for name, module, fn in entries:
            if module not in taken:
                taken[module] = []
                if f"...{module}.screens" not in m[0]:
                    lines.append(f"  ...{module}.screens,")
            taken[module].append(name if name == fn else f"{name}: {fn}")
    out = {APP: text[:m.start()] + "\n".join(lines) + text[m.end():]}
    for module, names in taken.items():
        path = at[module]
        own = bound(read(path), [n.split(": ")[-1] for n in names], path)
        had = re.search(r"(?m)^export const screens = \{(.*?)\};$", own, re.S)
        body = "".join(f"  {n},\n" for n in names)
        if had:
            before = [x.strip() for x in had[1].replace("\n", " ").split(",") if x.strip()]
            body = "".join(f"  {n},\n" for n in before + [n for n in names if n not in before])
            out[path] = own[:had.start()] + "export const screens = {\n" + body + "};" + own[had.end():]
        else:
            out[path] = own.rstrip("\n") + "\n\n// the screens app.js opens by name\nexport const screens = {\n" + body + "};\n"
    return out


def bound(own, names, path):
    """The module with each of these a name in it: one it only passes on is imported too"""
    for n in names:
        if re.search(rf"(?m)^(?:export )?(?:async )?(?:function\*?|const|let|class) {n}\b", own):
            continue
        if any(re.search(rf"\b{n}\b(?! as )", x) for x in re.findall(r"(?ms)^import \{(.*?)\} from", own)):
            continue
        m = next((m for m in re.finditer(r'(?ms)^export \{([^}]*)\} from ("[^"]+");\n', own) if re.search(rf"(?:^|,)\s*{n}\s*(?:,|$)", m[1])), None)
        assert m, f"{path} has no {n} of its own"
        own = own[:m.start()] + f"import {{ {n} }} from {m[2]};\n" + own[m.start():]
    return own


def screens_of(read):
    """{screen: (module, function)} as app.js ends up with it, to compare before and after"""
    text, out = read(APP), {}
    at = {name: "app/web/" + path for name, path in re.findall(r'(?m)^import \* as (\w+) from "\./([^"]+)";', text)}
    body = re.sub(r"//.*", "", re.search(r"(?s)\nconst screens = \{\n(.*?)\n\};\n", text)[1])
    for e in filter(None, (x.strip() for x in body.replace("\n", " ").split(","))):
        if e.startswith("..."):
            path = at[e[3:].split(".")[0]]
            own = re.search(r"(?ms)^export const screens = \{(.*?)\};$", read(path))[1]
            for n in filter(None, (x.strip() for x in re.sub(r"//.*", "", own).replace("\n", " ").split(","))):
                name, _, fn = n.partition(":")
                assert name not in out, f"two screens named {name}"
                out[name] = (path, (fn or name).strip())
        else:
            name, _, rest = e.partition(":")
            module, fn = rest.strip().split(".")
            assert name not in out, f"two screens named {name}"
            out[name] = (at[module], fn)
    return out


# ---- units.py: the walk's sections are its files ----

FOUND_SECTIONS = '''# The walk's sections are its files (app/tauri/src/walk/<section>.rs), in the
# order it walks them; "shell" always walks. A new one is found by itself, with
# the crate, the screens and the made-up answers of its name; what is another
# section's as well is listed below
WALK = "app/tauri/src/walk"


def walk_files():
    """{section: its file's text}, in the walk's order"""
    out = {}
    for f in os.listdir(os.path.join(ROOT, WALK)):
        if f.endswith(".rs"):
            with open(os.path.join(ROOT, WALK, f), encoding="utf-8") as t:
                out[f[:-3]] = t.read()
    return dict(sorted(out.items(), key=lambda kv: (int(re.search(r"\\bdesktop: &\\[\\((\\d+)", kv[1])[1]), kv[0])))


WALKS = walk_files()
SECTIONS = list(WALKS)


def named(pattern):
    """{path: [section]} of what bears a section's name"""
    return {pattern.format(s): [s] for s in SECTIONS if os.path.exists(os.path.join(ROOT, pattern.format(s)))}


'''


def entries(text, name):
    """(start, end, the lines) of a dictionary"""
    m = re.search(rf"(?ms)^{name} = \{{\n(.*?)^\}}\n", text)
    return m.start(), m.end(), m[1]


def fewer(body, derived):
    """The lines of a dictionary its rule does not find by itself"""
    out = []
    for line in body.splitlines(True):
        m = re.match(r'    "([^"]+)": (\[.*\]),', line)
        if not (m and derived(m[1]) == re.findall(r'"([^"]+)"', m[2])):
            out.append(line)
    return "".join(out)


def seconds(text):
    m = re.search(r"(?ms)^SECONDS = \{(.*?)\}\n", text)
    return {k: int(v) for k, v in re.findall(r'"(\w+)": (\d+)', m[1])}


def units(text):
    if "def walk_files" in text:
        return text
    sections = re.findall(r'"(\w+)"', re.search(r"(?m)^SECTIONS = \[(.*)\]\n", text)[1])
    text = once(text, "import os\nimport tomllib\n", "import os\nimport re\nimport tomllib\n")
    m = re.search(r"(?m)^# The walk's sections \(.*\n(?:#.*\n)*SECTIONS = .*\n\n", text)
    text = text[:m.start()] + FOUND_SECTIONS + text[m.end():]

    def last(prefix, suffix=""):
        return lambda k: [k[len(prefix):len(k) - len(suffix)]] if k.startswith(prefix) and k.endswith(suffix) and k[len(prefix):len(k) - len(suffix)] in sections else None
    for name, rule, start in (
            ("WALKED", last("commonty-app-"), 'WALKED = {names: s for path, s in named("app/{}/Cargo.toml").items() for names in ["commonty-app-" + s[0]]} | {\n'),
            ("SCREENS", last("app/web/screens/"), 'SCREENS = named("app/web/screens/{}") | {\n'),
            ("WALK_FILES", last("app/tauri/src/walk_", ".rs"), "")):
        a, b, body = entries(text, name)
        kept = fewer(body, rule)
        if name == "WALK_FILES":
            start = 'WALK_FILES = named("app/tauri/src/walk_{}.rs") | {\n'
            kept = kept.replace('    "app/tauri/src/walk_pdf.rs"', '    # organisations\' steps start from Settings\n    "app/tauri/src/walk/settings.rs": ["settings", "org"],\n    "app/tauri/src/walk_pdf.rs"')
            tail = "}\nWALK_FILES = {k: v for k, v in named(WALK + \"/{}.rs\").items() if v != [\"shell\"]} | WALK_FILES\n"
        else:
            tail = "}\n"
        if name == "WALKED":
            start = 'WALKED = {f"commonty-app-{s}": [s] for [s] in named("app/{}/Cargo.toml").values()} | {\n'.replace('for [s] in named("app/{}/Cargo.toml").values()', "for s in SECTIONS if os.path.exists(os.path.join(ROOT, \"app\", s, \"Cargo.toml\"))")
        text = text[:a] + start + kept + tail + text[b:]
    text = once(text, "# the walk's own files: its fixtures of one service, else every section\n",
                "# the walk's own files: a section's steps and its made-up answers are that\n# section's; the shell's, which every walk starts with, are every section's\n")
    text = once(text, 'WALK_ALL = ["app/tauri/src/walk.rs",', 'WALK_ALL = ["app/tauri/src/walk.rs", WALK + "/shell.rs",')
    note = re.search(r"(?m)^# The walk over up to SHARDS machines side by side.*\n(?:#.*\n)*(?=SHARDS = )", text)
    if note:
        text = text[:note.start()] + "# The walk over up to SHARDS machines side by side: seconds each section took\n# in one whole walk, to share them out evenly; only the balance depends on these\n" + text[note.end():]
    m = re.search(r"(?ms)^SECONDS = \{.*?\}\n", text)
    text = text[:m.start()] + ('# `//! Seconds:` in the section\'s file; one that does not say counts as a middling one\nUNMEASURED = 200\n'
                               'SECONDS = {s: int(m[1]) if (m := re.search(r"(?m)^//! Seconds: (\\d+)$", t)) else UNMEASURED for s, t in WALKS.items() if s != "shell"}\n') + text[m.end():]
    text = once(text, "def plan(files, names, deps, walked=None):", "def plan(files, names, deps):")
    text = once(text, '''(main, tags, an unknown range).
    walked: the sections of a file of the whole walk of which only some steps changed"""
    walked = walked or {}
''', '''(main, tags, an unknown range)."""
''')
    return once(text, "sections.update(walked.get(f, SECTIONS))", "sections.update(SECTIONS)")


def changes(text):
    if "def steps_changed" not in text:
        return text
    m = re.search(r"(?ms)^def steps_changed\(.*?(?=^@functools\.cache\ndef units_of)", text)
    text = text[:m.start()] + text[m.end():]
    text = once(text, 'APP_YML, WALK_RS = ".github/workflows/app.yml", "app/tauri/src/walk.rs"\n', 'APP_YML = ".github/workflows/app.yml"\n')
    text = once(text, "use it, app.yml for its jobs, walk.rs for its steps", "use it, app.yml for its jobs")
    text = once(text, "    whole, walked = set(), {}\n", "    whole = set()\n")
    text = once(text, "    if WALK_RS in files and (some := steps_changed(base, head)) is not None:\n        walked = {WALK_RS: some}\n", "")
    return once(text, "units.plan(files, NAMES, DEPS, walked)", "units.plan(files, NAMES, DEPS)")


# ---- test_checks_run.py: a test is run when something that runs reaches it ----

REACHED = r'''# what starts tests: the workflows, the checks' list, and what app.yml walks with
STARTS = ["tests/default.nix", "app/check-native-ui.sh"]
# folders whose test_*.py os.yml finds and runs
PYTHON = "for d in tests release runner storage"


def reached(files):
    """The files that something which runs names: a script by its folder and
    name, or by its name alone from its own folder or when no other has it.
    Comments name nothing"""
    todo = [w for w in files if w in STARTS or w.startswith(".github/workflows/")]
    todo += [f for f in files if re.fullmatch(r"\.github/(tests|release|runner|storage)/test_\w+\.py", f) and PYTHON in text(".github/workflows/os.yml")]
    seen, rest = set(todo), {f for f in files if f.startswith(("tests/", "workers/", "proofs/", ".github/"))}
    of = {}
    for f in rest:
        of.setdefault(os.path.basename(f), []).append(f)
    while todo:
        at = todo.pop()
        # this file's own lists run nothing
        if not at.endswith((".nix", ".sh", ".py", ".yml", ".mjs", ".js")) or at == ".github/tests/test_checks_run.py":
            continue
        said = re.sub(r"(?m)(^|\s)(#|//).*$", "", (ROOT / at).read_text(errors="replace"))
        for path in set(re.findall(r"[\w./-]*\w", said)):
            folder, _, name = path.rpartition("/")
            for f in of.get(name, ()):
                beside = os.path.dirname(f) == os.path.dirname(at) or len(of[name]) == 1
                if f not in seen and (beside or folder and os.path.basename(folder) == f.split("/")[-2]):
                    seen.add(f)
                    todo.append(f)
    return seen


def by_hand(f):
    """Why nobody but a person runs it, as the script itself says at its top"""
    said = re.search(r"(?m)^# By hand: (.+)$", "\n".join(text(f).splitlines()[:12]))
    return said and said[1]


'''
TEST_FILES = '''    def test_every_test_file_is_run(self):
        files = subprocess.run(["git", "-C", str(ROOT), "ls-files", "-co", "--exclude-standard"], capture_output=True, text=True, check=True).stdout.split("\\n")
        files = [f for f in files if f and (ROOT / f).is_file()]
        for where, line in FOUND.values():
            self.assertIn(line, text(where))
        ran = reached(files)
        for f in files:
            name = os.path.basename(f)
            if name.endswith(".test.mjs"):
                self.assertIn("node:test", text(f), f"{f} holds no test node would run")
                if any(f.startswith(d + "/") for d in FOUND):
                    continue
            elif not (re.fullmatch(r"test_.*\\.py|.*_test\\.py", name) or f.startswith("tests/") and name.endswith(".sh")):
                continue
            if by_hand(f):
                self.assertFalse(f in ran, f"{f} is run by a check now: take its By hand line out")
                continue
            self.assertTrue(f in ran, f"nothing runs {f}: name it in a check or a workflow, or say at its top `# By hand: ` and why")

'''


def checks_run(text, read):
    """{path: text}: test_checks_run.py, and the scripts only a person runs, which say so themselves"""
    if "def by_hand" in text:
        return {RUN: text}
    out = {}
    # the same crates' cargo tests: every check that is a package with its tests on
    default = read("tests/default.nix")
    m = re.search(r"(?ms)^BY_CARGO = \{(.*?)\}\n", text)
    ours = re.findall(r'"([\w-]+)"', m[1])
    left = sorted(n for n in ours if not re.search(rf"(?m)^  {re.escape(n)} = pkgs\.callPackage \S+ \{{ runTests = true; \}};", default))
    text = text[:m.start()] + ("BY_CARGO = {" + ", ".join(f'"{n}"' for n in left) + "}\n# and every package built with its tests\n"
                               'WITH_TESTS = re.compile(r"(?m)^  ([\\w-]+) = pkgs\\.callPackage \\S+ \\{ runTests = true; \\};")\n') + text[m.end():]
    text = once(text, "and n not in BUILT_BY_VM_TESTS and n not in BY_CARGO)", "and n not in BUILT_BY_VM_TESTS and n not in BY_CARGO\n                         and n not in WITH_TESTS.findall(text(\"tests/default.nix\")))")
    a, b, body = entries(text, "FILES")
    a = text.rindex("# every other test file", 0, a)
    text = text[:a] + REACHED.split("def reached")[0].rstrip("\n") + "\n\n" + text[b:].lstrip("\n")
    why = {f: w for f, w in re.findall(r'(?m)^    "([^"]+)": None,  # (.*)$', body)}
    a, b, unused = entries(text, "UNUSED")
    a = text.rindex("# scripts under tests/ that nothing runs", 0, a)
    for f, w in re.findall(r'(?m)^    "([^"]+)": "([^"]*)",$', unused):
        why[f] = re.sub(r"^by hand[:,] ", "", w)
    text = text[:a] + text[b:].lstrip("\n")
    text = once(text, "def workflows():\n", "def reached" + REACHED.split("def reached")[1] + "def workflows():\n")
    m = re.search(r"(?ms)^    def test_every_test_file_is_run\(self\):\n.*?(?=^    def )", text)
    text = text[:m.start()] + TEST_FILES + text[m.end():]
    text = once(text, "            if f in UNUSED:\n                self.assertFalse(used, f\"{f} is read by a check now: take it off UNUSED\")\n            elif not used:\n                left.append(f)\n",
                "            if not used and not by_hand(f):\n                left.append(f)\n")
    text = once(text, "nothing reads these: a check, or UNUSED with why not", "nothing reads these: a check, or `# By hand: ` and why at its top")
    out[RUN] = text
    return out, why


def by_hand(text, why):
    """The script with its reason at its top"""
    if re.search(r"(?m)^# By hand: ", text):
        return text
    first, _, rest = text.partition("\n")
    if first.startswith("#!"):
        return f"{first}\n# By hand: {why}\n{rest}"
    return f"# By hand: {why}\n{text}"
