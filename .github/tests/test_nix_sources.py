#!/usr/bin/env python3
"""What a crate compiles in is in its Nix package's source. Cargo builds from
the whole checkout, so its runs stay green when a package's source list
leaves out a file a crate reads with include_str!, include_bytes! or include!,
or its build.rs: only the Nix build fails, hours later (2026-12-22, Passwords'
sign-in pages and build.rs, 24dcbe934). Read from the files, no evaluation, in
seconds.

- a package built through Cargo from rust.nix's cargoSource (app/package.nix,
  app/android.nix) or `alone` (the Workers): every crate it builds (its `-p`
  crates, or the crate it `cd`s into, and their path dependencies) has each
  file it compiles in, outside cfg(test), and its build.rs, in the members'
  manifests, src/ and benches/ or the list given to cargoSource;
- a crate whose source a crate2nix package narrows (core/*/package.nix,
  app/package.nix's overrides): the same for that crate, in what it lists.

python3 -B .github/tests/test_nix_sources.py [root]
"""
import os
import pathlib
import re
import sys
import tomllib
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
INCLUDE = re.compile(r'\binclude(?:_str|_bytes)?!\(\s*(?:"((?:[^"\\]|\\.)*)"|concat!\(\s*env!\(\s*"CARGO_MANIFEST_DIR"\s*\)\s*,\s*"([^"]*)"\s*\))')


def members(root):
    ws = tomllib.loads((root / "Cargo.toml").read_text())["workspace"]
    shared = {k: v["path"] for k, v in ws.get("dependencies", {}).items() if isinstance(v, dict) and "path" in v}
    crates = {}
    for d in ws["members"]:
        manifest = tomllib.loads((root / d / "Cargo.toml").read_text())
        deps, dev = set(), set()

        def take(table, into):
            for k, spec in (table or {}).items():
                if isinstance(spec, dict) and "path" in spec:
                    into.add(os.path.normpath(os.path.join(d, spec["path"])))
                elif isinstance(spec, dict) and spec.get("workspace") and k in shared:
                    into.add(os.path.normpath(shared[k]))

        tables = [manifest] + list(manifest.get("target", {}).values())
        for t in tables:
            take(t.get("dependencies"), deps)
            take(t.get("build-dependencies"), deps)
            take(t.get("dev-dependencies"), dev)
        crates[manifest["package"]["name"]] = {"dir": d, "deps": deps, "dev": dev}
    return crates


def strip_comments(text):
    return re.sub(r"//[^\n]*", "", text)


def test_spans(text):
    """Spans of `#[cfg(test)] mod x { ... }` blocks"""
    spans = []
    for m in re.finditer(r"#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{", text):
        depth, i = 1, m.end()
        while i < len(text) and depth:
            depth += {"{": 1, "}": -1}.get(text[i], 0)
            i += 1
        spans.append((m.start(), i))
    return spans


def compiled_in(root, crate_dir):
    """(file, path it reads) for each include outside cfg(test), in a crate's
    src/ and build.rs; a file that only a cfg(test) `mod x;` names is a test's"""
    base = root / crate_dir
    files = sorted((base / "src").rglob("*.rs")) if (base / "src").is_dir() else []
    if (base / "build.rs").is_file():
        files.append(base / "build.rs")
    test_files = set()
    for f in files:
        text = strip_comments(f.read_text(errors="replace"))
        for m in re.finditer(r"#\[cfg\(test\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;", text):
            here = f.parent if f.name in ("mod.rs", "lib.rs", "main.rs") else f.parent / f.stem
            for c in (here / f"{m.group(1)}.rs", here / m.group(1) / "mod.rs"):
                test_files.add(c)
    out = []
    for f in files:
        if f in test_files or any(p in test_files for p in f.parents):
            continue
        text = strip_comments(f.read_text(errors="replace"))
        spans = test_spans(text)
        for m in INCLUDE.finditer(text):
            if any(a <= m.start() < b for a, b in spans):
                continue
            if m.group(1) is not None:
                p = os.path.normpath(os.path.join(os.path.relpath(f.parent, root), m.group(1)))
            else:
                p = os.path.normpath(os.path.join(crate_dir, m.group(2).lstrip("/")))
            if "{" in p or "$" in p:
                continue
            out.append((os.path.relpath(f, root), p))
    return out


