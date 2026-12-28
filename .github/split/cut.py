#!/usr/bin/env python3
# The split of the walk and of the lists every change met in, made by a
# program from whatever main is at that moment.
#   python3 .github/split/cut.py            cuts the working tree, and proves it
#   python3 .github/split/carry.py          carries a branch from before the cut over
# Used once: delete this folder when no open change is from before the cut.
import importlib.util
import json
import os
import pathlib
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import lists  # noqa: E402
import rust  # noqa: E402
import texts  # noqa: E402
import walk  # noqa: E402

ROOT = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True, check=True).stdout.strip()
MAP = ".github/split/map.json"
BUILD, UNREAD, WORLDS = "app/tauri/build.rs", ".github/tests/test_unread.py", ".github/tests/test_test_worlds.py"
WALK_PARTS = '''// The walk's sections are the files of src/walk: found, so that a new one is
// listed nowhere (src/walk.rs, Part)
fn walk_parts() {
    let dir = here().join("src/walk");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut names: Vec<String> = std::fs::read_dir(&dir).expect("src/walk").map(|e| e.expect("src/walk").path())
        .filter(|p| p.extension().is_some_and(|e| e == "rs"))
        .map(|p| p.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut out: String = names.iter().map(|n| format!("#[path = {:?}]\\nmod {n};\\n", dir.join(format!("{n}.rs")).display().to_string())).collect();
    out += &format!("pub const SECTIONS: &[&str] = &{names:?};\\n");
    out += &format!("const PARTS: &[(&str, Part)] = &[{}];\\n", names.iter().map(|n| format!("({n:?}, {n}::PART)")).collect::<Vec<_>>().join(", "));
    std::fs::write(PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("walk_parts.rs"), out).unwrap();
}

'''


def whole(read, ref=None):
    """({path: text, None for a file that goes}, what was decided) of a tree, read by path; nothing is written"""
    out = {}
    if read(walk.DIR + "shell.rs") is not None:
        return {}, None
    walk.SECONDS = lists.seconds(read(lists.UNITS))
    files, said, _ = walk.cut(read(walk.OLD), ref)
    out.update(files)
    t = lists.once(read(BUILD), "    own_symbols();\n    commit();\n", "    walk_parts();\n    own_symbols();\n    commit();\n")
    out[BUILD] = lists.once(t, "// The app carries its own SQLite,", WALK_PARTS + "// The app carries its own SQLite,")
    out.update(lists.app(read))
    out[lists.UNITS] = lists.units(read(lists.UNITS))
    out[".github/changes.py"] = lists.changes(read(".github/changes.py"))
    ran, why = lists.checks_run(read(lists.RUN), read)
    out.update(ran)
    said["by hand"] = why
    out[WORLDS] = lists.once(read(WORLDS), r'r"^app/tauri/src/walk[a-z_]*\.rs$"', r'r"^app/tauri/src/walk(/[a-z]+|[a-z_]*)\.rs$"')
    for path, edits in texts.EDITS.items():
        if read(path) is None:
            continue  # a main from before that file
        for old, new in edits:
            out[path] = lists.once(out.get(path) or read(path), old, new)
    for path, tests in texts.TESTS.items():
        for name, new in tests.items():
            t = out.get(path) or read(path)
            m = re.search(rf"(?ms)^    def {name}\(self\):\n.*?(?=^    def |^class |^if __name__|\Z)", t)
            if ref is None and texts.KNOWN[name] != walk.mark(m[0]):
                fail(f"{path}: {name} is not as the cut knows it (now {walk.mark(m[0])}): bring what changed into texts.py")
            tail = "\n\n" if t[m.end():].startswith(("class", "if")) else ""
            out[path] = t[:m.start()] + new.rstrip("\n") + "\n\n" + tail[1:] + t[m.end():]
    for path in texts.GONE:
        out[path] = None
    return out, said


def unread(root):
    """test_unread.py's count of the walk's file, over the files it is now"""
    sys.path.insert(0, os.path.join(root, ".github"))
    import unread as counts
    now = {f: len(n) for f, n in counts.now(root).items() if f == walk.OLD or f.startswith(walk.DIR)}
    path = os.path.join(root, UNREAD)
    with open(path) as f:
        text = f.read()
    m = re.search(rf'(?m)^    "{re.escape(walk.OLD)}": (\d+),\n', text)
    if sum(now.values()) != int(m[1]):
        fail(f"{sum(now.values())} dropped reads in the walk's files, not {m[1]}")
    with open(path, "w") as f:
        f.write(text[:m.start()] + "".join(f'    "{f}": {n},\n' for f, n in sorted(now.items())) + text[m.end():])


def by_hand(root, why):
    """The reason at the top of each script that nothing reaches"""
    spec = importlib.util.spec_from_file_location("checks_run", os.path.join(root, lists.RUN))
    run = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(run)
    files = subprocess.run(["git", "-C", root, "ls-files", "-co", "--exclude-standard"], capture_output=True, text=True, check=True).stdout.split("\n")
    files = [f for f in files if f and os.path.exists(os.path.join(root, f))]
    ran = run.reached(files)
    for f in files:
        for pattern, reason in why.items():
            if pathlib.PurePath(f).match(pattern) and f not in ran:
                path = os.path.join(root, f)
                with open(path) as t:
                    text = t.read()
                with open(path, "w") as t:
                    t.write(lists.by_hand(text, reason))


