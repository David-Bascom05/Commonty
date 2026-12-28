# Cuts app/tauri/src/walk.rs into one file a section (app/tauri/src/walk/<section>.rs)
# and the engine. A pure function of the file's text, so the same cut is made
# of main, of a change's base and of its head (carry.py merges the three).
import hashlib
import re

import rust

OLD = "app/tauri/src/walk.rs"
DIR = "app/tauri/src/walk/"
PHOTO_SCHEME = "photos"

# whose an item is when the engine, the window or several sections use it
ITEMS = {
    **dict.fromkeys("photo video HANDS HANDS_ON HELD BAR_NORMAL BAR_FAST BAR_JUMP with_hands SCROLL_KIT walk_pictures PINCHES PINCH PINCHED EDITOR "
                    "LAST_EDIT CROP_MARKS NO_VIDEO MemBlobs walk_raw walk_frame walk_deep photos shared_album".split(), "photos"),
    **dict.fromkeys("PREP_KIT far_seeks walk_player player_part".split(), "movies"),
    **dict.fromkeys("walk_git git site GIT_ERROR members member_repo person".split(), "git"),
    **dict.fromkeys("mail entry entries opened drafts archived labelled shop_mail".split(), "mail"),
    **dict.fromkeys("things list_things open_thing files_apps held_by_a_sync of_a_space".split(), "files"),
    **dict.fromkeys("admin manage control boxes rename_box agent memory AGENT AGENT_PHOTOS AGENT_PIN AGENT_HANGS WALK_BOX WALK_BOX2".split(), "settings"),
    **dict.fromkeys("unlock lock sign_in apps text_export".split(), "shell"),
}
# engine, whoever uses it
ENGINE = set("""World WORLD world now CODE SHORT CHECK joining adding status_now status walk_apps HOME WalkApps APPS with_apps ORDER home_order
APP handle signed_in from_device answer set_setting s Step LAYOUT HELPERS on_page rewritten SECTIONS NEEDS chosen total desktop phone android
desktop_all phone_all in_sections shot run verdict step_seen STEP STEP_HELD STEP_MOST FAILED_MOST layout_at SIZES POPUP_SIZES WIDE_SIZES projects_popup
BEGUN ON LOADED on start start_android begin local_only empty DESKTOP_SECTIONS PHONE_SECTIONS sections tests""".split())
# whose a command is, where its answer does not say (crate::walk_<section>::)
COMMANDS = {
    **dict.fromkeys("status unlock lock activity leave sign_in set_setting apps try_now explain emoji crash scan_code opened_code".split(), "shell"),
    **dict.fromkeys("manage admin my_boxes control rename_box add_box remove_box storage_usage change_pin network buckets git_keys api_keys agent monty".split(), "settings"),
    **dict.fromkeys("list_things open_thing files open_pdf open_mail_pdf pdf".split(), "files"),
    "mail": "mail", "photos": "photos", "git": "git", "git_save": "git",
}
WORLDS = {"agent": "settings", "computer": "computers", "noTerminal": "computers", "git": "git", "photos": "photos"}


def table(text):
    return re.findall(r'\("(\w+)", "([\w-]+)"\)', text)


def steps(text):
    """[(name, text)] of a list of steps, and what stands after the last"""
    head, inside, tail = rust.body(text)
    a, b = inside.index("vec![\n") + 6, inside.rindex("    ]")
    out = []
    for p in rust.pieces(inside[a:b], lambda bare, i: bare[i] == ","):
        # `s(`, `still(` or whatever makes a step next
        m = re.search(r'(?m)^\s*\w+\(\s*"(\w+)"', p)
        assert m or not rust.code(p).strip(), f"no step the cut can read: {p.strip()[:90]}"
        out.append((m[1] if m else None, p))
    return head + inside[:a], out, inside[b:] + tail


