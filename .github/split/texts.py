# What else named the walk's one file: its tests and its notes, passage by
# passage. A passage that reads otherwise by the day of the cut stops it.
CHANGES_TEST = '''    def test_a_step_of_the_walk_walks_its_section(self):
        for section in units.SECTIONS[1:]:
            asked = {section} | ({"org"} if section == "settings" else set())
            rs = f"{units.WALK}/{section}.rs"
            out = self.app({rs: ("//! ", "//!  ")})
            self.assertEqual((out["walk"], out["linux"], out["platforms"]), (asked, ["commonty-app"], []), rs)
        # the shell's steps and the walk itself: all
        for rs, edit in {f"{units.WALK}/shell.rs": ('s("Login", "', 's("Login", " '), f"{units.WALK}.rs": ("window.__w = {", "window.__w = { ")}.items():
            self.assertEqual(self.app({rs: edit})["walk"], set(units.SECONDS), rs)

'''
UNITS_TEST = '''    def test_the_sections_are_the_walks(self):
        # a file a section, each with its place in the walk, the shell first
        there = {f[:-3] for f in os.listdir(os.path.join(units.ROOT, units.WALK)) if f.endswith(".rs")}
        self.assertEqual((set(units.SECTIONS), units.SECTIONS[0]), (there, "shell"))
        for f in there:
            self.assertEqual(plan(f"{units.WALK}/{f}.rs")["sections"],
                             units.SECTIONS if f == "shell" else [s for s in units.SECTIONS if s in {"shell", f} | ({"org"} if f == "settings" else set())], f)

'''
CI_WAS = "walk.rs: steps of a section               that section\n"
CI_NOW = "app/tauri/src/walk/<section>.rs           that section (settings: org too; shell: all)\n"
IN_SECTIONS = '''The walk (`app/tauri/src/walk.rs`, `--walk`) is a short shell (signing up,
Home, the offline banner, locking) and one section a service. Each starts from
Home, so it holds alone; `NEEDS` names the one that relies on another
(`org` on `settings`). `WALK_SECTIONS=photos,git` walks the shell and those.
'''
SECTION_FILES = '''
A section is one file, `app/tauri/src/walk/<section>.rs`, and is listed nowhere:
the build finds it (`app/tauri/build.rs`), and so does `units.py`. Its `PART`
holds its steps with their place in the walk (between two places there is always
room), its made-up account's answers, its helpers on the page, and
`//! Seconds:` says how long it takes on a machine. `walk.rs` is what walks
them, and the little they share. A file that two sections need runs only its
own section on a pull request; the release's run walks everything.

`units.py` says which sections a unit or a page has (`WALKED`, `SCREENS`) and
'''
LAYERS = [
    ("`app.js` (its import, and `screens`)", "`app.js` (its import, and `...<app>.screens`: each module says its own)"),
    ("| the steps, and the command's made-up answer | `app/tauri/src/walk_<app>.rs`, named in `walk.rs`: `SECTIONS`, `DESKTOP_SECTIONS`, `walk_apps`, `answer` |",
     "| the steps, the command's made-up answer, how long they take | `app/tauri/src/walk/<app>.rs`, found by itself; `walk_apps` in `walk.rs` |"),
    ("| which change walks it, and for how long | `.github/units.py`: `SECTIONS`, `WALKED`, `SCREENS`, `WALK_FILES`; `.github/walk-shards.py`: `SECONDS` |",
     "| which change walks it | found by its name; `.github/units.py` only for what more than one section shows |"),
]
EDITS = {
    # the walk's files are excepted there already, and stay so in their folder
    ".github/deletes.py": [(r"doortest|livecheck|walk\w*)\.rs$|", r"doortest|livecheck|walk\w*|walk/\w+)\.rs$|")],
    "docs/design/ci.md": [(CI_WAS, CI_NOW), (IN_SECTIONS + "`units.py` says which sections a unit or a page has (`WALKED`, `SCREENS`) and\n", IN_SECTIONS + SECTION_FILES)],
    "docs/design/layers.md": LAYERS,
    ".github/tests/test_units.py": [
        ('        self.assertEqual(plan("app/tauri/src/walk_movies.rs")["sections"], ["shell", "movies"])\n',
         '        for f in ("movies", "files", "git", "photos", "passwords"):\n            if os.path.exists(os.path.join(units.ROOT, f"app/tauri/src/walk_{f}.rs")):\n'
         '                self.assertEqual(plan(f"app/tauri/src/walk_{f}.rs")["sections"], ["shell", f])\n'),
    ],
}
# a whole test, by its name, up to the next
TESTS = {".github/tests/test_units.py": {"test_the_sections_are_the_walks": UNITS_TEST},
         ".github/tests/test_changes.py": {"test_a_step_of_the_walk_walks_its_section": CHANGES_TEST}}
# nothing runs the first but the second: units.py shares the sections out, and test_units.py holds that
GONE = [".github/walk-shards.py", ".github/tests/test_walk_shards.py"]
# the tests above as they were when these were written (walk.mark): changed since, the cut stops
KNOWN = {
    "test_the_sections_are_the_walks": "037f5f027e59",
    "test_a_step_of_the_walk_walks_its_section": "cc6c2343d9af",
}
