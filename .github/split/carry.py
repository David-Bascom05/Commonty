#!/usr/bin/env python3
# Carries a change made before the cut (cut.py) over to the files after it.
#   git fetch origin main; git switch <the change's branch>
#   mkdir -p /tmp/split; git archive origin/main .github/split | tar x -C /tmp/split
#   python3 /tmp/split/.github/split/carry.py
# Its base and its head are cut the way main was, and the three are merged: what
# the change did to walk.rs or to a list lands where that part is now. It is an
# ordinary merge of main, nothing is rewritten and nothing is pushed. A place
# both sides changed is left with git's marks, and named.
#   carry.py --try <commit>   only says what would happen; writes no branch
import json
import os
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cut  # noqa: E402
import lists  # noqa: E402
import walk  # noqa: E402


def git(*args, stdin=None, ok=(0,), env=None):
    done = subprocess.run(["git", *args], input=stdin, capture_output=True, text=True, env={**os.environ, **(env or {})})
    if done.returncode not in ok:
        sys.exit(f"git {' '.join(args[:3])}: {done.stderr.strip()}")
    return done.stdout


CARRY = {f"GIT_{w}_{k}": "carry" for w in ("AUTHOR", "COMMITTER") for k in ("NAME", "EMAIL")}


def at(commit):
    def read(path):
        done = subprocess.run(["git", "show", f"{commit}:{path}"], capture_output=True)
        return done.stdout.decode() if done.returncode == 0 else None
    return read


def lenient():
    """The cut as far as the text allows: an older text keeps what it has"""
    lists.once = walk.once = lambda text, old, new: text.replace(old, new) if text.count(old) == 1 else text
    walk.known = lambda read: None


def carried(read, ref, changed):
    """({path: text}, the walk's decisions, [what could not be cut]) of a tree from before the cut"""
    out, said, left = {}, None, []

    def tried(what, do):
        try:
            return do()
        except (AssertionError, AttributeError, TypeError, StopIteration, ValueError, KeyError, IndexError) as e:
            left.append(f"{what}: {type(e).__name__} {e}"[:200])
            return None
    if walk.OLD in changed or lists.UNITS in changed:
        walk.SECONDS = lists.seconds(read(lists.UNITS)) if read(lists.UNITS) and "SECONDS = {" in read(lists.UNITS) else {}
        if done := tried(walk.OLD, lambda: walk.cut(read(walk.OLD), ref)):
            out.update(done[0])
            said = done[1]
    if lists.APP in changed:
        out.update(tried(lists.APP, lambda: lists.app(read)) or {})
    if lists.UNITS in changed:
        out[lists.UNITS] = tried(lists.UNITS, lambda: lists.units(read(lists.UNITS))) or read(lists.UNITS)
    if ".github/changes.py" in changed:
        out[".github/changes.py"] = tried("changes.py", lambda: lists.changes(read(".github/changes.py"))) or read(".github/changes.py")
    if lists.RUN in changed:
        done = tried(lists.RUN, lambda: lists.checks_run(read(lists.RUN), read))
        if done:
            out.update(done[0])
            out["why"] = done[1]
    return out, said, left


USES = re.compile(r"(?<=\nuse tauri::Manager;\n)(?:(?:#\[cfg\(.*\)\]\n)?(?:pub\(crate\) )?use \w+::[^\n]*;\n)*")


def names_used(text):
    out = {}
    for cfg, vis, module, names in re.findall(r"(#\[cfg\(.*\)\]\n)?(pub\(crate\) )?use (\w+)::\{?([^};]*)\}?;\n", USES.search(text)[0]):
        for n in names.split(","):
            out[n.strip()] = f"{cfg}{vis}use {module}::{n.strip()};\n"
    return out


def tree_of(commit, files):
    """A tree object: the commit's with these files in place (None: gone)"""
    index = os.path.join(git("rev-parse", "--absolute-git-dir").strip(), f"carry-{os.getpid()}")
    env = {"GIT_INDEX_FILE": index}
    try:
        git("read-tree", commit, env=env)
        for path, text in files.items():
            if text is None:
                git("update-index", "--force-remove", "--", path, env=env)
            else:
                blob = git("hash-object", "-w", "--stdin", stdin=text).strip()
                mode = (git("ls-tree", commit, path).split() or ["100644"])[0]
                git("update-index", "--add", "--cacheinfo", f"{mode},{blob},{path}", env=env)
        return git("write-tree", env=env).strip()
    finally:
        if os.path.exists(index):
            os.unlink(index)


