#!/usr/bin/env python3
"""Makes towns.tsv.gz, the towns the app knows without a network (VENDOR,
beside this), from GeoNames' files:
  python3 towns.py <folder with cities500.zip, admin1CodesASCII.txt, countryInfo.txt>
Lines, by tabs:
  c <code> <name>               a country
  r <country> <code> <name>     a region
  <name> <country> <region> <lat> <lon> <people>    thousandths of a degree
The towns are by people, most first: of two that fit, the larger is meant."""
import gzip
import sys
import zipfile
from pathlib import Path

# parts of a town, and places that are no more
NOT = {"PPLX", "PPLH", "PPLQ", "PPLW", "PPLCH"}


def rows(text, n):
    return [r for r in (line.split("\t") for line in text.splitlines() if line and line[0] != "#") if len(r) >= n]


def made(folder):
    with zipfile.ZipFile(folder / "cities500.zip") as z:
        towns = rows(z.read("cities500.txt").decode(), 15)
    towns = [(r[1], r[8], r[10], round(float(r[4]) * 1000), round(float(r[5]) * 1000), int(r[14] or 0)) for r in towns if r[7] not in NOT]
    countries = [(r[0], r[4]) for r in rows((folder / "countryInfo.txt").read_text(), 5)]
    regions = [(*r[0].split(".", 1), r[1]) for r in rows((folder / "admin1CodesASCII.txt").read_text(), 2)]
    had = {(t[1], t[2]) for t in towns}
    lines = [("c", *c) for c in sorted(countries)] + [("r", *r) for r in sorted(regions) if (r[0], r[1]) in had]
    lines += sorted(towns, key=lambda t: (-t[5], t))
    return "".join("\t".join(map(str, line)) + "\n" for line in lines).encode()


if __name__ == "__main__":
    out = Path(__file__).with_name("towns.tsv.gz")
    # no time in it: the same files make the same bytes
    out.write_bytes(gzip.compress(made(Path(sys.argv[1])), 9, mtime=0))
    print(out, out.stat().st_size)
