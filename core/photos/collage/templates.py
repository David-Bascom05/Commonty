#!/usr/bin/env python3
"""The collages' templates, each drawn for several shapes of page and written
to src/templates.json. Run it after a change here. Lengths below are of the
page's shorter side."""
import json
import pathlib
from builtins import round as near

SHAPES = (0.5625, 0.72, 1.0, 1.42, 1.78)
OUT = []


def round_(v):
    return near(v, 4)


class Page:
    def __init__(self, aspect, ground, gap=0.014, edge=0.0, round=0.0, border=None):
        self.a = aspect
        self.w, self.h = max(aspect, 1.0), max(1 / aspect, 1.0)
        self.d = {"aspect": round_(aspect), "ground": ground, "areas": [], "pieces": [], "gap": gap, "edge": edge, "round": round}
        if border:
            self.d["border"] = {"width": border[0], "color": border[1]}

    def area(self, x, y, w, h, turn=0, most=0, form=None, gap=None, round=None, frame=None, askew=0):
        a = {"at": {"x": round_(x / self.w), "y": round_(y / self.h), "w": round_(w / self.w), "h": round_(h / self.h)}}
        for k, v in (("turn", turn), ("askew", askew), ("most", most), ("form", form), ("gap", gap), ("round", round), ("frame", frame)):
            if v not in (None, 0) or (v == 0 and k in ("gap", "round")):
                a[k] = v
        self.d["areas"].append(a)
        return self

    def words(self, text, x, y, size, font, color="#1B2420", weight=400, turn=0, **more):
        self.d["pieces"].append({"kind": "words", "text": text, "font": font, "weight": weight, "size": round_(size), "color": color,
                                 "at": {"x": round_(x / self.w), "y": round_(y / self.h), **({"turn": turn} if turn else {})}, **more})
        return self

    def sticker(self, name, x, y, w, turn=0, **more):
        self.d["pieces"].append({"kind": "sticker", "of": f"set:{name}", "at": {"x": round_(x / self.w), "y": round_(y / self.h), "w": w, **({"turn": turn} if turn else {})}, **more})
        return self

    def month(self, x, y, w, font, color, accent=None, weight=500):
        self.d["pieces"].append({"kind": "month", "year": 2027, "month": 0, "font": font, "weight": weight, "color": color, **({"accent": accent} if accent else {}),
                                 "at": {"x": round_(x / self.w), "y": round_(y / self.h), "w": round_(w)}})
        return self



def color(c):
    return {"kind": "color", "color": c}


def paper(p, c=None):
    return {"kind": "paper", "paper": p, **({"color": c} if c else {})}


def fade(a, b, turn=0):
    return {"kind": "fade", "from": a, "to": b, **({"turn": turn} if turn else {})}


def template(id_, name, group, least, most, size, make, shapes=SHAPES):
    OUT.append({"id": id_, "name": name, "group": group, "least": least, "most": most, "size": size, "shapes": [make(a).d for a in shapes]})


INSTANT = {"color": "#FFFFFF", "width": 0.055, "foot": 0.2, "shadow": True}
PRINT = {"color": "#FFFFFF", "width": 0.035, "shadow": True}


# a title over photos that share the rest of the page
def titled(a, ground, title, font, size, ink, sub=None, subfont="inter", top=True, margin=0.06, head=0.2, more=None, weight=400, gap=0.014, round=0.0, subink=None):
    p = Page(a, ground, gap=gap, round=round)
    y = margin if not top else margin + head
    p.area(margin, y, p.w - 2 * margin, p.h - 2 * margin - head)
    c = margin + head * 0.36 if top else p.h - margin - head * 0.5
    p.words(title, p.w / 2, c if sub else c + head * 0.08, size, font, ink, weight, fit=near(p.w - 0.42, 3))
    if sub:
        p.words(sub, p.w / 2, c + head * 0.47, 0.03, subfont, subink or ink, 500, spacing=0.06)
    if more:
        more(p)
    return p


template("holiday", "Holiday", "Travel", 2, 40, "post", lambda a: titled(a, color("#F4EFE6"), "{title|Our holiday}", "pacifico", 0.085, "#1F5A6B", "{dates}", margin=0.05, head=0.19, round=0.012,
         more=lambda p: p.sticker("sun", p.w - 0.11, 0.11, 0.11).sticker("palm", 0.12, 0.13, 0.13)))


