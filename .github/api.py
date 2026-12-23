#!/usr/bin/env python3
# Each crate's public API, as one checked-in file beside its Cargo.toml
# (api.txt): what dependents may use, one item a line, sorted. A pull request
# that changes a crate's api.txt or its contract tests (tests/contract*.rs)
# also runs the tests of the crates that depend on it; otherwise they are
# skipped (docs/design/ci.md, Units and their promises). Read from the
# source, nothing built: pub items of every module but tests (a private
# module's too, as a re-export may reach them), struct fields that are pub,
# enum variants, trait items, inherent impls' pub items, trait impls by
# their header, with their cfg and derive attributes. Bodies, private
# items, comments and doc comments are not part of it.
#   api.py            write every crate's api.txt
#   api.py --check    fail, naming them, when any api.txt is not the code's
#   api.py <crate-dir>  print one crate's
# Tests: .github/tests/test_api.py
import os
import re
import sys
import tomllib

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
NAME = "api.txt"


def members():
    with open(os.path.join(ROOT, "Cargo.toml"), "rb") as f:
        return tomllib.load(f)["workspace"]["members"]


def inert(text):
    """A string's text kept (a cfg's value is part of the API), without what
    the item parser counts: brackets, braces, semicolons, comment marks"""
    text = re.sub(r"\s+", " ", text)
    return re.sub(r"[{}()\[\];<>]|//|/\*|\*/", "_", text)


