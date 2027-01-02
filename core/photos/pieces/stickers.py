#!/usr/bin/env python3
"""The stickers that come with the app, drawn by us as a few shapes each and
written to src/stickers.json. Run it after a change here."""
import json
import math
import pathlib

OUT = []
INK, WHITE = "#2B2F36", "#FFFFFF"
RED, CORAL, ORANGE, YELLOW, GREEN, LEAF, TEAL, SKY, BLUE, VIOLET, PINK, BROWN, CREAM, GREY = (
    "#E5484D", "#FF7A66", "#F59A2F", "#FFCF4A", "#3DA35D", "#7BC47F", "#2BA8A0", "#8CCBF2", "#3B7DDD", "#8A63D2", "#F58DB5", "#9A6545", "#FFF3DC", "#C9D1D9")


def n(v):
    return f"{v:.2f}".rstrip("0").rstrip(".")


def j(*a):
    return " ".join(x if isinstance(x, str) else n(x) for x in a)


def fill(color, d):
    return {"d": d, "color": color}


def line(color, width, d):
    return {"d": d, "color": color, "line": width}


def oval(x, y, rx, ry=None):
    ry = ry or rx
    k, m = rx * 0.5523, ry * 0.5523
    return j("M", x + rx, y, "C", x + rx, y + m, x + k, y + ry, x, y + ry, "C", x - k, y + ry, x - rx, y + m, x - rx, y,
             "C", x - rx, y - m, x - k, y - ry, x, y - ry, "C", x + k, y - ry, x + rx, y - m, x + rx, y, "Z")


def box(x, y, w, h, r=0):
    r = min(r, w / 2, h / 2)
    k = r * 0.4477
    if not r:
        return j("M", x, y, "L", x + w, y, "L", x + w, y + h, "L", x, y + h, "Z")
    return j("M", x + r, y, "L", x + w - r, y, "C", x + w - k, y, x + w, y + k, x + w, y + r, "L", x + w, y + h - r,
             "C", x + w, y + h - k, x + w - k, y + h, x + w - r, y + h, "L", x + r, y + h, "C", x + k, y + h, x, y + h - k, x, y + h - r,
             "L", x, y + r, "C", x, y + k, x + k, y, x + r, y, "Z")


def poly(*p):
    return j("M", *p[0], *sum((["L", *q] for q in p[1:]), []), "Z")


def star(x, y, r, inner=0.45, points=5, turn=-90):
    return poly(*[(x + (r if i % 2 == 0 else r * inner) * math.cos(math.radians(turn + i * 180 / points)),
                   y + (r if i % 2 == 0 else r * inner) * math.sin(math.radians(turn + i * 180 / points))) for i in range(points * 2)])


def heart(x, y, s):
    p = lambda a, b: (x + a * s, y + b * s)
    return j("M", *p(0, 0.42), "C", *p(-0.22, 0.24), *p(-0.5, 0.06), *p(-0.5, -0.17), "C", *p(-0.5, -0.5), *p(-0.12, -0.5), *p(0, -0.22),
             "C", *p(0.12, -0.5), *p(0.5, -0.5), *p(0.5, -0.17), "C", *p(0.5, 0.06), *p(0.22, 0.24), *p(0, 0.42), "Z")


def sticker(set_, name, *parts):
    OUT.append({"name": name, "set": set_, "parts": list(parts)})


# Love
sticker("Love", "heart", fill(RED, heart(50, 52, 92)), line("#FFFFFF88", 6, "M 20 40 Q 21 26 33 24"))
sticker("Love", "hearts", fill(PINK, heart(66, 36, 56)), fill(RED, heart(36, 62, 62)), line("#FFFFFF88", 4, "M 15 55 Q 16 46 24 44"))
sticker("Love", "letter", fill(CREAM, box(6, 22, 88, 60, 6)), line("#E2CFA6", 3, "M 10 78 L 40 50 M 90 78 L 60 50"), fill("#F7E3BC", "M 8 25 L 92 25 L 54 58 Q 50 61 46 58 Z"), fill(RED, heart(50, 56, 26)))
sticker("Love", "rings", line("#E0A93B", 8, oval(36, 60, 25)), line("#F3C65C", 8, oval(64, 60, 25)), fill(SKY, poly((64, 36), (54, 24), (59, 16), (69, 16), (74, 24))), fill("#C9E8FB", poly((64, 36), (58, 24), (70, 24))))
# Party
sticker("Party", "balloon", line(INK, 1.6, "M 50 72 Q 42 82 52 90 Q 56 94 52 99"), fill(RED, "M 50 3 C 76 3 84 24 80 40 C 76 56 60 68 50 70 C 40 68 24 56 20 40 C 16 24 24 3 50 3 Z"), fill(RED, poly((44, 75), (50, 67), (56, 75))), line("#FFFFFF99", 6, "M 32 34 Q 31 20 42 15"))
sticker("Party", "balloons",
        line(INK, 1.4, "M 30 52 Q 40 76 50 96 M 70 52 Q 62 76 50 96 M 50 46 L 50 96"),
        fill(BLUE, oval(28, 36, 20, 24)), fill(YELLOW, oval(72, 36, 20, 24)), fill(CORAL, oval(50, 27, 21, 25)),
        line("#FFFFFF99", 4, "M 38 24 Q 38 14 46 11 M 17 32 Q 18 24 23 21 M 61 32 Q 62 24 67 21"))