def postcard(a):
    p = Page(a, color("#FFFFFF"), gap=0.01)
    m = 0.05
    p.area(m, m, p.w - 2 * m, p.h - 2 * m)
    p.words("Greetings from", p.w / 2 - 0.08, p.h * 0.5 - 0.13, 0.075, "pacifico", "#FFFFFF", turn=-5, shadow={"color": "#00000090", "y": 0.05, "soft": 0.08})
    p.words("{title|THE SEA}", p.w / 2, p.h * 0.5 + 0.02, 0.17, "anton", "#FFD447", turn=-5, fit=near(p.w - 0.25, 3), outline={"color": "#B3362B", "width": 0.045}, shadow={"color": "#00000080", "y": 0.05, "soft": 0.06}, spacing=0.03)
    p.sticker("stamp", p.w - 0.15, 0.17, 0.17, 6, shadow=True)
    return p


template("postcard", "Postcard", "Travel", 1, 12, "15x10", postcard)


def diary(a):
    p = Page(a, paper("kraft"), gap=0.03)
    m, head = 0.07, 0.19
    # prints, a little askew, as many as there are
    top = m + head
    p.area(m, top, p.w - 2 * m, p.h - m - top, askew=3.5, frame=PRINT, gap=0.055)
    p.words("{title|Travel diary}", p.w / 2, m + head * 0.36, 0.09, "caveat-brush", "#3A2A1C", fit=near(p.w - 0.5, 3))
    p.words("{dates}", p.w / 2, m + head * 0.74, 0.042, "caveat", "#3A2A1C", 600)
    p.sticker("plane", 0.13, 0.12, 0.14, -12).sticker("pin", p.w - 0.11, 0.13, 0.1)
    p.sticker("tape", m + p.w * 0.22, top + 0.02, 0.16, -6).sticker("tape-stripes", p.w - m - p.w * 0.2, top + 0.02, 0.16, 5)
    return p


template("diary", "Travel diary", "Travel", 4, 18, "a4", diary)


def birthday(a):
    def more(p):
        p.sticker("confetti", 0.11, 0.11, 0.19).sticker("confetti", p.w - 0.11, 0.11, 0.19, mirror=True)
        p.sticker("cake", 0.13, p.h - 0.12, 0.17, outline={"color": "#FFFFFF", "width": 0.03}, shadow=True).sticker("balloons", p.w - 0.12, p.h - 0.15, 0.2, outline={"color": "#FFFFFF", "width": 0.03}, shadow=True)
    return titled(a, color("#FFE6EC"), "{title|Happy birthday}", "lobster", 0.1, "#C2325B", "{dates}", margin=0.055, head=0.2, more=more, round=0.02, gap=0.018)


template("birthday", "Birthday", "Birthdays", 2, 40, "post", birthday)


def party(a):
    p = Page(a, color("#20264A"), gap=0.016, round=0.5)
    # round pictures: a large one and as many small as there are
    m = 0.06
    big = 0.56 if a < 1.2 else 0.62
    if a < 1.2:
        x, y = (p.w - big) / 2, 0.24
        p.area(x, y, big, big, most=1)
        p.area(m, y + big + m / 2, p.w - 2 * m, p.h - y - big - m * 1.5, form="even", gap=0.03)
        p.words("{title|Let's celebrate}", p.w / 2, 0.13, 0.095, "righteous", "#FFD35C", fit=near(p.w - 0.42, 3))
    else:
        y = (p.h - big) / 2 + 0.06
        p.area(m, y, big, big, most=1)
        p.area(2 * m + big, 0.27, p.w - 3 * m - big, p.h - 0.27 - m, form="even", gap=0.03)
        p.words("{title|Let's celebrate}", p.w / 2, 0.13, 0.1, "righteous", "#FFD35C", fit=near(p.w - 0.42, 3))
    p.sticker("sparkles", p.w - 0.1, 0.1, 0.11).sticker("hat", 0.11, 0.12, 0.13, -14)
    return p


template("party", "Party", "Birthdays", 3, 16, "square", party)

template("christmas", "Christmas", "Seasons", 2, 40, "post", lambda a: titled(a, color("#1F4D3A"), "{title|Merry Christmas}", "great-vibes", 0.12, "#F6E7C1", "{year}", "josefin-sans", margin=0.055, head=0.21, round=0.008, subink="#F6E7C1",
         more=lambda p: p.sticker("bauble", 0.11, 0.13, 0.12).sticker("tree", p.w - 0.11, 0.13, 0.14).sticker("snowflake", 0.07, p.h - 0.07, 0.09).sticker("snowflake", p.w - 0.07, p.h - 0.07, 0.09)))