def strip(src):
    """Comments gone, string and char literals made inert, so braces count true"""
    out, i, n = [], 0, len(src)
    while i < n:
        c = src[i]
        if src.startswith("//", i):
            j = src.find("\n", i)
            i = n if j < 0 else j
            continue
        if src.startswith("/*", i):
            depth, i = 1, i + 2
            while i < n and depth:
                if src.startswith("/*", i):
                    depth, i = depth + 1, i + 2
                elif src.startswith("*/", i):
                    depth, i = depth - 1, i + 2
                else:
                    i += 1
            out.append(" ")
            continue
        m = re.match(r'b?r(#*)"', src[i:i + 300]) if c in "br" and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")) else None
        if m:
            end = '"' + m.group(1)
            j = src.find(end, i + len(m.group(0)))
            out.append('"' + inert(src[i + len(m.group(0)):(n if j < 0 else j)]) + '"')
            i = n if j < 0 else j + len(end)
            continue
        if c == '"' or (c == "b" and src.startswith('b"', i) and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_"))):
            j = i + (2 if c == "b" else 1)
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            out.append('"' + inert(src[i + (2 if c == "b" else 1):j]) + '"')
            i = j + 1
            continue
        if c == "'":
            m = re.match(r"'(\\u\{[0-9a-fA-F]+\}|\\x[0-9a-fA-F]{2}|\\.|[^\\'\n])'", src[i:i + 12])
            if m:
                out.append("' '")
                i += len(m.group(0))
                continue
        out.append(c)
        i += 1
    return "".join(out)


def close(src, i, o, c):
    """Index after the bracket matching the one at i"""
    depth = 0
    while i < len(src):
        if src[i] == o:
            depth += 1
        elif src[i] == c:
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return len(src)


def flat(s):
    s = re.sub(r"\s+", " ", s).strip()
    s = re.sub(r"(\w)\s+([(\[<])", r"\1\2", s)
    s = re.sub(r"([(\[<])\s+", r"\1", s)
    s = re.sub(r"\s*([)\]>])", r"\1", s)
    s = re.sub(r",\s*([)\]>}])", r"\1", s)
    s = s.replace("- >", "->").replace("->", " -> ").replace("  ", " ")
    s = re.sub(r"\s*,\s*", ", ", s)
    return re.sub(r"\s+", " ", s).strip()


def items(body):
    """(attributes, header, braced body or None) for each item of a module or block body"""
    i, n = 0, len(body)
    while i < n:
        while i < n and body[i] in " \t\r\n;":
            i += 1
        if i >= n:
            break
        attrs = []
        while body.startswith("#", i):
            j = body.find("[", i)
            if j < 0:
                break
            k = close(body, j, "[", "]")
            attrs.append(flat(body[i:k]))
            i = k
            while i < n and body[i] in " \t\r\n":
                i += 1
        start = i
        # an item ends at ; or at the } closing its first { (at depth 0 of () [] <>)
        depth = 0
        while i < n:
            c = body[i]
            if c in "([":
                depth += 1
            elif c in ")]":
                depth -= 1
            elif c == ";" and depth == 0:
                yield attrs, body[start:i], None
                i += 1
                break
            elif c == "{" and depth == 0:
                k = close(body, i, "{", "}")
                head = body[start:i]
                # `= Struct { .. };`, `= [ .. ];` and the like run on to the ;
                if re.search(r"(^|\s)(const|static|let)\s", head) and "=" in head:
                    j = body.find(";", k)
                    yield attrs, body[start:(n if j < 0 else j)], None
                    i = n if j < 0 else j + 1
                else:
                    yield attrs, head, body[i + 1:k - 1]
                    i = k
                break
            i += 1
        else:
            if body[start:].strip():
                yield attrs, body[start:], None


KEEP = re.compile(r"^#\[(cfg|derive|non_exhaustive|repr|macro_export)\b")


def kept(attrs):
    return " ".join(a for a in attrs if KEEP.match(a))


def tested(attrs):
    return any(re.match(r"#\[cfg\((test|all\(test\b)", a) for a in attrs)


PUB = re.compile(r"^pub(\s|$)")


def fn_sig(head):
    return flat(head)


def walk(path, mod, out, seen, by_path=False):
    if path in seen:
        return
    seen.add(path)
    with open(path, errors="replace") as f:
        body = strip(f.read())
    here = os.path.dirname(path)
    stem = os.path.splitext(os.path.basename(path))[0]
    # a module file's submodules: beside lib.rs/main.rs/mod.rs and a file named
    # by #[path], else in the folder of its name
    sub = here if by_path or stem in ("lib", "main", "mod") else os.path.join(here, stem)
    block(body, mod, out, sub, seen, here)


def block(body, mod, out, sub, seen, at):
    """sub: where its modules' files lie; at: what a #[path] of theirs is relative to"""
    for attrs, head, inner in items(body):
        if tested(attrs):
            continue
        h = flat(head)
        a = kept(attrs)
        pre = f"{mod}: " + (a + " " if a else "")
        m = re.match(r"^(pub(\([^)]*\))?\s+)?mod\s+(?:r#)?([A-Za-z_][A-Za-z0-9_]*)$", h)
        if m:
            name = m.group(3)
            child = f"{mod}::{name}"
            if m.group(1) and not m.group(2):
                out.add(pre + f"pub mod {name}")
            given = next((g.group(1) for x in attrs if (g := re.match(r'#\[path\s*=\s*"([^"]*)"', x))), None)
            if inner is not None:
                within = os.path.normpath(os.path.join(at, given)) if given else os.path.join(sub, name)
                block(inner, child, out, within, seen, within)
                continue
            places = [os.path.join(at, given)] if given else [os.path.join(sub, name + ".rs"), os.path.join(sub, name, "mod.rs")]
            found = next((p for p in map(os.path.normpath, places) if os.path.isfile(p)), None)
            if found is None:
                # its items would be left out without a word, and dependents' tests with them
                sys.exit(f"api.py: no file for module {child}: {' or '.join(os.path.relpath(p, ROOT) for p in places)}")
            walk(found, child, out, seen, given is not None)
            continue
        if h.startswith("impl") or h.startswith("unsafe impl"):
            trait_impl = re.search(r"\bfor\b", re.sub(r"<[^<>]*>", "", h)) is not None
            out.add(pre + h)
            if inner is not None and not trait_impl:
                for ia, ih, _ in items(inner):
                    if tested(ia) or not PUB.match(flat(ih)):
                        continue
                    ik = kept(ia)
                    out.add(f"{mod}: {h} :: " + (ik + " " if ik else "") + fn_sig(re.sub(r"\s*=.*$", "", ih, flags=re.S) if re.match(r"pub\s+const", flat(ih)) else ih))
            continue
        if re.match(r"^#\[macro_export\]", a or "") or ("#[macro_export]" in attrs and h.startswith("macro_rules!")):
            out.add(pre + h)
            continue
        if not PUB.match(h):
            continue
        kind = re.match(r"^pub\s+(?:unsafe\s+|async\s+|const\s+(?=fn)|extern\s+\S+\s+)*(\w+)", h)
        kind = kind.group(1) if kind else ""
        if kind in ("const", "static"):
            out.add(pre + flat(re.split(r"=", h, 1)[0]))
        elif kind == "struct":
            out.add(pre + h)
            if inner is not None:
                for field in split_top(inner):
                    f = flat(re.sub(r"#\[[^\]]*\]", "", field))
                    if PUB.match(f):
                        out.add(pre + h + " :: " + f)
        elif kind in ("enum", "union"):
            out.add(pre + h)
            if inner is not None:
                for v in split_top(inner):
                    v = flat(re.sub(r"#\[(?!cfg)[^\]]*\]", "", v))
                    if v:
                        out.add(pre + h + " :: " + v)
        elif kind == "trait":
            out.add(pre + h)
            if inner is not None:
                for ia, ih, _ in items(inner):
                    ik = kept(ia)
                    out.add(pre + h + " :: " + (ik + " " if ik else "") + flat(ih))
        else:
            # fn, type, use, mod-less others: the header is the promise
            out.add(pre + h)


def split_top(body):
    parts, depth, start = [], 0, 0
    for i, c in enumerate(body):
        if c in "([{<":
            depth += 1
        elif c in ")]}>" and not (c == ">" and body[i - 1] == "-"):
            depth -= 1
        elif c == "," and depth == 0:
            parts.append(body[start:i])
            start = i + 1
    parts.append(body[start:])
    return [p for p in parts if p.strip()]


def api(crate_dir):
    d = os.path.join(ROOT, crate_dir)
    with open(os.path.join(d, "Cargo.toml"), "rb") as f:
        t = tomllib.load(f)
    roots = []
    lib = t.get("lib", {}).get("path", "src/lib.rs")
    if os.path.isfile(os.path.join(d, lib)):
        roots.append(("crate", os.path.join(d, lib)))
    out = set()
    seen = set()
    for mod, path in roots:
        walk(path, mod, out, seen)
    name = t["package"]["name"]
    head = [f"# {name}: its public API (.github/api.py writes this file; docs/design/ci.md, Units and their promises)"]
    return "\n".join(head + sorted(out)) + "\n"


def main():
    args = sys.argv[1:]
    if args and args[0] not in ("--check",):
        sys.stdout.write(api(args[0]))
        return
    stale = []
    for d in members():
        text = api(d)
        path = os.path.join(ROOT, d, NAME)
        old = open(path).read() if os.path.isfile(path) else None
        if old != text:
            if args:
                stale.append(d)
            else:
                with open(path, "w") as f:
                    f.write(text)
                print(f"{d}/{NAME} written", file=sys.stderr)
    if stale:
        for d in stale:
            print(f"::error file={d}/{NAME}::{d}/{NAME} is not the crate's public API: run python3 .github/api.py and commit it", file=sys.stderr)
        sys.exit(1)


if __name__ == "__main__":
    main()
