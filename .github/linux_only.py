#!/usr/bin/env python3
"""Whether a change to a Rust file touches only code that is compiled for
Linux alone (.github/changes.py): every changed line wholly inside an item
whose #[cfg(...)] is false on Windows and on macOS, whatever else it names.
Fail safe: anything this does not understand (a predicate it cannot read, a
literal it cannot follow, a line outside any such item) answers False, and
the change asks for Windows and the Macs."""
import itertools
import re

# what each system says for the cfg names that tell systems apart
SYSTEMS = {
    "linux": {"target_os": "linux", "target_family": "unix", "unix": True, "windows": False, "target_vendor": "unknown"},
    "android": {"target_os": "android", "target_family": "unix", "unix": True, "windows": False, "target_vendor": "unknown"},
    "macos": {"target_os": "macos", "target_family": "unix", "unix": True, "windows": False, "target_vendor": "apple"},
    "windows": {"target_os": "windows", "target_family": "windows", "unix": False, "windows": True, "target_vendor": "pc"},
}
KNOWN = {"target_os", "target_family", "target_vendor", "unix", "windows"}
# names any build may set either way (features, test, the architecture...)
FREE_LIMIT = 10


class Unclear(Exception):
    pass


def parse(pred):
    """A cfg predicate as a tree: ("all"|"any", [..]), ("not", x), ("is", name), ("eq", name, value)"""
    toks = re.findall(r'"(?:[^"\\]|\\.)*"|[A-Za-z_][A-Za-z0-9_]*|[(),=]|\S', pred)
    pos = 0

    def take(expect=None):
        nonlocal pos
        if pos >= len(toks):
            raise Unclear("the predicate ends early")
        t = toks[pos]
        if expect is not None and t != expect:
            raise Unclear(f"{expect!r} expected, not {t!r}")
        pos += 1
        return t

    def peek():
        if pos >= len(toks):
            raise Unclear("the predicate ends early")
        return toks[pos]

    def expr():
        name = take()
        if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", name):
            raise Unclear(f"not a cfg name: {name!r}")
        if pos < len(toks) and toks[pos] == "(" and name in ("all", "any", "not"):
            take("(")
            args = []
            while peek() != ")":
                args.append(expr())
                if peek() == ",":
                    take(",")
                elif peek() != ")":
                    raise Unclear(f"',' or ')' expected, not {peek()!r}")
            take(")")
            if name == "not":
                if len(args) != 1:
                    raise Unclear("not() takes one predicate")
                return ("not", args[0])
            return (name, args)
        if pos < len(toks) and toks[pos] == "=":
            take("=")
            value = take()
            if not value.startswith('"'):
                raise Unclear(f"a string expected, not {value!r}")
            return ("eq", name, value[1:-1])
        return ("is", name)

    tree = expr()
    if pos != len(toks):
        raise Unclear(f"left over: {' '.join(toks[pos:])}")
    return tree


def atoms(tree, out):
    kind = tree[0]
    if kind in ("all", "any"):
        for t in tree[1]:
            atoms(t, out)
    elif kind == "not":
        atoms(tree[1], out)
    elif tree[1] not in KNOWN:
        out.add(tree[1:])
    return out


def value(tree, system, free):
    kind = tree[0]
    if kind == "all":
        return all(value(t, system, free) for t in tree[1])
    if kind == "any":
        return any(value(t, system, free) for t in tree[1])
    if kind == "not":
        return not value(tree[1], system, free)
    if tree[1] in KNOWN:
        said = SYSTEMS[system][tree[1]]
        return said if kind == "is" else said == tree[2]
    return free[tree[1:]]


def linux_only(pred):
    """True when the predicate is false on Windows and on macOS for every
    setting of the names that do not tell systems apart"""
    tree = parse(pred)
    free = sorted(atoms(tree, set()))
    if len(free) > FREE_LIMIT:
        raise Unclear("too many names to try")
    for bits in itertools.product([False, True], repeat=len(free)):
        setting = dict(zip(free, bits))
        if value(tree, "macos", setting) or value(tree, "windows", setting):
            return False
    return True