def newyear(a):
    def more(p):
        p.sticker("glasses", 0.12, 0.14, 0.15).sticker("sparkles", p.w - 0.12, 0.13, 0.13)
    return titled(a, fade("#0E1230", "#3A2A66"), "{title|Happy New Year}", "abril-fatface", 0.085, "#F2CF7A", "{year}", "josefin-sans", margin=0.055, head=0.2, more=more, gap=0.012)


template("newyear", "New Year", "Seasons", 2, 40, "post", newyear)
template("easter", "Easter", "Seasons", 2, 30, "post", lambda a: titled(a, color("#EAF4E4"), "{title|Happy Easter}", "dancing-script", 0.105, "#4D7A3A", "{dates}", weight=700, margin=0.055, head=0.2, round=0.03, gap=0.02,
         more=lambda p: p.sticker("egg", 0.11, 0.13, 0.1, -10).sticker("flower", p.w - 0.11, 0.13, 0.12)))
template("autumn", "Autumn", "Seasons", 2, 30, "post", lambda a: titled(a, paper("kraft", "#E9D3B0"), "{title|Autumn days}", "kaushan-script", 0.095, "#8A3F1A", "{dates}", margin=0.055, head=0.2, gap=0.016,
         more=lambda p: p.sticker("leaf", 0.11, 0.13, 0.13, -18).sticker("pumpkin", p.w - 0.12, 0.13, 0.13)))


def beforeafter(a):
    p = Page(a, color("#FFFFFF"), gap=0.012)
    wide = a >= 0.9
    p.area(0, 0, p.w, p.h, form="columns" if wide else "rows")
    tag = {"under": {"color": "#000000A6", "more": 0.45, "round": 0.9}}
    if wide:
        p.words("Before", p.w * 0.25, p.h - 0.08, 0.042, "inter", "#FFFFFF", 600, **tag).words("After", p.w * 0.75, p.h - 0.08, 0.042, "inter", "#FFFFFF", 600, **tag)
    else:
        p.words("Before", 0.16, 0.08, 0.042, "inter", "#FFFFFF", 600, **tag).words("After", 0.14, p.h / 2 + 0.08, 0.042, "inter", "#FFFFFF", 600, **tag)
    return p


template("before-after", "Before and after", "Everyday", 2, 2, "square", beforeafter)


def film(a):
    p = Page(a, paper("film"), gap=0.03)
    k = 0.075
    if a < 1:
        p.area(k, 0.02, p.w - 2 * k, p.h - 0.04, form="even")
    else:
        p.area(0.02, k, p.w - 0.04, p.h - 2 * k, form="even")
    return p


template("film", "Film strip", "Everyday", 2, 24, "strip", film, shapes=(0.2, 0.4, 0.72, 1.0, 1.5, 3.0))
template("strip", "Chat strip", "Everyday", 2, 30, "strip", lambda a: Page(a, color("#FFFFFF"), gap=0.012, edge=0.0).area(0, 0, max(a, 1), max(1 / a, 1), form="down"), shapes=(0.2, 0.5625, 1.0))


def instant(a):
    return Page(a, color("#E7E3DA"), gap=0.05).area(0.05, 0.05, max(a, 1) - 0.1, max(1 / a, 1) - 0.1, form="even", askew=4, frame=INSTANT)


template("instant", "Instant pictures", "Everyday", 3, 18, "post", instant)


def calendar(a):
    p = Page(a, color("#FFFFFF"), gap=0.012)
    if a < 1.2:
        # as high as six weeks ask for
        w = 0.72
        high = w * 8.3 / 7 * 0.8
        foot = high + 0.1 if a < 0.9 else 0.5
        if a >= 0.9:
            w, foot = 0.42, 0.42
        p.area(0, 0, p.w, p.h - foot)
        p.month(p.w / 2, p.h - foot / 2, w, "montserrat", "#22313B", "#C23B4A")
    else:
        side = 0.78
        p.area(0, 0, p.w - side, p.h)
        p.month(p.w - side / 2, p.h / 2, side * 0.82, "montserrat", "#22313B", "#C23B4A")
    return p


template("calendar", "Calendar", "Print", 1, 12, "a4", calendar)