def segments(list_of, starts):
    """[(section, first step, [(name, text)])] in the walk's order"""
    out, starts = [], dict(starts)
    gone = set(starts) - {name for name, _ in list_of}
    assert not gone, f"a section starts at a step that is not there: {', '.join(sorted(gone))}"
    for name, text in list_of:
        if name in starts and (not out or out[-1][0] != starts[name]):
            out.append((starts[name], name, []))
        elif not out:
            out.append(("shell", name, []))
        out[-1][2].append((name, text))
    return out


def command(arm):
    line = next(l for l in arm.split("\n") if l.strip() and not l.strip().startswith(("//", "#[")))
    return re.findall(r'"(\w+)"', line.split("=>")[0].split(" if ")[0])


def match_of(text):
    """(before, arms, after) of the last `match` of a function's body"""
    head, inside, tail = rust.body(text)
    parts = rust.statements(inside)
    h, i, t = rust.body(parts[-1])
    return head + "".join(parts[:-1]) + h, rust.arms(i), t + tail


def world_block(text):
    head, inside, tail = rust.body(text)
    parts = rust.statements(inside)
    k = next(i for i, p in enumerate(parts) if 'if name == "walk-world" {' in p)
    h, i, t = rust.body(parts[k])
    return head + "".join(parts[:k]) + h, rust.statements(i), t + "".join(parts[k + 1:]) + tail


def section_of(arm, known, names):
    for c in names:
        if c in known:
            return known[c]
    named = set(re.findall(r"crate::walk_(\w+)::", rust.code(arm)))
    if len(named) == 1:
        return named.pop()
    return "shell"


class Read:
    """walk.rs before the cut, in its parts, each with whose it is"""

    def __init__(self, text, ref=None):
        ref = ref or {}
        self.items = rust.items(text)
        assert "".join(p for _, p in self.items) == text
        d = self.by = dict(self.items)
        self.starts = {k: table(d[f"{k.upper()}_SECTIONS"]) for k in ("desktop", "phone")}
        self.lists = {k: steps(d[k]) for k in ("desktop", "phone")}
        self.segments = {k: segments(self.lists[k][1], self.starts[k]) for k in self.lists}
        self.sections = [s for s in re.findall(r'"([\w-]+)"', d["SECTIONS"])]
        known = {**COMMANDS, **ref.get("commands", {}), **{s: s for s in self.sections}}
        self.answer = match_of(d["answer"])
        self.arms = [(self.known(section_of(a, known, command(a))), a) if command(a) else (None, a) for a in self.answer[1]]
        self.device = match_of(d["from_device"])
        self.device_arms = [(self.known(section_of(a, known, command(a))), a) if command(a) else (None, a) for a in self.device[1]]
        self.set = world_block(d["set_setting"])
        self.world = [(self.of_world(p), p) for p in self.set[1]]
        self.owners = self.own(ref.get("items", {}))

    def known(self, section):
        return section if section in self.sections else "shell"

    def of_world(self, p):
        bare = rust.code(p)
        m = re.search(r"crate::walk_(\w+)::(set|world)\(&value\)", bare)
        if m:
            return self.known(m[1])
        keys = re.findall(r'value(?:\.get\(|\[)"(\w+)"', p)
        if re.search(r"\bw\b", re.sub(r"Some\(w\)|\bw\.eval", "", bare)) or not keys:
            return None
        return next((self.known(s) for k, s in WORLDS.items() if keys[0].startswith(k)), None)

    def own(self, ref):
        names = {n for n, _ in self.items if not n.startswith("use ")}
        uses = {n: {w for w in rust.words(p) if w in names and w != n} for n, p in self.items if n in names}
        impls = [n for n in names if n.startswith("impl ")]
        owners = {n: "" for n in names & ENGINE}
        for n in names - set(owners):
            if n in ref:
                owners[n] = ref[n]
            elif n in ITEMS:
                owners[n] = self.known(ITEMS[n])
        roots = {s: set() for s in self.sections}
        for segs in self.segments.values():
            for s, _, ps in segs:
                for _, p in ps:
                    roots[s] |= rust.words(p) & names
        for s, p in self.arms + self.device_arms + self.world:
            if s:
                roots[s] |= rust.words(p) & names
        roots[""] = {n for n, s in owners.items() if s == ""}
        # what the engine's own remaining text uses
        engine = set()
        for n in roots[""]:
            if n not in ("desktop", "phone", "answer", "from_device", "set_setting", "DESKTOP_SECTIONS", "PHONE_SECTIONS"):
                engine |= uses[n]
        for p in [self.answer[0], self.device[0], self.set[0], self.set[2]] + [p for s, p in self.world if s is None]:
            engine |= rust.words(p) & names
        roots[""] = engine | roots[""]
        reached = {n: set() for n in names}
        for s in roots:
            todo, seen = list(roots[s]) + [n for n, o in owners.items() if o == s and s], set()
            while todo:
                n = todo.pop()
                if n in seen or owners.get(n, s) != s:
                    continue
                seen.add(n)
                reached[n].add(s)
                if not (s == "" and n in owners):
                    todo += uses[n]
        for n in names - set(owners):
            r = reached[n]
            owners[n] = next(iter(r)) if len(r) == 1 else ""
        for n in impls:
            owners[n] = owners.get(n.split(" ", 1)[1], "")
        self.reached, self.uses = reached, uses
        return owners


