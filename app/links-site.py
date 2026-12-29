"""For app/links-site.nix: the kit's styles without the rules the page a link opens has nothing for. A rule stays if every class and
every c- element of one of its selectors is a word in a script the page can load, or in its index.html; tests/links/page.mjs holds
that none is missed.

  python3 links-site.py <the page's files>"""

import pathlib
import re
import sys

IMPORT = re.compile(r"""(?:\bfrom|\bimport|\bimport\(|\bscript\()\s*["'](\.{1,2}/[\w./-]+\.js)["']""")
# an icon's classes are put together from its name and its size (kit/dom.js): i-download, s20
BUILT = re.compile(r"i-(?=[\w-])|s(?=\d+$)")
NAME = re.compile(r"\.(-?[A-Za-z_][\w-]*)|(?<![\w.#-])(c-[\w-]+)")


def reached(start):
    """The scripts that can be loaded from `start` on."""
    seen, todo = set(), list(start)
    while todo:
        at = todo.pop().resolve()
        if at not in seen:
            seen.add(at)
            todo += [at.parent / name for name in IMPORT.findall(at.read_text())]
    return seen


def blocks(css):
    """Each rule's head and its body, or None where it has none (`@import x;`)."""
    at = 0
    while found := re.compile(r"[^{;]*[{;]").match(css, at):
        head, at = found.group()[:-1].strip(), found.end()
        if found.group()[-1] == ";":
            yield head, None
            continue
        start, deep = at, 1
        while deep:
            deep += {"{": 1, "}": -1}.get(css[at], 0)
            at += 1
        yield head, css[start : at - 1]
    if css[at:].strip():
        sys.exit(f"links-site.py: not understood: {css[at:][:80]!r}")


def selectors(head):
    """Split at the commas that are in no brackets."""
    out, deep = [""], 0
    for c in head:
        deep += (c in "([") - (c in ")]")
        if c == "," and not deep:
            out.append("")
        else:
            out[-1] += c
    return out


def used(css, words):
    out = []
    for head, body in blocks(css):
        if head == "@font-face":
            continue  # page.css says them its own way
        if head.startswith(("@media", "@supports", "@container")):
            body = used(body, words)
            if body:
                out.append(f"{head} {{\n{body}}}\n")
        elif body is None or head.startswith("@"):
            out.append(f"{head};\n" if body is None else f"{head} {{{body}}}\n")
        # what a rule is not for (`:not(.x)`) need not be there
        elif any(all(a in words or b in words or (a and BUILT.sub("", a, count=1) in words and BUILT.match(a)) for a, b in NAME.findall(re.sub(r":(not|is|where|has)\(.*\)", "", s))) for s in selectors(head)):
            out.append(f"{head} {{{body}}}\n")
    return "".join(out)


if __name__ == "__main__":
    site = pathlib.Path(sys.argv[1])
    scripts = reached((site / "site").glob("*.js"))
    words = set(re.findall(r"[\w-]+", " ".join(p.read_text() for p in [site / "index.html", *scripts])))
    kit = site / "kit/kit.css"
    kit.write_text(used(re.sub(r"/\*.*?\*/", "", kit.read_text(), flags=re.S), words))
