#!/usr/bin/env python3
"""Writes the icon picker's list, app/web/screens/pages/emoji.js, from Unicode's data:
emoji.py <emoji-test.txt> <common/annotations/en.xml>, the second from Unicode's CLDR."""
import pathlib
import re
import sys
import xml.etree.ElementTree as xml

# later ones are missing from the fonts of systems still in use
NEWEST = 14.0
GROUPS = {"Smileys & Emotion": "Smileys", "People & Body": "People", "Animals & Nature": "Nature", "Food & Drink": "Food",
          "Travel & Places": "Travel", "Activities": "Activities", "Objects": "Objects", "Symbols": "Symbols", "Flags": "Flags"}

known = {}
for a in xml.parse(sys.argv[2]).iter("annotation"):
    if a.get("type") != "tts":
        known[a.get("cp").replace("\ufe0f", "")] = a.text.lower()

# what people call them, where Unicode says it otherwise
NAMES = {"automobile": "car", "oncoming automobile": "oncoming car", "sport utility vehicle": "SUV car"}

out, group = {name: [] for name in GROUPS.values()}, None
for line in pathlib.Path(sys.argv[1]).read_text(encoding="utf-8").splitlines():
    if line.startswith("# group: "):
        group = GROUPS.get(line[9:])
    found = re.match(r"([0-9A-F ]+?)\s*; fully-qualified\s*# \S+ E([\d.]+) (.+)", line)
    if not group or not found or float(found[2]) > NEWEST or "skin tone" in found[3]:
        continue
    emoji, name = "".join(chr(int(c, 16)) for c in found[1].split()), NAMES.get(found[3], found[3]).lower()
    said = re.findall(r"[^\s|]+", known.get(emoji.replace("\ufe0f", ""), ""))
    more = [w for w in dict.fromkeys(said) if w not in name]
    out[group].append(" ".join([emoji, name.replace("flag: ", "") + ("," if more else ""), *more]))

page = ["// Written by .github/emoji.py from Unicode's emoji list and its English search", "// words (licences/unicode.txt): the emoji, its name, a comma, other words for it",
        '"use strict";', "", "export const GROUPS = ["]
for name, lines in out.items():
    assert not any(c in "\n".join(lines) for c in "`\\$")
    page += [f'  ["{name}", `' + "\n".join(lines) + "`],"]
page += ["].map(([name, lines]) => [name, lines.split(\"\\n\").map((l) => { const at = l.indexOf(\" \"); return [l.slice(0, at), l.slice(at + 1)]; })]);", ""]
(pathlib.Path(__file__).parent.parent / "app/web/screens/pages/emoji.js").write_text("\n".join(page), encoding="utf-8")