def code(text):
    """The text with comments, strings and character literals blanked
    (newlines kept), so brackets can be counted"""
    out, i, n = [], 0, len(text)
    while i < n:
        c = text[i]
        if text.startswith("//", i):
            j = text.find("\n", i)
            j = n if j < 0 else j
            out.append(" " * (j - i))
            i = j
        elif text.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif text.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            if depth:
                raise Unclear("an unclosed comment")
            out.append(re.sub(r"[^\n]", " ", text[i:j]))
            i = j
        elif re.match(r'b?r#*"', text[i:i + 40]):
            m = re.match(r'b?r(#*)"', text[i:])
            end = '"' + m.group(1)
            j = text.find(end, i + m.end())
            if j < 0:
                raise Unclear("an unclosed raw string")
            j += len(end)
            out.append(re.sub(r"[^\n]", " ", text[i:j]))
            i = j
        elif c == '"' or text.startswith('b"', i):
            j = i + (2 if c == "b" else 1)
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            if j >= n:
                raise Unclear("an unclosed string")
            out.append(re.sub(r"[^\n]", " ", text[i:j + 1]))
            i = j + 1
        elif c == "'":
            m = re.match(r"'(\\(x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]{1,6}\}|.)|[^\\'\n])'", text[i:])
            if m:
                out.append(" " * m.end())
                i += m.end()
            elif re.match(r"'[A-Za-z_][A-Za-z0-9_]*", text[i:]):
                out.append(c)
                i += 1
            else:
                raise Unclear("a quote this does not follow")
        else:
            out.append(c)
            i += 1
    return "".join(out)


ATTR = re.compile(r"#\s*\[\s*cfg\s*\(")


def spans(text):
    """The 1-based line ranges (first, last) of items under a Linux-only
    #[cfg(...)], the attribute itself included; the whole file for a
    Linux-only #![cfg(...)] at its top"""
    src = code(text)
    line_of = lambda k: src.count("\n", 0, k) + 1  # noqa: E731
    out = []
    inner = re.match(r"\s*#!\s*\[\s*cfg\s*\(", src)
    if inner:
        close = match_close(src, inner.end() - 1, "(", ")")
        if linux_only(text[inner.end():close]):
            return [(1, src.count("\n") + 1)]
    for m in ATTR.finditer(src):
        start = m.start()
        close = match_close(src, m.end() - 1, "(", ")")
        if not linux_only(text[m.end():close]):
            continue
        k = src.index("]", close) + 1
        # the item: to its matching } or to its ; at depth 0, whichever comes first
        depth, j = 0, k
        while j < len(src):
            ch = src[j]
            if ch in "([":
                depth += 1
            elif ch in ")]":
                depth -= 1
            elif ch == "{" and depth == 0:
                j = match_close(src, j, "{", "}")
                break
            elif ch == ";" and depth == 0:
                break
            j += 1
        else:
            raise Unclear("an item that does not end")
        out.append((line_of(start), line_of(j)))
    return out


def match_close(src, open_at, a, b):
    depth = 0
    for j in range(open_at, len(src)):
        if src[j] == a:
            depth += 1
        elif src[j] == b:
            depth -= 1
            if depth == 0:
                return j
    raise Unclear(f"an unclosed {a}")


def inside(lines, text):
    s = spans(text)
    return all(any(a <= n <= b for a, b in s) for n in lines)


def change_is_linux_only(head, base, added, removed):
    """added: head's changed line numbers; removed: base's. True only when
    every one of them sits wholly inside a Linux-only item; any doubt is False"""
    if not added and not removed:
        return False
    try:
        if added and (head is None or not inside(added, head)):
            return False
        if removed and (base is None or not inside(removed, base)):
            return False
        return True
    except (Unclear, ValueError, IndexError):
        return False