# ---- the engine's new parts, in place of its tables ----

PARTS = '''/// What a section gives the walk: its file here (walk/<section>.rs), found
/// from the folder (build.rs), so that nothing lists the sections. Its steps
/// with their places in the walk, its helpers on the page (`__w`), its answers
/// to the page's commands (`NOT_MINE` where a command is not its own), those
/// the real app answers from the device alone, and what a step sets of its
/// world (`__w.world({...})`)
struct Part {
    desktop: Places,
    phone: Places,
    helpers: &'static [&'static str],
    answers: fn(&str, &Value) -> Result<Value, String>,
    on_device: fn(&str, &str) -> bool,
    set: fn(&Value) -> Result<Option<Value>, String>,
}
/// Steps come in the order of their places; between two there is always room
type Places = &'static [(u32, fn() -> Vec<Step>)];

impl Part {
    const NONE: Part = Part { desktop: &[], phone: &[], helpers: &[], answers: |_, _| Err(NOT_MINE.into()), on_device: |_, _| false, set: |_| Ok(None) };
}
const NOT_MINE: &str = "no command of this section";

include!(concat!(env!("OUT_DIR"), "/walk_parts.rs"));

/// Every section's steps in the walk's order
fn placed(of: fn(&Part) -> Places) -> Vec<(&'static str, Vec<Step>)> {
    let mut all: Vec<_> = PARTS.iter().flat_map(|(name, part)| of(part).iter().map(move |(at, steps)| (*at, *name, *steps))).collect();
    all.sort_by_key(|(at, name, _)| (*at, *name));
    all.into_iter().map(|(_, name, steps)| (name, steps())).collect()
}

// as the phone itself walks them: without the organisations, which only the
// computer's walk has
#[cfg(any(target_os = "android", test))]
fn without_orgs(of: fn(&Part) -> Places) -> Vec<Step> {
    placed(of).into_iter().filter(|(section, _)| *section != "org").flat_map(|(_, steps)| steps).collect()
}

'''
ALL = '''#[cfg(not(target_os = "android"))]
fn desktop_all() -> Vec<Step> {
    player_part(in_sections(placed(|p| p.desktop)), &walk_player())
}

#[cfg(not(target_os = "android"))]
fn phone_all() -> Vec<Step> {
    player_part(in_sections(placed(|p| p.phone)), &walk_player())
}

'''
IN_SECTIONS = '''#[cfg(not(target_os = "android"))]
fn in_sections(parts: Vec<(&'static str, Vec<Step>)>) -> Vec<Step> {
    let chosen = chosen();
    parts
        .into_iter()
        .filter(|(section, _)| chosen.as_ref().is_none_or(|c| c.contains(section)))
        .flat_map(|(section, steps)| steps.into_iter().map(move |st| Step { unstepped: UNSTEPPED.contains(&section), ..st }))
        .collect()
}

'''
NOT_STEPPED = '''        .flat_map(|(section, steps)| steps.into_iter().map(move |st| Step { unstepped: UNSTEPPED.contains(&section), ..st }))
'''
HANDS = '''
// where there is an X server to play them, the steps by hand, before `VideoOpen`
fn with_hands(steps: Vec<Step>) -> Vec<Step> {
    #[cfg(target_os = "linux")]
    {
        let mut steps = steps;
        let i = steps.iter().position(|st| st.name == "VideoOpen").unwrap_or(steps.len());
        steps.splice(i..i, HANDS_ON.iter().map(|(n, a, e)| s(n, a, e)));
        steps
    }
    #[cfg(not(target_os = "linux"))]
    steps
}
'''
ORG = '''//! The walk's organisations: their steps are in walk_org.rs, with their
//! made-up answers.
//! Seconds: 100
use super::*;

#[cfg(not(target_os = "android"))]
pub(super) const PART: Part = Part {
    desktop: &[(%d, || steps(crate::walk_org::DESKTOP))],
    phone: &[(%d, || steps(crate::walk_org::PHONE))],
    answers,
    ..Part::NONE
};
// the phone's own walk has no organisations
#[cfg(target_os = "android")]
pub(super) const PART: Part = Part { answers, ..Part::NONE };

#[cfg(not(target_os = "android"))]
fn steps(of: &[(&'static str, &'static str, &'static str)]) -> Vec<Step> {
    of.iter().map(|(n, a, e)| s(n, a, e)).collect()
}
'''
SECTIONS_NOTE = '''/// The walk's sections (docs/design/ci.md, The walk in sections): a short
/// shell (signing up, Home, locking) and one section a service, each a file
/// of walk/. `WALK_SECTIONS=photos,git` walks the shell and those sections,
/// with the sections they need, in the walk's order; unset, the whole walk
'''
NO_SECTION = '''        for s in UNSTEPPED {
            assert!(SECTIONS.contains(s), "{s} is not a section");
        }
'''
TESTS = '''    // every section has steps, each step is in one section, and the sections
    // together are the whole walk
    #[test]
    fn the_sections_split_the_whole_walk() {
        let (desktop, phone) = (placed(|p| p.desktop), placed(|p| p.phone));
        for walk in [&desktop, &phone] {
            assert_eq!(walk[0].0, "shell", "a walk starts in the shell");
            assert!(walk.iter().all(|(s, steps)| !steps.is_empty() && SECTIONS.contains(s)));
            let names: Vec<_> = walk.iter().flat_map(|(_, steps)| steps.iter().map(|st| st.name)).collect();
            let once: std::collections::BTreeSet<_> = names.iter().collect();
            assert_eq!(once.len(), names.len(), "two steps of one name");
        }
        // two parts in one place would be walked in the order of their names
        for of in [|p: &Part| p.desktop, |p: &Part| p.phone] {
            let mut at: Vec<u32> = PARTS.iter().flat_map(|(_, p)| of(p).iter().map(|(at, _)| *at)).collect();
            let all = at.len();
            at.sort_unstable();
            at.dedup();
            assert_eq!(at.len(), all, "two parts have one place");
        }
        for s in UNSTEPPED {
            assert!(SECTIONS.contains(s), "{s} is not a section");
        }
        for (s, n) in NEEDS {
            assert!(SECTIONS.contains(s) && SECTIONS.contains(n), "{s} needs {n}");
        }
        for s in SECTIONS {
            assert!(desktop.iter().chain(&phone).any(|(name, _)| name == s), "{s} has no steps");
        }
        let whole = || placed(|p| p.desktop).into_iter().flat_map(|(_, steps)| steps).collect::<Vec<_>>();
        let desktop = whole();
'''