MARKS = re.compile(r"(?ms)^<<<<<<< [^\n]*\n(.*?)^=======\n.*?^>>>>>>> [^\n]*\n")


def steps_of(texts):
    """{(kind, step): (its text, the step before it)} of the walk's files; main's side of a place in conflict"""
    out = {}
    for path, text in texts.items():
        if text and path.startswith(walk.DIR):
            for name, body in walk.rust.items(MARKS.sub(r"\1", text)):
                m = re.fullmatch(r"(desktop|phone)(?:_\w+)?", name)
                if m:
                    before = None
                    for step, said in walk.steps(body)[1]:
                        out[m[1], step] = (said.strip(), before)
                        before = step
    return out


def walk_in(tree):
    paths = [p for p in git("ls-tree", "-r", "--name-only", tree, walk.DIR).split("\n") if p.endswith(".rs")]
    return {p: at(tree)(p) for p in paths}


def base_of(head, main):
    """What both came from; of several, merged as git merges them"""
    first, *more = git("merge-base", "--all", head, main).split()
    for other in more:
        done = subprocess.run(["git", "merge-tree", "--write-tree", "--no-messages", "--name-only", first, other], capture_output=True, text=True)
        if done.returncode not in (0, 1):
            break
        made, *torn = [x for x in done.stdout.split("\n") if x]
        # where they disagree, the first
        made = tree_of(made, {p: at(first)(p) for p in set(torn)}) if torn else made
        first = git("commit-tree", made, "-p", first, "-p", other, "-m", "base", env=CARRY).strip()
    return first


