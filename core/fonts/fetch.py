#!/usr/bin/env python3
"""The shared fonts' files, made anew from Google Fonts' repository (README.md):
each is downloaded, cut to the letters it is there for, and written to files/,
with every hash in SHA256SUMS. A font whose licence reserves its name is not cut
or changed, only renamed as a file: a changed one may not keep its name.
    python3 fetch.py <folder for the downloads>     (needs fonttools 4.55.3)
The large ones go to <folder>/release, to be put up as release files."""
import concurrent.futures
import hashlib
import io
import pathlib
import sys
import urllib.parse
import urllib.request

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

HERE = pathlib.Path(__file__).resolve().parent
FROM = "https://raw.githubusercontent.com/google/fonts/main/"
LETTERS = ("U+0020-007E,U+00A0-024F,U+0259,U+02BB-02BC,U+02C6-02DD,U+0300-0304,U+0306-030C,U+0323,U+0326-0328,U+0370-03FF,U+0400-045F,U+0490-0491,U+04B0-04B1,"
           "U+1E9E,U+1EA0-1EF9,U+2010-2022,U+2026,U+2030,U+2032-2033,U+2039-203A,U+2044,U+20A0-20BF,U+2116,U+2122,U+2190-2193,U+2212,U+2215,U+2260,U+2264-2265,U+FB01-FB02")
HEBREW, ARABIC = ",U+0590-05FF,U+200C-200F,U+FB1D-FB4F", ",U+0600-06FF,U+0750-077F,U+200C-200F,U+FB50-FDFF,U+FE70-FEFF"
# the file made, where it is from, more letters, what its axes are held at; None: left as it is, its name is reserved
SMALL = [
    ("Inter", "ofl/inter/Inter[opsz,wght]", "", {"opsz": 14}),
    ("Montserrat", "ofl/montserrat/Montserrat[wght]", "", {}),
    ("Nunito", "ofl/nunito/Nunito[wght]", "", {}),
    ("Fredoka", "ofl/fredoka/Fredoka[wdth,wght]", HEBREW, {"wdth": 100}),
    ("JosefinSans", "ofl/josefinsans/JosefinSans[wght]", "", None),
    ("Oswald", "ofl/oswald/Oswald[wght]", "", {}),
    ("BebasNeue", "ofl/bebasneue/BebasNeue-Regular", "", {}),
    ("Anton", "ofl/anton/Anton-Regular", "", {}),
    ("Lora", "ofl/lora/Lora[wght]", "", None),
    ("PlayfairDisplay", "ofl/playfairdisplay/PlayfairDisplay[wght]", "", None),
    ("EBGaramond", "ofl/ebgaramond/EBGaramond[wght]", "", {}),
    ("AbrilFatface", "ofl/abrilfatface/AbrilFatface-Regular", "", None),
    ("Cinzel", "ofl/cinzel/Cinzel[wght]", "", {}),
    ("RobotoSlab", "apache/robotoslab/RobotoSlab[wght]", "", {}),
    ("CourierPrime", "ofl/courierprime/CourierPrime-Regular", "", {}),
    ("CourierPrime-Bold", "ofl/courierprime/CourierPrime-Bold", "", {}),
    ("Caveat", "ofl/caveat/Caveat[wght]", "", {}),
    ("PatrickHand", "ofl/patrickhand/PatrickHand-Regular", "", {}),
    ("AmaticSC", "ofl/amaticsc/AmaticSC-Regular", HEBREW, {}),
    ("AmaticSC-Bold", "ofl/amaticsc/AmaticSC-Bold", HEBREW, {}),
    ("DancingScript", "ofl/dancingscript/DancingScript[wght]", "", None),
    ("GreatVibes", "ofl/greatvibes/GreatVibes-Regular", "", {}),
    ("Pacifico", "ofl/pacifico/Pacifico-Regular", "", {}),
    ("KaushanScript", "ofl/kaushanscript/KaushanScript-Regular", "", None),
    ("CaveatBrush", "ofl/caveatbrush/CaveatBrush-Regular", "", {}),
    ("Lobster", "ofl/lobster/Lobster-Regular", "", None),
    ("Righteous", "ofl/righteous/Righteous-Regular", "", None),
    ("Bangers", "ofl/bangers/Bangers-Regular", "", {}),
    ("ComicNeue", "ofl/comicneue/ComicNeue-Regular", "", {}),
    ("ComicNeue-Bold", "ofl/comicneue/ComicNeue-Bold", "", {}),
    ("Cairo", "ofl/cairo/Cairo[slnt,wght]", ARABIC, {"slnt": 0}),
    ("Heebo", "ofl/heebo/Heebo[wght]", HEBREW, {}),
]
# several MB each: fetched by the app when first used, as they are
LARGE = [
    ("NotoSansSC", "ofl/notosanssc/NotoSansSC[wght]"),
    ("NotoSerifSC", "ofl/notoserifsc/NotoSerifSC[wght]"),
    ("MaShanZheng", "ofl/mashanzheng/MaShanZheng-Regular"),
    ("ZCOOLKuaiLe", "ofl/zcoolkuaile/ZCOOLKuaiLe-Regular"),
    ("ZCOOLQingKeHuangYou", "ofl/zcoolqingkehuangyou/ZCOOLQingKeHuangYou-Regular"),
    ("NotoSansJP", "ofl/notosansjp/NotoSansJP[wght]"),
    ("NotoSansKR", "ofl/notosanskr/NotoSansKR[wght]"),
]


