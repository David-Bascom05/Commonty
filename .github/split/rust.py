# Just enough Rust to cut a file at its top-level items, a match at its arms
# and a block at its statements: strings, comments and brackets are known, so
# nothing inside them is taken for code.
import functools
import re

TOKEN = re.compile(r"""//[^\n]*|/\*|(?<!\w)b?r(\#*)"|"(?:[^"\\]|\\.)*"|b?'(?:\\(?:x..|u\{[0-9a-fA-F_]+\}|.)|[^\\'])'""", re.S)
BLANK = re.compile(r"[^\n]")


@functools.cache
def code(text):
    """The text with strings and comments blanked, the same length"""
    out, at = [], 0
    while m := TOKEN.search(text, at):
        j = m.end()
        if m[0] == "/*":
            deep = 1
            while deep and j < len(text):
                n = re.compile(r"/\*|\*/").search(text, j)
                if not n:
                    j = len(text)
                    break
                deep, j = deep + (1 if n[0] == "/*" else -1), n.end()
        elif m[1] is not None:
            j = text.index('"' + m[1], j) + 1 + len(m[1])
        out += [text[at:m.start()], BLANK.sub(" ", text[m.start():j])]
        at = j
    return "".join(out) + text[at:]


def pieces(text, ends):
    """text cut after each place `ends(code, i, depth)` says, whole lines, what
    stands before a piece (comments, attributes, blank lines) with it"""
    bare, depth, at, out = code(text), 0, 0, []
    i = 0
    while i < len(bare):
        c = bare[i]
        if c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
        if depth == 0 and ends(bare, i):
            j = text.find("\n", i)
            j = len(text) if j < 0 else j + 1
            out.append(text[at:j])
            at = i = j
            continue
        i += 1
    if text[at:].strip():
        out.append(text[at:])
    return out


def item_ends(bare, i):
    if bare[i] == ";":
        return True
    # `struct X {}` ends here; `= {...};` and `#[cfg(..)]` do not
    return bare[i] == "}" and not re.match(r"\s*[;,.?)]", bare[i + 1:i + 40]) and not re.search(r"=\s*$", bare[:i][-2:])


NAME = re.compile(r"(?m)^(?:pub(?:\([^)]*\))? )?(?:const fn|unsafe fn|fn|const|static|struct|enum|type|trait|mod|macro_rules!) (\w+)|^(?:pub )?(use|impl)\b")


def items(text):
    """[(name, text)] of a file's top level; `use`, `impl X` by what they say"""
    out = []
    for p in pieces(text, item_ends):
        m = NAME.search(code(p))
        name = m[1] if m and m[1] else None
        if m and m[2] == "impl":
            name = "impl " + re.search(r"impl\b.*?(?:for )?(\w+)\s*\{", code(p))[1]
        elif m and m[2] == "use" or name is None:
            name = " ".join(re.sub(r"(?m)^\s*(//.*|#.*)$", "", p).split())
        out.append((name, p))
    return out


def body(text):
    """(up to and with the first `{` at the top, the inside, the rest)"""
    bare = code(text)
    deep = 0
    for i, c in enumerate(bare):
        if c == "{" and deep == 0:
            a = i
            break
        deep += (c in "([") - (c in ")]")
    deep = 0
    for j in range(a, len(bare)):
        deep += (bare[j] in "([{") - (bare[j] in ")]}")
        if deep == 0:
            return text[:a + 1] + "\n", text[text.index("\n", a) + 1:text.rindex("\n", 0, j) + 1], text[text.rindex("\n", 0, j) + 1:]


def arms(inside):
    """A match's arms, each with the comments before it"""
    def ends(bare, i):
        if bare[i] == ",":
            return True
        if bare[i] != "}":
            return False
        rest = bare[i + 1:i + 200]
        # a block's end is an arm's only after `=> {`, and with no comma
        line = bare[:i + 1]
        deep = 0
        for k in range(i, -1, -1):
            deep += (line[k] in ")]}") - (line[k] in "([{")
            if deep == 0:
                return line[:k].rstrip().endswith("=>") and not re.match(r"\s*,", rest)
        return False
    return pieces(inside, ends)


def statements(inside):
    def ends(bare, i):
        if bare[i] == ";":
            return True
        return bare[i] == "}" and not re.match(r"\s*(;|\.|\?|\)|else\b)", bare[i + 1:i + 80])
    return pieces(inside, ends)


@functools.cache
def words(text):
    """The names in the code, and those a format string takes in capitals"""
    bare = code(text)
    found = set(re.findall(r"[A-Za-z_]\w*", bare))
    for m in re.finditer(r"\{([A-Z][A-Z0-9_]+)\}", text):
        if bare[m.start()] == " ":
            found.add(m[1])
    return found


def takes(text, name, item):
    """Whether the code uses this item: a function by calling it or handing it on, never a field, a path's end or a local of its name"""
    if not re.search(rf"(?m)^(?:pub(?:\([^)]*\))? )?(?:const )?fn {name}\b", item):
        return name in words(text)
    # a function or a closure of that name inside it is its own
    if re.search(rf"(?m)^\s+(?:let|fn) {name}\b", code(text)):
        return False
    return bool(re.search(rf"(?<![\w.:]){name}\s*\(|\b(?:map|for_each|and_then|spawn|filter|filter_map)\({name}\)", re.sub(rf"\bfn {name}\b", "", code(text))))