def snake(name):
    return re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower()


def open_up(text):
    """An item a parent or a sister file uses: seen by the walk"""
    return re.sub(r"(?m)^(?=(?:const fn|fn|const|static|struct|type) )", "pub(super) ", text, count=1)


def up_a_folder(text):
    return re.sub(r'(include_(?:str|bytes)!\(")', r"\1../", text)


def helpers(text, read):
    """({section: entries}, the engine's HELPERS): a helper only one section's steps call is that section's"""
    first, inside, last = re.fullmatch(r'(?s)(.*?= "window\.__w = \{\\\n)(.*)(\};";\n)', text).groups()
    entries, note = [], ""
    for line in inside.splitlines(True):
        m = re.match(r"  (?:async )?(\w+)(?:\(|:)", line)
        if m:
            entries.append([m[1], note + line])
            note = ""
        elif re.match(r"  /\*", line):
            note += line
        else:
            entries[-1][1] += line
    users = {n: set() for n, _ in entries}
    for segs in read.segments.values():
        for s, _, ps in segs:
            text_of = "".join(p for _, p in ps)
            for n in users:
                if re.search(rf"__w\??\.{n}\b", text_of):
                    users[n].add(s)
    # what is not a step uses it too (a constant, another file's steps)
    for n, p in read.items:
        if n not in ("HELPERS", "desktop", "phone") and n in read.owners:
            for h in users:
                if re.search(rf"__w\??\.{h}\b", p):
                    users[h].add(read.owners[n])
    changed = True
    while changed:
        changed = False
        for n, p in entries:
            for h in users:
                if h != n and re.search(rf"\bthis\.{h}\b", p) and not users[n] <= users[h]:
                    users[h] |= users[n]
                    changed = True
    given = read.ref.get("helpers", {})
    out, kept = {}, []
    for n, p in entries:
        s = given.get(n, next(iter(users[n])) if len(users[n]) == 1 else "")
        read.helper[n] = s
        if s and s != "shell":
            out.setdefault(s, []).append(p)
        else:
            read.helper[n] = ""
            kept.append(p)
    return out, first + "".join(kept) + last


