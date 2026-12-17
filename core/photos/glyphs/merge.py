# merge.py <base fonts dir> <cjk glyphs dir> <out dir>: each range is the base file byte for byte,
# or the base font stack with the CJK glyphs it lacks appended (base wins)
import os
import sys

CJK = {
    "Noto Sans Regular": "NotoSansCJKsc-Regular",
    "Noto Sans Medium": "NotoSansCJKsc-Medium",
    "Noto Sans Italic": "NotoSansCJKsc-Regular",
    "Noto Sans Devanagari Regular v1": None,
}


# Hangul Jamo and U+2E80 up (radicals, kana, ideographs, Hangul, fullwidth forms);
# below that the base covers Latin, Greek, Cyrillic, punctuation and symbols alone
def wanted(cp):
    return 0x1100 <= cp <= 0x11FF or cp >= 0x2E80


def varint(b, i):
    r = s = 0
    while True:
        c = b[i]
        i += 1
        r |= (c & 0x7F) << s
        s += 7
        if c < 0x80:
            return r, i


def put_varint(n):
    out = bytearray()
    while True:
        if n < 0x80:
            out.append(n)
            return bytes(out)
        out.append(n & 0x7F | 0x80)
        n >>= 7


def fields(b):
    i = 0
    while i < len(b):
        key, i = varint(b, i)
        if key & 7 == 0:
            v, i = varint(b, i)
        elif key & 7 == 2:
            n, i = varint(b, i)
            v = b[i : i + n]
            i += n
        else:
            raise ValueError(f"wire type {key & 7}")
        yield key >> 3, v


def lenfield(num, v):
    return put_varint(num << 3 | 2) + put_varint(len(v)) + v


def glyph_id(g):
    return next(v for f, v in fields(g) if f == 1)


def stack_glyphs(pbf):
    for f, stack in fields(pbf):
        if f == 1:
            for g, glyph in fields(stack):
                if g == 3:
                    yield glyph


def merge(base, cjk):
    top = list(fields(base))
    assert len(top) == 1 and top[0][0] == 1 and lenfield(1, top[0][1]) == base, "one font stack per base file"
    have = {glyph_id(g) for g in stack_glyphs(base)}
    extra = sorted(
        (g for g in stack_glyphs(cjk) if glyph_id(g) not in have and wanted(glyph_id(g))),
        key=glyph_id,
    )
    if not extra:
        return base
    return lenfield(1, top[0][1] + b"".join(lenfield(3, g) for g in extra))


def main(base_dir, cjk_dir, out_dir):
    assert sorted(d for d in os.listdir(base_dir) if os.path.isdir(os.path.join(base_dir, d))) == sorted(CJK)
    for stack, source in sorted(CJK.items()):
        os.makedirs(os.path.join(out_dir, stack))
        for start in range(0, 65536, 256):
            name = f"{start}-{start + 255}.pbf"
            with open(os.path.join(base_dir, stack, name), "rb") as f:
                data = f.read()
            if source:
                with open(os.path.join(cjk_dir, source, name), "rb") as f:
                    data = merge(data, f.read())
            with open(os.path.join(out_dir, stack, name), "wb") as f:
                f.write(data)


if __name__ == "__main__":
    main(*sys.argv[1:])