def tree(root=ROOT):
    def read(path):
        try:
            with open(os.path.join(root, path), encoding="utf-8") as f:
                return f.read()
        except FileNotFoundError:
            return None
    return read


def fail(why):
    sys.exit(f"cut.py: {why}; nothing was written")


def prove(read, made):
    """Every piece of the old walk is in the new one, once, in its order"""
    old = walk.Read(read(walk.OLD))
    lists_of, count = {"desktop": [], "phone": []}, 0
    for path, text in made.items():
        if not path.startswith(walk.DIR):
            continue
        for name, body in rust.items(text):
            m = re.fullmatch(r"(desktop|phone)(_\w+)?", name)
            if m:
                at = re.search(rf"\((\d+), (?:\|\| with_hands\()?{name}\b", text)
                lists_of[m[1]].append((int(at[1]), walk.steps(body)[1]))
    for kind, parts in lists_of.items():
        now = [s for _, p in sorted(parts, key=lambda x: x[0]) for s in p]
        if now != old.lists[kind][1]:
            fail(f"the {kind} steps differ")
        count += len(now)
    everything = "".join(made[p] for p in made if p == walk.OLD or p.startswith(walk.DIR))
    replaced = {"desktop", "phone", "answer", "from_device", "set_setting", "with_hands", "with_orgs", "desktop_all", "phone_all", "in_sections", "SECTIONS",
                "DESKTOP_SECTIONS", "PHONE_SECTIONS", "HELPERS", "chosen", "run", "sections", "android"}
    # each section's first step is in its own file, by the old tables' plain text
    for n in ("DESKTOP_SECTIONS", "PHONE_SECTIONS"):
        for step, section in re.findall(r'\("(\w+)", "([\w-]+)"\)', old.by[n]):
            if f'("{step}"' not in re.sub(r'\(\s+"', '("', made[f"{walk.DIR}{section}.rs"]):
                fail(f"{step} is not in {section}.rs")
    tests = re.compile(r"#\[test\]\s*(?:#\[[^\n]*\n\s*)*fn (\w+)")
    if lost := set(tests.findall(read(walk.OLD))) - set(tests.findall(everything)):
        fail(f"tests are gone: {', '.join(sorted(lost))}")
    moved = 0
    for name, body in old.items:
        if name in replaced:
            continue
        want = walk.up_a_folder(body).strip("\n") if old.owners.get(name) else body.strip("\n")
        if everything.count(want) != 1 and everything.count(walk.open_up(want)) != 1:
            fail(f"{name} is not in the new files once")
        moved += 1
    for kind in ("arms", "device_arms"):
        for s, a in getattr(old, kind):
            if not s and '"' in a.split("=>")[0]:
                fail(f"the answer to {a.split('=>')[0].strip()[:80]} would stay in the engine")
            if s and a.strip("\n") not in everything and "=> true" not in a:
                fail(f"an answer to {walk.command(a)} is missing")
    of = [b for p, t in made.items() if p == walk.OLD or p.startswith(walk.DIR) for n, b in rust.items(t) if n == "HELPERS"]
    if sorted(l for b in of for l in b.split("\n")[1:] if l.startswith("  ")) != sorted(l for l in old.by["HELPERS"].split("\n") if l.startswith("  ")):
        fail("the page's helpers differ")
    return f"{count} steps, {moved} items and {len(old.arms)} answers, each once and in order"


def main():
    read = tree()
    if read(walk.DIR + "shell.rs") is not None:
        fail("this tree is cut already")
    made, said = whole(read)
    proof = prove(read, made)
    was = lists.screens_of(read)
    now = lists.screens_of(lambda p: made.get(p) or read(p))
    if was != now:
        fail("the screens differ")
    for path, text in made.items():
        if text is None:
            os.unlink(os.path.join(ROOT, path))
            continue
        os.makedirs(os.path.dirname(os.path.join(ROOT, path)), exist_ok=True)
        with open(os.path.join(ROOT, path), "w", encoding="utf-8") as f:
            f.write(text)
    # what counts the tree's files reads git's list of them
    subprocess.run(["git", "-C", ROOT, "add", "-A", "--", *made], check=True)
    unread(ROOT)
    by_hand(ROOT, said.pop("by hand"))
    with open(os.path.join(ROOT, MAP), "w", encoding="utf-8") as f:
        json.dump(said, f, indent=1, sort_keys=True)
        f.write("\n")
    subprocess.run([sys.executable, os.path.join(ROOT, ".github/api.py")], check=True, stdout=subprocess.DEVNULL)
    subprocess.run(["git", "-C", ROOT, "add", "-A"], check=True)
    print(f"cut: {proof}; {len(was)} screens the same")


if __name__ == "__main__":
    main()