SECONDS = {"mail": 65, "photos": 330, "movies": 325, "files": 220, "git": 290, "settings": 230, "games": 165,
           "computers": 145, "org": 100, "passwords": 375, "pages": 520, "projects": 370, "music": 375}


def once(text, old, new):
    assert text.count(old) == 1, f"{text.count(old)} times in the walk, not once: {old[:90]}"
    return text.replace(old, new)


# What the cut writes anew instead of moving, word for word as it knows it
# (`rewritten`): main changed one of these since, and it stops, for what was
# changed has to be in its new text too. Several: main with sections that are
# not stepped yet (UNSTEPPED), and without
KNOWN = {
    "desktop_all": "e00adddceca0",
    "phone_all": "113d7b7d95a3",
    "in_sections": "55941ba428e9 8ab34cfb4087 8e946a894721",
    "with_orgs": "23a3cb9421d9",
    "with_hands": "25b778ef4da4",
    "desktop": "b79859bf1248",
    "phone": "18af7866747c",
    "from_device": "f8bf2cf9f85d",
    "the_sections_split_the_whole_walk": "a13b8dce5929 03f8635ac18f",
}


def rewritten(read):
    """{name: the text the cut leaves out and writes anew}"""
    d = read.by
    out = {n: d[n] for n in ("desktop_all", "phone_all", "in_sections", "with_orgs", "with_hands") if n in d}
    for k in ("desktop", "phone"):
        out[k] = read.lists[k][0] + read.lists[k][2]
    h, _, t = read.device
    out["from_device"] = h[h.index("    match command {"):] + "".join(a for s, a in read.device_arms if s is None) + t
    if m := SPLIT.search(d.get("sections", "")):
        out["the_sections_split_the_whole_walk"] = m[0]
    return out


SPLIT = re.compile(r"(?s)    #\[test\]\n    fn the_sections_split_the_whole_walk\(\) \{\n.*?(?=        // the player's window and the other one together too\n)")


def mark(text):
    return hashlib.sha256(text.strip().encode()).hexdigest()[:12]


def known(read):
    for n, t in rewritten(read).items():
        assert mark(t) in KNOWN.get(n, "").split(), f"{n} is not as the cut knows it (now {mark(t)}): bring what changed into the text it writes"


