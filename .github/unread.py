#!/usr/bin/env python3
# "Could not be read" is not "there is nothing": a file a program keeps is read
# with commonty_storage::kept::read, which says none only when there is no
# file. This finds, in the Rust that ships, a read whose error is dropped:
# fs::read, read_to_string or read_dir with .ok(), .unwrap_or..(), .is_ok..(),
# .map_or..(), .into_iter().flatten(), or in `if let Ok` or `let Ok .. else`.
# What the kernel answers (/proc, /sys) is not a file kept.
#   unread.py   print them, file by file
# Tests, with how many each file still has: .github/tests/test_unread.py
import os
import re
import subprocess

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
READ = re.compile(r"\b(?:fs::(?:read|read_to_string|read_dir)|(?<![\w.])(?:read_to_string|read_dir))\s*\(")
CALL = re.compile(r"\s*\.\s*(\w+)\s*(?:::<[^>]*>)?\s*\(")
DROPS = re.compile(r"ok|unwrap_or(_default|_else)?|is_ok(_and)?|map_or(_else)?|into_iter|iter|flatten")
OK = re.compile(r"\blet\s+(?:Some|Ok)\s*\((?:[^()]|\([^()]*\))*\)\s*=\s*(?:std::)?$")


LETTER = re.compile(r"'(?:\\[^']+|\\'|[^\\'])'")
RAW = re.compile(r'(?<!\w)b?r(#*)"')


def closes(s, at):
    """Past the bracket that closes the one at s[at]"""
    depth, i = 0, at
    while i < len(s):
        c = s[i]
        apart = LETTER.match(s, i) if c == "'" else RAW.match(s, i) if c in "br" else None
        if apart and c != "'":
            i = s.find('"' + apart[1], apart.end())
            if i < 0:
                break
            i += 1 + len(apart[1])
            continue
        if apart:
            i = apart.end()
            continue
        if c == '"':
            i += 1
            while i < len(s) and s[i] != '"':
                i += 2 if s[i] == "\\" else 1
        elif c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return len(s)


def ships(text):
    """The text without its comments and its tests, lines kept"""
    text = re.sub(r"(?m)(^|\s)//[^\n]*", r"\1", text)
    out, at = [], 0
    for m in re.finditer(r"#\[cfg\((?:all\()?(?:any\()?test\b[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?(?:mod|fn|impl|const|static)\b", text):
        if m.start() < at:
            continue
        brace, semi = text.find("{", m.end()), text.find(";", m.end())
        end = semi + 1 if brace < 0 or 0 <= semi < brace else closes(text, brace)
        out += [text[at:m.start()], "\n" * text.count("\n", m.start(), end)]
        at = end
    return "".join(out) + text[at:]


def found(text):
    """The lines of a file on which a read's error is dropped"""
    text, lines = ships(text), []
    for m in READ.finditer(text):
        end = closes(text, m.end() - 1)
        if re.match(r'\s*(?:&?format!\()?"/(?:proc|sys)[/"]', text[m.end():end]):
            continue
        drops = bool(OK.search(text[max(0, m.start() - 160):m.start()]))
        while not drops:
            call = CALL.match(text, end)
            if not call:
                break
            drops = bool(DROPS.fullmatch(call[1]))
            end = closes(text, call.end() - 1)
        if drops:
            lines.append(text.count("\n", 0, m.start()) + 1)
    return lines


def each(look, root=ROOT):
    """{file: what look finds in it}, of the Rust that ships in core/ and app/"""
    names = subprocess.run(["git", "ls-files", "--", "core/*.rs", "app/*.rs"], cwd=root, check=True, capture_output=True, text=True).stdout.split()
    out = {}
    for n in names:
        parts = n.split("/")
        if {"tests", "benches", "examples", "testing"} & set(parts) or re.search(r"(^|_)tests?\.rs$|^e2e", parts[-1]):
            continue
        with open(os.path.join(root, n), encoding="utf-8") as f:
            got = look(f.read())
        if got:
            out[n] = got
    return out


def now(root=ROOT):
    """{file: its lines}, of core/ and app/"""
    return each(found, root)


if __name__ == "__main__":
    for name, lines in now().items():
        print(f"{name}: {', '.join(map(str, lines))}")