def nix_list(text, start):
    """The paths of the Nix list opening at `start` (its `[`)"""
    depth, i = 0, start
    while True:
        depth += {"[": 1, "]": -1}.get(text[i], 0)
        i += 1
        if depth == 0:
            break
    body = re.sub(r"#[^\n]*", "", text[start:i])
    return re.findall(r"(?<![\w$])(\.{1,2}/[\w./-]*)", body)


def covered(path, roots):
    return any(path == r or path.startswith(r.rstrip("/") + "/") for r in roots)


def closure(crates, names, with_dev=()):
    by_dir = {c["dir"]: c for c in crates.values()}
    seen, stack = set(), [crates[n]["dir"] for n in names if n in crates]
    stack += [d for n in with_dev if n in crates for d in crates[n]["dev"]]
    while stack:
        d = stack.pop()
        if d in seen or d not in by_dir:
            continue
        seen.add(d)
        stack += by_dir[d]["deps"]
    return seen


def problems(root):
    root = pathlib.Path(root)
    crates = members(root)
    by_dir = {c["dir"]: n for n, c in crates.items()}
    out = []
    nix_files = sorted(set(root.glob("app/*.nix")) | set(root.glob("core/*/package.nix")) | set(root.glob("core/*/*.nix")))
    for nf in nix_files:
        text = nf.read_text()
        here = os.path.relpath(nf.parent, root)
        rel = lambda p: os.path.normpath(os.path.join(here, p))  # noqa: E731
        # Cargo builds from cargoSource: the crates it builds
        for m in re.finditer(r'cargoSource\s*\[|\.alone "([\w-]+)"', text):
            extra = [] if m[1] else [rel(p) for p in nix_list(text, m.end() - 1)]
            built = {m[1]} if m[1] else set(re.findall(r'"-p"\s+"([\w-]+)"', text)) | set(re.findall(r"(?<![\w-])-p ([\w-]+)", text))
            tested = set()
            t = re.search(r"cargoTestFlags\s*=\s*\[(.*?)\];", text, re.S)
            if t:
                tested = set(re.findall(r'"-p"\s+"([\w-]+)"', t.group(1)))
                # without its -p a crate's name is a filter, which nearly no test's name matches
                for n in sorted(set(re.findall(r'"(\w[\w-]*)"', t.group(1))) & set(crates) - tested):
                    out.append(f"{nf.relative_to(root)}: {n} in cargoTestFlags has no \"-p\" before it")
            for d in re.findall(r"\bcd ([\w/-]+)", text):
                if d in by_dir:
                    built.add(by_dir[d])
            if not built:
                continue
            dirs = closure(crates, built, tested)
            for d in sorted(dirs):
                if (root / d / "build.rs").is_file() and not covered(f"{d}/build.rs", extra):
                    out.append(f"{nf.relative_to(root)}: {d}/build.rs (a build script) is not in its cargoSource list")
                for f, p in compiled_in(root, d):
                    if not covered(p, extra) and not any(covered(p, [o]) for c in dirs for o in
                                                         (f"{c}/Cargo.toml", f"{c}/src", f"{c}/benches")):
                        out.append(f"{nf.relative_to(root)}: {p} ({f} compiles it in) is not in its cargoSource list")
        # crate2nix overrides narrowing a crate's source to a list
        for m in re.finditer(r'([\w-]+)\s*=\s*src\s+(\.{1,2}/[\w./-]*)\s*\[', text):
            name, listed = m.group(1), [rel(p) for p in nix_list(text, m.end() - 1)]
            out += narrowed(root, crates, nf, name, listed)
        for m in re.finditer(r'([\w-]+)\s*=\s*lib\.fileset\.toSource\s*\{\s*root\s*=\s*(\.{1,2}/[\w./-]*)\s*;\s*fileset\s*=\s*lib\.fileset\.unions\s*\[', text):
            name, listed = m.group(1), [rel(p) for p in nix_list(text, m.end() - 1)]
            out += narrowed(root, crates, nf, name, listed)
        # `crate ./dir`: a helper giving the crate its manifest and src/ alone
        helper = re.search(r"\bcrate\s*=\s*dir:\s*lib\.fileset\.toSource\s*\{.*?unions\s*\[(.*?)\]", text, re.S)
        if helper:
            parts = re.findall(r'dir \+ "(/[\w./-]+)"', helper.group(1))
            for m in re.finditer(r'([\w-]+)\s*=\s*_:\s*\{\s*src\s*=\s*crate\s+(\.{1,2}/[\w./-]*)\s*;', text):
                d = rel(m.group(2))
                out += narrowed(root, crates, nf, m.group(1), [d + p for p in parts])
    return out