def places(read):
    """{(kind, section, first step): place}; the reference's where it has them, new ones between their neighbours"""
    given, out = read.ref.get("places", {}), {}
    for kind, segs in read.segments.items():
        keys = [f"{kind} {s} {'' if not any(x[0] == s for x in segs[:i]) else first}".strip() for i, (s, first, _) in enumerate(segs)]
        # the organisations stand before the shell's last part
        keys.insert(len(keys) - 1, f"{kind} org")
        at = [given.get(kind, {}).get(k) for k in keys]
        for i, k in enumerate(keys):
            if at[i] is None:
                if not given:
                    at[i] = i * 100
                else:
                    before = max([a for a in at[:i] if a is not None], default=0)
                    after = min([a for a in at[i + 1:] if a is not None], default=before + 200)
                    at[i] = (before + after) // 2
        out[kind] = dict(zip(keys, at))
    return out


def cut(text, ref=None):
    """({path: text}, what it decided) of walk.rs's text"""
    read = Read(text, ref)
    read.ref, read.helper = ref or {}, {}
    known(read)
    d, own = read.by, read.owners
    made, engine_helpers = helpers(d["HELPERS"], read)
    at = places(read)
    files = {}
    for s in read.sections:
        if s == "org":
            files[s] = ORG % (at["desktop"]["desktop org"], at["phone"]["phone org"])
            continue
        lists, lines = [], {"desktop": [], "phone": []}
        for kind, segs in read.segments.items():
            seen = False
            for sec, first, ps in segs:
                if sec != s:
                    continue
                key = f"{kind} {s} {first}" if seen else f"{kind} {s}"
                name = f"{kind}_{snake(first.removeprefix('Phone') if kind == 'phone' else first)}" if seen else kind
                seen = True
                call = f"|| with_hands({name}())" if any(n == "VideoOpen" for n, _ in ps) else name
                lines[kind].append(f"({at[kind][key]}, {call})")
                lists.append(f"fn {name}() -> Vec<Step> {{\n    vec![\n{''.join(p for _, p in ps)}    ]\n}}\n")
        kits = (["HELPERS"] if s in made else []) + [k for k in ("SCROLL_KIT", "PREP_KIT", "HANDS") if own.get(k) == s]
        mine = {k: [p for o, p in getattr(read, k) if o == s] for k in ("arms", "device_arms", "world")}
        part = ["pub(super) const PART: Part = Part {\n"]
        for kind in lines:
            if lines[kind]:
                part.append(f"    {kind}: &[{', '.join(lines[kind])}],\n")
        if kits:
            part.append(f"    helpers: &[{', '.join(kits)}],\n")
        out = []
        if mine["arms"]:
            part.append("    answers,\n")
        if mine["device_arms"]:
            part.append("    on_device,\n")
        if mine["world"]:
            part.append("    set,\n")
        full = all(lines.values()) and kits and all(mine.values())
        part.append("};\n" if full else "    ..Part::NONE\n};\n")
        rest = "".join(open_up(up_a_folder(p)) for n, p in read.items if own.get(n) == s and n not in ("with_hands", "with_orgs"))
        if s in made:
            out.append('// the page helpers only these steps use\nconst HELPERS: &str = "Object.assign(window.__w, {\\\n' + "".join(made[s]) + '});";\n')
        out += lists
        if own.get("HANDS_ON") == s:
            out.append(HANDS.lstrip("\n"))
        if mine["arms"]:
            out.append(answers("".join(mine["arms"])))
        only = [a for a in mine["device_arms"]]
        if len(only) == 1 and re.search(r"=> true,\s*$", only[0]):
            note = "".join(l + "\n" for l in re.findall(r"(?m)^        (//.*)$", only[0]))
            out.append("// what the real app answers from the device alone (from_device in walk.rs)\n" + note + "fn on_device(command: &str, _what: &str) -> bool {\n    matches!(command, "
                       + re.search(r"(?s)\"\w+\".*(?= => true)", only[0])[0] + ")\n}\n")
        elif mine["device_arms"]:
            out.append("// what the real app answers from the device alone (from_device in walk.rs)\nfn on_device(command: &str, "
                       + ("what" if re.search(r"\bwhat\b", rust.code("".join(mine["device_arms"]))) else "_what")
                       + ": &str) -> bool {\n    match command {\n" + "".join(mine["device_arms"]) + "        _ => false,\n    }\n}\n")
        if mine["world"]:
            told = re.sub(r"return Ok\((.*)\);", r"return Ok(Some(\1));", "".join(mine["world"]))
            out.append("// what a step sets of the made-up world\nfn set(value: &Value) -> Result<Option<Value>, String> {\n"
                       + re.sub(r"(?m)^    ", "", told).replace("(&value)", "(value)") + "    Ok(None)\n}\n")
        said = f"//! Seconds: {SECONDS[s]}\n" if s in SECONDS else ""
        files[s] = (f"//! The walk's steps of {s}, and what its made-up account answers them.\n{said}use super::*;\n\n"
                    + "".join(part) + "\n" + "\n".join(o.strip("\n") + "\n" for o in out) + ("\n" + rest.strip("\n") + "\n" if rest.strip() else ""))
    files["org"] = files["org"] + "\n" + answers("".join(p for o, p in read.arms if o == "org"))
    said = {"items": {n: s for n, s in own.items() if s and not n.startswith("impl ")},
            "commands": {c: s for s, a in read.arms if s for c in command(a)}, "helpers": read.helper, "places": at}
    result = {DIR + s + ".rs": t for s, t in files.items()}
    result[OLD] = engine(read, engine_helpers)
    return result, said, read