def carry(head, main):
    """{tree, conflicts: [paths], left: [...], steps: (...)} of the change on the cut main"""
    done = git("log", "--diff-filter=A", "--format=%H", "-1", main, "--", cut.MAP).strip()
    ref = json.loads(at(done)(cut.MAP))
    base = base_of(head, main)
    if at(base)(walk.DIR + "shell.rs"):
        sys.exit("carry.py: this change is from after the cut: merge main as always")
    changed = set(git("diff", "--name-only", "--no-renames", base, head).split("\n")) - {""}
    now = at(main)
    was, decided, left = carried(at(base), ref, changed)
    mine = {k: {**(decided or {}).get(k, {}), **ref[k]} for k in ("items", "commands", "helpers")}
    mine["places"] = ref["places"]
    new, _, more = carried(at(head), mine, changed)
    left += [x for x in more if x not in left]
    if walk.OLD in changed:
        # what the cut writes anew it does not carry: the change's own hand in it
        # is named, unless the text the cut writes has that already (walk.KNOWN)
        try:
            a, b = (walk.rewritten(walk.Read(at(c)(walk.OLD))) for c in (base, head))
        except (AssertionError, AttributeError, TypeError, KeyError, ValueError, StopIteration):
            a = b = {}  # not cut at all, and named above
        left += [f"{walk.OLD}: its change to {n}, which is written anew" for n in sorted({*a, *b})
                 if a.get(n) != b.get(n) and walk.mark(b.get(n) or "") not in walk.KNOWN.get(n, "").split()]
    why, why_was = new.pop("why", {}), was.pop("why", {})
    # cut on one side only is no comparison: the plain text on both
    for path in {*was, *new} - {p for p in {*was, *new} if p.startswith(walk.DIR)}:
        if (path in was) != (path in new) and path != lists.APP and not path.startswith("app/web/screens"):
            was.pop(path, None), new.pop(path, None)
    # the engine's list of what it takes from the sections is made anew, not merged
    more_uses = []
    if walk.OLD in was and walk.OLD in new:
        block = USES.search(now(walk.OLD))[0]
        a, b, c = names_used(was[walk.OLD]), names_used(new[walk.OLD]), names_used(now(walk.OLD))
        more_uses = [b[n] for n in b if n not in a and n not in c]
        for side in (was, new):
            side[walk.OLD] = USES.sub(lambda m: block, side[walk.OLD], count=1)
    # a script the change adds and calls by hand says so itself
    for path, reason in why.items():
        if path not in why_was and (text := new.get(path) or at(head)(path)):
            new[path] = lists.by_hand(text, reason)
    # what the change left alone is main's
    for path in {*was, *new}:
        if was.get(path) is not None and was.get(path) == new.get(path):
            was[path] = new[path] = now(path)
    # and what the cut took away is gone on every side
    for path in cut.texts.GONE:
        was[path] = new[path] = None
    b, h = tree_of(base, was), tree_of(head, new)
    said = git("merge-tree", "--write-tree", "--name-only", "--no-messages", f"--merge-base={commit(b)}", main, commit(h), ok=(0, 1)).strip("\n").split("\n")
    tree, conflicts = said[0], sorted(set(said[1:]) - {""})
    # what the cut does not touch is merged as git merges it
    plain = git("merge-tree", "--write-tree", "--name-only", "--no-messages", main, head, ok=(0, 1)).strip("\n").split("\n")
    cuts = {p for p in {*was, *new, *git("diff", "--name-only", "--no-renames", plain[0], tree).split("\n")} if p in was or p in new or p.startswith(walk.DIR)}
    tree = tree_of(plain[0], {p: at(tree)(p) for p in cuts})
    conflicts = sorted({c for c in conflicts if c in cuts} | {c for c in plain[1:] if c and c not in cuts})
    if more_uses and walk.OLD not in conflicts:
        text = at(tree)(walk.OLD)
        tree = tree_of(tree, {walk.OLD: text.replace("\nuse tauri::Manager;\n", "\nuse tauri::Manager;\n" + "".join(more_uses), 1)})
    # its own steps, as it wrote them, where it put them
    mine_was, mine_now, here, main_now = steps_of(was), steps_of(new), steps_of(walk_in(tree)), steps_of(walk_in(main))
    wrote = {k: v for k, v in mine_now.items() if k not in mine_was or mine_was[k][0] != v[0]} if walk.OLD in changed else {}
    gone = [k for k in mine_was if k not in mine_now] if walk.OLD in changed else []
    differ = [f"{k[1]}: main changed it too" if mine_was.get(k, [None])[0] != main_now.get(k, [None])[0] else k[1]
              for k, v in wrote.items() if here.get(k, [None])[0] != v[0]] + [f"{k[1]} is back" for k in gone if k in here]
    return {"base": base, "tree": tree, "conflicts": conflicts, "left": left, "steps": len(wrote) + len(gone), "differ": differ, "main": main}


def commit(tree):
    return git("commit-tree", tree, "-m", "carry", env=CARRY).strip()


def main():
    lenient()
    trying = "--try" in sys.argv
    args = [a for a in sys.argv[1:] if a != "--try"]
    head, onto = (args + ["HEAD", "origin/main"][len(args):])[:2] if args else ("HEAD", "origin/main")
    head = git("rev-parse", "--verify", head + "^{commit}").strip()
    onto = git("rev-parse", "--verify", onto + "^{commit}").strip()
    if not trying and git("status", "--porcelain", "-uno").strip():
        sys.exit("carry.py: commit what you have first")
    got = carry(head, onto)
    for x in got["left"]:
        print(f"by hand, not cut: {x}")
    print(f"{got['steps'] - len(got['differ'])} of its {got['steps']} changed steps are as it wrote them" + (": not " + ", ".join(got["differ"]) if got["differ"] else ""))
    apis = [p for p in got["conflicts"] if p.endswith("api.txt")]
    others = [p for p in got["conflicts"] if p not in apis]
    print("no conflicts" if not others else "mend by hand: " + " ".join(others))
    if trying:
        print(got["tree"])
        return
    git("merge", "--no-commit", "-s", "ours", onto)
    git("read-tree", "-u", "--reset", got["tree"])
    if apis:
        # written from the code, never merged
        for p in apis:
            git("checkout", onto, "--", p)
    subprocess.run([sys.executable, ".github/api.py"], check=not others, stdout=subprocess.DEVNULL)
    git("add", "-u")
    print("now look at it, test it, and `git commit`" if others else "merged: `git commit`, then test it")


if __name__ == "__main__":
    main()