sticker("Party", "cake", fill("#E9D5C0", oval(50, 90, 46, 6)), fill(PINK, box(14, 52, 72, 38, 6)), fill(CREAM, "M 14 58 Q 14 46 24 46 L 76 46 Q 86 46 86 58 L 86 64 Q 80 74 74 64 Q 68 76 62 64 Q 56 74 50 64 Q 44 76 38 64 Q 32 74 26 64 Q 20 74 14 64 Z"),
        *[fill(c, box(x, 26, 6, 21, 2)) for x, c in ((29, SKY), (47, YELLOW), (65, LEAF))], *[fill(ORANGE, j("M", x, 8, "Q", x + 7, 17, x + 4, 22, "Q", x, 26, x - 4, 22, "Q", x - 7, 17, x, 8, "Z")) for x in (32, 50, 68)])
sticker("Party", "gift", fill(TEAL, box(12, 40, 76, 54, 5)), fill("#238E87", box(12, 40, 76, 8)), fill("#36BDB4", box(7, 28, 86, 17, 4)), fill(YELLOW, box(43, 28, 14, 66)),
        line(YELLOW, 7, "M 50 27 C 30 30 18 14 30 8 C 42 4 50 18 50 27 C 50 18 58 4 70 8 C 82 14 70 30 50 27"))
sticker("Party", "hat", fill(VIOLET, "M 50 14 L 84 86 Q 50 98 16 86 Z"), *[fill(YELLOW, oval(x, y, 5)) for x, y in ((50, 40), (38, 62), (60, 60), (30, 82), (51, 78), (70, 82))], fill(CORAL, star(50, 14, 15, 0.5, 8)))
sticker("Party", "confetti", *[fill(c, poly(*[(x + a * math.cos(math.radians(t)) - b * math.sin(math.radians(t)), y + a * math.sin(math.radians(t)) + b * math.cos(math.radians(t))) for a, b in ((-5, -2.5), (5, -2.5), (5, 2.5), (-5, 2.5))]))
        for x, y, t, c in ((15, 20, 30, RED), (38, 10, 80, YELLOW), (62, 18, -20, TEAL), (85, 12, 50, VIOLET), (25, 45, -40, BLUE), (78, 42, 20, CORAL), (12, 72, 70, LEAF), (40, 88, 10, ORANGE), (66, 84, -60, PINK), (90, 74, 35, SKY))],
        *[fill(c, oval(x, y, 3.4)) for x, y, c in ((50, 34, PINK), (30, 66, YELLOW), (60, 60, RED), (88, 56, GREEN), (48, 72, VIOLET), (22, 92, CORAL), (82, 92, BLUE))],
        line(CORAL, 2.6, "M 44 46 Q 50 40 52 48 Q 54 56 60 50"), line(TEAL, 2.6, "M 8 48 Q 12 54 8 58 Q 4 62 8 66"))
sticker("Party", "glasses", fill("#F7D774", "M 20 14 L 44 20 L 38 50 Q 30 60 20 54 Q 12 48 13 42 Z"), fill("#F7D774", "M 80 14 L 56 20 L 62 50 Q 70 60 80 54 Q 88 48 87 42 Z"),
        line("#DCE6EE", 3, "M 21 11 L 12 42 Q 11 51 20 55 Q 32 60 39 50 L 46 18 Z M 26 57 L 20 84 M 8 82 L 33 89 M 79 11 L 88 42 Q 89 51 80 55 Q 68 60 61 50 L 54 18 Z M 74 57 L 80 84 M 92 82 L 67 89"),
        fill(WHITE, oval(24, 36, 2)), fill(WHITE, oval(30, 28, 1.6)), fill(WHITE, oval(74, 36, 2)), fill(WHITE, oval(69, 28, 1.6)))