def answers(text):
    arms_of = rust.code(text)
    bring = "    let text = |k: &str| args[k].as_str().unwrap_or_default().to_string();\n" if re.search(r"\btext\(", arms_of) else ""
    return ("fn answers(command: &str, args: &Value) -> Result<Value, String> {\n" + bring + "    match command {\n" + text
            + "        _ => Err(NOT_MINE.into()),\n    }\n}\n")


def engine(read, engine_helpers):
    d, own, out, seen_from = read.by, read.owners, [], {}
    for n, p in read.items:
        if own.get(n):
            continue
        if n == "answer":
            h, arms_, t = read.answer
            rest = "".join(a for s, a in read.arms if s is None)
            h = re.sub(r"    let text = .*\n", "", h)
            p = h + once(rest, 'other => Err(format!("no command {other}")),',
                         "other => PARTS.iter().map(|(_, part)| (part.answers)(other, args)).find(|said| !matches!(said, Err(e) if e == NOT_MINE))\n"
                         '            .unwrap_or_else(|| Err(format!("no command {other}"))),') + t
            p = re.sub(r"    match command \{\n        other => (PARTS[^\n]*)\n            (.*),\n    \}\n", lambda m: f"    {m[1].replace('(other, args)', '(command, args)')}\n        {m[2].replace('{other}', '{command}')}\n", p)
        elif n == "from_device":
            h = read.device[0]
            p = h[:h.index("    match command {")] + "    PARTS.iter().any(|(_, part)| (part.on_device)(command, what))\n}\n"
        elif n == "set_setting":
            h, parts, t = read.set
            hook, done = "        for (_, part) in PARTS {\n            if let Some(said) = (part.set)(&value)? {\n                return Ok(said);\n            }\n        }\n", False
            p = h
            for s, a in read.world:
                if s is None:
                    p += a
                elif not done:
                    p, done = p + hook, True
            p += t
        elif n == "desktop":
            p = re.match(r"\n*", p)[0] + PARTS.rstrip("\n") + "\n"
        elif n in ("phone", "with_orgs", "phone_all", "DESKTOP_SECTIONS", "PHONE_SECTIONS", "SECTIONS"):
            continue
        elif n == "desktop_all":
            p = "\n" + ALL.rstrip("\n") + "\n"
        elif n == "in_sections":
            p = "\n" + (IN_SECTIONS if "UNSTEPPED" in p else once(IN_SECTIONS, NOT_STEPPED, "        .flat_map(|(_, steps)| steps)\n")).rstrip("\n") + "\n"
        elif n == "HELPERS":
            p = p[:p.index("const HELPERS")] + engine_helpers[engine_helpers.index("const HELPERS"):]
        elif n == "NEEDS":
            p = "\n" + p.lstrip("\n")
        elif n == "chosen":
            p = p.replace("/// The sections WALK_SECTIONS asks for, with what they need; None for all\n", SECTIONS_NOTE + "// what WALK_SECTIONS asks for, with what they need; None for all\n")
        elif n == "run":
            p = once(once(p, "{HELPERS}{SCROLL_KIT}{PREP_KIT}", "{HELPERS}{of_sections}"), "{HANDS}\", home = HOME", "\", home = HOME")
            p = once(p, "        let _ = w.eval(format!(\n            \"window.__errors = [];", "        let of_sections: String = PARTS.iter().flat_map(|(_, part)| part.helpers.iter().copied()).collect();\n        let _ = w.eval(format!(\n            \"window.__errors = [];")
        elif n == "android":
            p = once(p, "desktop().into_iter()", "without_orgs(|p| p.desktop).into_iter()")
            p = once(p, "steps.extend(phone());", "steps.extend(without_orgs(|p| p.phone));")
        elif n == "sections":
            p = once(p, "in desktop().into_iter()", "in super::without_orgs(|p| p.desktop).into_iter()")
            p = p.replace("super::phone()", "super::without_orgs(|p| p.phone)")
            p = re.sub(r"    // every boundary names a step of its list[^\n]*(\n    //[^\n]*)*\n", "", p)
            p = p.replace("in desktop().iter().chain(&phone()) {", "in placed(|p| p.desktop).iter().chain(&placed(|p| p.phone)).flat_map(|(_, steps)| steps) {")
            m = SPLIT.search(p)
            # an older file (carry.py) has no player's window yet, and keeps what it has
            p = once(p, m[0] if m else "the test of the sections as this cut knows it", TESTS if m and "UNSTEPPED" in m[0] else TESTS.replace(NO_SECTION, ""))
            p = once(p, '        let whole = || with_orgs(with_hands(super::desktop()), "Locked", crate::walk_org::DESKTOP);\n', "")
            p = once(p, "assert_eq!(phone_all().len(), phone.len());", "assert_eq!(phone_all().len(), phone.iter().map(|(_, steps)| steps.len()).sum::<usize>());")
        out.append(p)
    # what the engine, another section or the rest of the app takes from a section's file
    text = "".join(out)
    takers = {n: set() for n, s in own.items() if s}
    lines = []
    for n in takers:
        if n.startswith("impl ") or n in ("with_hands", "with_orgs"):
            continue
        whole = [read.by[m] for m, o in own.items() if o and o != own[n] and n in read.uses[m]]
        whole += [a for s, a in read.arms + read.device_arms + read.world if s and s != own[n]]
        whole += [p for segs in read.segments.values() for s, _, ps in segs if s != own[n] for _, p in ps]
        others = any(rust.takes(a, n, read.by[n]) for a in whole)
        out_there = re.search(r"(?m)^pub(\(crate\))? ", read.by[n])
        if any(rust.takes(p, n, read.by[n]) for p in out) or others or out_there:
            cfg = re.findall(r"(?m)^(#\[cfg\(.*\)\])$", read.by[n])
            lines.append((cfg, "pub(crate) " if out_there else "", own[n], n))
    grouped = {}
    for cfg, vis, s, n in lines:
        grouped.setdefault((tuple(cfg), vis, s), []).append(n)
    uses = "".join("".join(c + "\n" for c in cfg) + f"{vis}use {s}::{{{', '.join(sorted(ns))}}};\n" if len(ns) > 1
                   else "".join(c + "\n" for c in cfg) + f"{vis}use {s}::{ns[0]};\n" for (cfg, vis, s), ns in sorted(grouped.items(), key=lambda x: (x[0][2], x[0])))
    return once(text, "use tauri::Manager;\n", "use tauri::Manager;\n" + uses)