def narrowed(root, crates, nf, name, listed):
    if name not in crates:
        return []
    d = crates[name]["dir"]
    out = []
    if (root / d / "build.rs").is_file() and not covered(f"{d}/build.rs", listed):
        out.append(f"{nf.relative_to(root)}: {d}/build.rs (a build script) is not in {name}'s source")
    for f, p in compiled_in(root, d):
        if not covered(p, listed):
            out.append(f"{nf.relative_to(root)}: {p} ({f} compiles it in) is not in {name}'s source")
    return out


class NixSources(unittest.TestCase):
    def test_every_file_a_crate_compiles_in_is_in_its_package(self):
        self.assertEqual(problems(ROOT), [])

    def test_it_finds_a_missing_file_and_build_script(self):
        import tempfile
        with tempfile.TemporaryDirectory() as t:
            t = pathlib.Path(t)
            (t / "Cargo.toml").write_text('[workspace]\nmembers = ["app/one", "core/two"]\n')
            for d, name, deps in (("app/one", "one", '[dependencies]\ntwo = { path = "../../core/two" }\n'),
                                  ("core/two", "two", "")):
                (t / d / "src").mkdir(parents=True)
                (t / d / "Cargo.toml").write_text(f'[package]\nname = "{name}"\n{deps}')
            (t / "core/two/src/lib.rs").write_text(
                'const P: &str = include_str!("../pages/a.html");\n'
                '#[cfg(test)]\nmod tests { const F: &[u8] = include_bytes!("../fixtures/x"); }\n')
            (t / "core/two/build.rs").write_text("fn main() {}\n")
            (t / "app/one/src/lib.rs").write_text("")
            nix = ('{ pkgs, lib }: let rust = import ../core/rust.nix { inherit pkgs lib; }; in {\n'
                   '  src = rust.cargoSource [ ./x ];\n  cargoBuildFlags = [ "-p" "one" ];\n}\n')
            (t / "app/package.nix").write_text(nix)
            found = problems(t)
            self.assertEqual(sorted(found), [
                "app/package.nix: core/two/build.rs (a build script) is not in its cargoSource list",
                "app/package.nix: core/two/pages/a.html (core/two/src/lib.rs compiles it in) is not in its cargoSource list"])
            (t / "app/package.nix").write_text(nix.replace("./x", "./x ../core/two/build.rs ../core/two/pages"))
            self.assertEqual(problems(t), [])
            # a Worker's: nothing beside its members' src/
            (t / "core/one").mkdir()
            (t / "core/one/worker.nix").write_text('src = (import ../rust.nix { }).alone "two";\n')
            self.assertEqual([f.split(": ")[1].split(" ")[0] for f in problems(t)], ["core/two/build.rs", "core/two/pages/a.html"])

    # A package's source leaves a crate's tests/ out (cargoSource takes the
    # manifests, src/ and benches/), and Cargo reads every [[test]] a manifest
    # names before it builds anything: one names a file that is not there, and
    # every package with that crate fails at its first step (2026-12-23,
    # scale_pins, os.yml rust-checks). A test gated by features gates itself
    # in its own file, `#![cfg(feature = ...)]`
    def test_no_manifest_names_a_test_target(self):
        ws = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]
        named = [d for d in ws["members"] if "test" in tomllib.loads((ROOT / d / "Cargo.toml").read_text())]
        self.assertEqual(named, [], "gate the test in its own file instead of a [[test]] entry")


if __name__ == "__main__":
    if len(sys.argv) > 1 and not sys.argv[1].startswith("-"):
        found = problems(sys.argv[1])
        print("\n".join(found) or "ok")
        sys.exit(1 if found else 0)
    unittest.main()