# Travel
sticker("Travel", "plane", fill("#DCE9F4", "M 6 58 Q 4 50 14 49 L 38 48 L 22 18 L 34 16 L 62 46 L 82 44 Q 96 44 96 52 Q 96 58 84 60 Z"), fill(BLUE, "M 6 58 Q 5 54 8 51 L 96 52 Q 96 58 84 60 Z"), fill(BLUE, "M 10 50 L 4 30 L 14 30 L 26 49 Z"), fill("#B9CFE2", "M 48 58 L 30 86 L 42 86 L 68 59 Z"), *[fill(SKY, oval(x, 50, 2)) for x in (46, 54, 62, 70)])
sticker("Travel", "camera", fill("#39424E", box(6, 28, 88, 56, 9)), fill("#39424E", "M 32 30 L 38 18 L 62 18 L 68 30 Z"), fill(CORAL, box(6, 40, 88, 8)), fill("#EDF2F6", oval(50, 56, 23)), fill("#20262E", oval(50, 56, 18)), fill(BLUE, oval(50, 56, 11)), fill("#FFFFFFBB", oval(45, 51, 4)), fill(YELLOW, oval(82, 35, 3)))
sticker("Travel", "pin", fill("#00000022", oval(50, 92, 18, 4)), fill(RED, "M 50 92 C 42 74 20 58 20 36 C 20 18 33 6 50 6 C 67 6 80 18 80 36 C 80 58 58 74 50 92 Z"), fill(WHITE, oval(50, 36, 12)))
sticker("Travel", "suitcase", line("#7A4A2E", 6, "M 36 26 L 36 14 L 64 14 L 64 26"), fill("#B87545", box(8, 26, 84, 60, 9)), fill("#9A5D33", box(22, 26, 9, 60)), fill("#9A5D33", box(69, 26, 9, 60)), fill(SKY, oval(50, 52, 12)), fill(YELLOW, star(50, 52, 9)), fill("#5C3720", box(18, 84, 10, 6, 2)), fill("#5C3720", box(72, 84, 10, 6, 2)))
sticker("Travel", "sun", line(YELLOW, 6, " ".join(j("M", 50 + 33 * math.cos(a), 50 + 33 * math.sin(a), "L", 50 + 43 * math.cos(a), 50 + 43 * math.sin(a)) for a in [i * math.pi / 5 for i in range(10)])), fill(ORANGE, oval(50, 50, 25)), fill(YELLOW, oval(50, 50, 21)))
sticker("Travel", "palm", fill("#F2D9A0", oval(50, 90, 42, 8)), line(BROWN, 7, "M 54 88 Q 60 62 50 40"), *[fill(c, d) for c, d in ((GREEN, "M 50 40 Q 34 16 8 30 Q 30 28 50 40 Z"), (GREEN, "M 50 40 Q 66 16 94 30 Q 70 28 50 40 Z"), (LEAF, "M 50 40 Q 26 34 14 58 Q 32 42 50 40 Z"), (LEAF, "M 50 40 Q 74 34 88 58 Q 68 42 50 40 Z"), (GREEN, "M 50 40 Q 44 14 58 6 Q 60 22 50 40 Z"))], fill("#7A4A2E", oval(46, 43, 4)), fill("#7A4A2E", oval(55, 44, 4)))
sticker("Travel", "wave", fill(BLUE, "M 4 78 Q 6 30 46 20 Q 78 14 84 40 Q 66 26 56 42 Q 50 60 74 64 Q 88 66 96 62 L 96 86 L 4 86 Z"), fill(SKY, "M 4 86 Q 16 70 30 78 Q 46 86 60 78 Q 78 70 96 78 L 96 90 L 4 90 Z"), line(WHITE, 4, "M 80 34 Q 64 24 54 38 Q 46 56 64 64"), *[fill(WHITE, oval(x, y, r)) for x, y, r in ((88, 46, 3), (78, 48, 2), (70, 20, 2.4))])
# Seasons
sticker("Seasons", "snowflake", line(SKY, 5, " ".join(j("M", 50, 50, "L", 50 + 44 * math.cos(a), 50 + 44 * math.sin(a), "M", 50 + 28 * math.cos(a) + 13 * math.cos(a + 0.9), 50 + 28 * math.sin(a) + 13 * math.sin(a + 0.9), "L", 50 + 28 * math.cos(a), 50 + 28 * math.sin(a), "L", 50 + 28 * math.cos(a) + 13 * math.cos(a - 0.9), 50 + 28 * math.sin(a) + 13 * math.sin(a - 0.9)) for a in [math.pi / 2 + i * math.pi / 3 for i in range(6)])))
sticker("Seasons", "tree", fill(BROWN, box(44, 80, 12, 16, 2)), *[fill(c, poly((50, a), (50 + w, b), (50 - w, b))) for c, a, b, w in (("#2F8A4C", 34, 84, 38), (GREEN, 20, 62, 30), ("#56B870", 8, 40, 21))], fill(YELLOW, star(50, 9, 10)), *[fill(c, oval(x, y, 4)) for x, y, c in ((40, 54, RED), (60, 50, YELLOW), (34, 75, SKY), (54, 72, RED), (69, 77, YELLOW), (51, 34, CORAL))])
sticker("Seasons", "bauble", fill("#E0A93B", box(43, 12, 14, 12, 3)), line("#E0A93B", 3, oval(50, 9, 5)), fill(RED, oval(50, 58, 36)), fill(WHITE, "M 15 50 L 28 60 L 40 48 L 52 60 L 64 48 L 76 60 L 85 50 L 86 62 L 76 71 L 64 59 L 52 71 L 40 59 L 28 71 L 14 62 Z"), line("#FFFFFF88", 4, "M 28 38 Q 34 30 42 28"))
sticker("Seasons", "pumpkin", line(GREEN, 7, "M 50 28 Q 50 16 60 10"), fill("#DB7C1E", oval(50, 58, 44, 32)), fill(ORANGE, oval(30, 58, 20, 31)), fill(ORANGE, oval(70, 58, 20, 31)), fill("#FFB04D", oval(50, 58, 17, 32)), fill(INK, poly((30, 54), (38, 42), (46, 54))), fill(INK, poly((54, 54), (62, 42), (70, 54))), fill(INK, "M 26 62 L 36 68 L 42 64 L 50 69 L 58 64 L 64 68 L 74 62 Q 66 82 50 82 Q 34 82 26 62 Z"))
sticker("Seasons", "leaf", fill(ORANGE, poly((50, 6), (58, 26), (72, 18), (70, 36), (92, 34), (82, 50), (92, 60), (68, 64), (68, 76), (52, 70), (48, 70), (32, 76), (32, 64), (8, 60), (18, 50), (8, 34), (30, 36), (28, 18), (42, 26))), line("#B8631B", 3, "M 50 18 L 50 94 M 50 62 L 74 44 M 50 62 L 26 44"))
sticker("Seasons", "flower", line(GREEN, 5, "M 50 52 Q 52 74 48 97"), fill(LEAF, "M 50 80 Q 62 62 80 68 Q 72 84 50 80 Z"), *[fill(PINK, oval(50 + 20 * math.cos(a), 36 + 20 * math.sin(a), 14)) for a in [i * math.pi / 3 for i in range(6)]], fill(YELLOW, oval(50, 36, 11)))
sticker("Seasons", "egg", fill(SKY, "M 50 6 C 72 6 84 42 84 60 C 84 82 68 94 50 94 C 32 94 16 82 16 60 C 16 42 28 6 50 6 Z"), line(YELLOW, 7, "M 19 46 L 30 54 L 40 44 L 50 54 L 60 44 L 70 54 L 81 46"), line(PINK, 6, "M 20 72 Q 50 82 80 72"), *[fill(WHITE, oval(x, y, 4)) for x, y in ((38, 27), (54, 22), (62, 32))])
sticker("Seasons", "umbrella", line("#7A4A2E", 4, "M 50 12 L 50 82 Q 50 92 60 92 Q 68 92 68 84"), fill(CORAL, "M 6 52 C 8 24 28 10 50 10 C 72 10 92 24 94 52 Q 86 44 79 52 Q 72 44 65 52 Q 58 44 50 52 Q 42 44 35 52 Q 28 44 21 52 Q 14 44 6 52 Z"), fill(CREAM, "M 35 52 C 34 32 42 16 50 10 C 58 16 66 32 65 52 Q 58 44 50 52 Q 42 44 35 52 Z"))
# Marks
sticker("Marks", "star", fill(YELLOW, star(50, 53, 48, 0.5)))
sticker("Marks", "sparkles", fill(YELLOW, star(40, 56, 38, 0.28, 4)), fill(YELLOW, star(78, 24, 20, 0.28, 4)), fill(YELLOW, star(82, 80, 13, 0.28, 4)))
sticker("Marks", "crown", fill(YELLOW, "M 10 80 L 6 30 L 30 52 L 50 18 L 70 52 L 94 30 L 90 80 Z"), fill("#E0A93B", box(10, 74, 80, 10, 3)), *[fill(c, oval(x, y, 5)) for x, y, c in ((6, 28, CORAL), (50, 16, CORAL), (94, 28, CORAL))], fill(RED, oval(50, 64, 5)), fill(SKY, oval(30, 66, 4)), fill(SKY, oval(70, 66, 4)))
sticker("Marks", "arrow", line(INK, 7, "M 10 74 Q 30 24 78 34 M 62 16 L 82 35 L 62 52"))
sticker("Marks", "circle", line(RED, 5, "M 62 12 C 20 6 4 34 8 56 C 12 84 44 92 66 86 C 92 78 98 50 88 32 C 80 16 60 8 38 16"))
sticker("Marks", "underline", line(RED, 6, "M 6 42 Q 50 32 94 40 Q 60 44 26 58 Q 52 54 78 58"))
sticker("Marks", "tick", fill(GREEN, oval(50, 50, 46)), line(WHITE, 10, "M 28 52 L 44 68 L 74 34"))
sticker("Marks", "speech", fill(WHITE, "M 20 10 L 80 10 Q 96 10 96 26 L 96 56 Q 96 72 80 72 L 46 72 L 26 94 L 28 72 L 20 72 Q 4 72 4 56 L 4 26 Q 4 10 20 10 Z"), line(INK, 3, "M 20 10 L 80 10 Q 96 10 96 26 L 96 56 Q 96 72 80 72 L 46 72 L 26 94 L 28 72 L 20 72 Q 4 72 4 56 L 4 26 Q 4 10 20 10 Z"))
sticker("Marks", "thought", *[fill(WHITE, oval(x, y, r)) for x, y, r in ((30, 44, 23), (54, 32, 24), (72, 48, 22), (50, 56, 24))], fill(WHITE, oval(28, 80, 7)), fill(WHITE, oval(16, 93, 4)))
# Paper
TAPE = lambda c: fill(c, poly((2, 38), (5, 41), (2, 44), (5, 47), (2, 50), (5, 53), (2, 56), (5, 59), (2, 62), (98, 62), (95, 59), (98, 56), (95, 53), (98, 50), (95, 47), (98, 44), (95, 41), (98, 38)))
sticker("Paper", "tape", TAPE("#F4E3B5D9"))
sticker("Paper", "tape-dots", TAPE("#F7B7C5E6"), *[fill("#FFFFFFD9", oval(x, y, 2.6)) for x, y in [(8 + i * 12, 44 if i % 2 else 56) for i in range(8)]])
sticker("Paper", "tape-stripes", TAPE("#9AD0C2E6"), *[fill("#FFFFFFB0", poly((x, 62), (x + 9, 38), (x + 14, 38), (x + 5, 62))) for x in range(7, 84, 12)])
sticker("Paper", "ribbon", fill("#B93A3E", poly((2, 44), (22, 44), (22, 74), (2, 74), (10, 59))), fill("#B93A3E", poly((98, 44), (78, 44), (78, 74), (98, 74), (90, 59))), fill(RED, box(14, 34, 72, 30)), fill("#7E2528", poly((14, 64), (22, 64), (22, 72))), fill("#7E2528", poly((86, 64), (78, 64), (78, 72))))
sticker("Paper", "badge", fill(BLUE, poly((34, 60), (26, 98), (40, 90), (50, 98), (48, 62))), fill(BLUE, poly((66, 60), (74, 98), (60, 90), (50, 98), (52, 62))), fill(YELLOW, star(50, 40, 38, 0.84, 14)), fill(WHITE, oval(50, 40, 25)), fill(YELLOW, star(50, 41, 17, 0.48)))
sticker("Paper", "stamp", fill(WHITE, box(12, 6, 76, 88)), *[fill(WHITE, oval(x, y, 3.6)) for x, y in [(12 + i * 9.5, e) for i in range(9) for e in (6, 94)] + [(e, 6 + i * 9.78) for i in range(10) for e in (12, 88)]], fill("#F0B9A0", box(20, 14, 60, 72)), fill(CORAL, oval(50, 42, 14)), fill("#8C5A7A", "M 20 86 L 20 64 L 40 48 L 54 62 L 64 54 L 80 68 L 80 86 Z"))

pathlib.Path(__file__).with_name("src").joinpath("stickers.json").write_text("[\n" + ",\n".join(json.dumps(s) for s in OUT) + "\n]\n")