def magazine(a):
    p = Page(a, color("#111111"), gap=0.01)
    if a < 1.2:
        p.area(0, 0, p.w, p.h * 0.74, most=1).area(0, p.h * 0.74 + 0.01, p.w, p.h * 0.26 - 0.01)
        y = p.h * 0.74
    else:
        p.area(0, 0, p.w * 0.66, p.h, most=1).area(p.w * 0.66 + 0.01, 0, p.w * 0.34 - 0.01, p.h)
        y = p.h
    light = {"color": "#00000099", "y": 0.03, "soft": 0.12}
    p.words("{title|MOMENTS}", (p.w if a < 1.2 else p.w * 0.66) / 2, 0.12, 0.17 if a < 1.2 else 0.16, "playfair-display", "#FFFFFF", 800, spacing=0.02, shadow=light, fit=near((p.w if a < 1.2 else p.w * 0.66) - 0.08, 3))
    p.words("{dates}", 0.05 + 0.2, y - 0.07, 0.034, "inter", "#FFFFFF", 600, shadow=light)
    return p


template("magazine", "Magazine", "Print", 2, 9, "a4", magazine)
template("gallery", "Gallery", "Print", 1, 30, "a4", lambda a: titled(a, color("#FFFFFF"), "{title|Our year}", "josefin-sans", 0.055, "#2A2F33", "{dates}", "josefin-sans", top=False, margin=0.1, head=0.13, gap=0.02, weight=300, subink="#6A7378"))


def love(a):
    return titled(a, color("#FBEDE9"), "{title|You and me}", "great-vibes", 0.125, "#A8323E", "{dates}", "josefin-sans", margin=0.06, head=0.21, gap=0.018, round=0.02,
                  more=lambda p: p.sticker("hearts", p.w - 0.12, 0.12, 0.13, 10).sticker("heart", 0.1, 0.13, 0.07, -12))


template("love", "Love", "Family", 2, 30, "post", love)


def wedding(a):
    return titled(a, paper("plain", "#F7F3EA"), "{title|Just married}", "cinzel", 0.07, "#6B5A3A", "{dates}", "eb-garamond", margin=0.075, head=0.19, gap=0.012,
                  more=lambda p: p.sticker("rings", p.w / 2, p.h - 0.045, 0.09))


template("wedding", "Wedding", "Family", 2, 40, "a4", wedding)


def scrapbook(a):
    p = Page(a, paper("squares", "#FBF8F0"), gap=0.02)
    m, head = 0.06, 0.16
    p.words("{title|Good times}", p.w / 2, m + head * 0.4, 0.1, "amatic-sc", "#2D3A45", 700, fit=near(p.w - 0.36, 3))
    h = p.h - 2 * m - head
    if a < 1.2:
        p.area(m + 0.02, m + head, p.w - 2 * m - 0.04, h * 0.5 - 0.02, turn=-1.5, frame=PRINT, most=1)
        p.area(m, m + head + h * 0.5 + 0.02, p.w - 2 * m, h * 0.5 - 0.02, frame=PRINT)
        p.sticker("tape-dots", 0.16, m + head + 0.01, 0.2, -38).sticker("tape-dots", p.w - 0.16, m + head - 0.01, 0.2, 34)
        p.sticker("arrow", p.w - 0.1, m + head + h * 0.5 - 0.02, 0.12, 60)
    else:
        w = p.w - 2 * m
        p.area(m, m + head + 0.02, w * 0.5 - 0.03, h - 0.04, turn=-1.5, frame=PRINT, most=1)
        p.area(m + w * 0.5 + 0.02, m + head, w * 0.5 - 0.02, h, frame=PRINT)
        p.sticker("tape-dots", 0.12, m + head + 0.03, 0.2, -38).sticker("tape-dots", m + w * 0.5 - 0.06, m + head + 0.02, 0.2, 34)
    p.sticker("star", 0.1, 0.11, 0.08, -12).sticker("heart", p.w - 0.1, 0.11, 0.08, 12)
    return p


template("scrapbook", "Scrapbook", "Family", 3, 16, "square", scrapbook)


def thanks(a):
    return titled(a, color("#DDEBE6"), "{title|Thank you}", "caveat", 0.13, "#1D5C42", None, weight=700, margin=0.06, head=0.17, gap=0.02, round=0.03,
                  more=lambda p: p.sticker("flower", p.w - 0.12, 0.11, 0.11, 8))


template("thanks", "Thank you", "Family", 1, 20, "15x10", thanks)

pathlib.Path(__file__).with_name("src").joinpath("templates.json").write_text("[\n" + ",\n".join(json.dumps(t, ensure_ascii=False, separators=(",", ":")) for t in OUT) + "\n]\n")