def got(path, folder):
    at = folder / pathlib.Path(path + ".ttf").name
    if not at.exists():
        with urllib.request.urlopen(FROM + urllib.parse.quote(path + ".ttf"), timeout=120) as r:
            at.write_bytes(r.read())
    return at.read_bytes()


def small(name, path, more, hold, folder):
    was = got(path, folder)
    if hold is None:
        return name, was, was
    font = TTFont(io.BytesIO(was))
    if hold:
        held = io.BytesIO()
        instancer.instantiateVariableFont(font, hold).save(held)
        font = TTFont(held)  # read anew: the subsetter wants the tables as a file has them
    o = subset.Options()
    o.hinting, o.notdef_outline, o.name_IDs, o.layout_closure = False, True, [0, 1, 2, 3, 4, 5, 6, 13, 14, 16, 17, 25], True
    o.layout_features = ["kern", "mark", "mkmk", "liga", "clig", "calt", "ccmp", "locl", "rlig", "init", "medi", "fina", "isol", "curs", "rclt"]
    o.drop_tables += ["DSIG", "meta", "STAT", "gasp"]
    s = subset.Subsetter(o)
    s.populate(unicodes=subset.parse_unicodes(LETTERS + more))
    s.subset(font)
    font["head"].modified = font["head"].created  # the same bytes each time
    font.recalcTimestamp = False
    out = io.BytesIO()
    font.save(out)
    return name, was, out.getvalue()


def main():
    folder = pathlib.Path(sys.argv[1])
    release = folder / "release"
    release.mkdir(parents=True, exist_ok=True)
    sums = []
    say = lambda b, n: sums.append(f"{hashlib.sha256(b).hexdigest()}  {n}")
    with concurrent.futures.ProcessPoolExecutor() as pool:
        for name, was, now in pool.map(small, *zip(*SMALL), [folder] * len(SMALL)):
            (HERE / "files" / f"{name}.ttf").write_bytes(now)
            say(was, f"downloaded/{name}.ttf")
            say(now, f"files/{name}.ttf")
    with concurrent.futures.ThreadPoolExecutor() as pool:
        for (name, _), b in zip(LARGE, pool.map(lambda x: got(x[1], folder), LARGE)):
            (release / f"{name}.ttf").write_bytes(b)
            say(b, f"release/{name}.ttf")
    (HERE / "SHA256SUMS").write_text("\n".join(sums) + "\n")


if __name__ == "__main__":
    main()
