#!/usr/bin/env python3
# The walk's sections (app/tauri/src/walk.rs, SECTIONS) over up to SHARDS
# machines walking side by side (docs/design/ci.md, The walk side by side).
# Every section asked for is walked on exactly one of them; "shell" (signing
# up to Home; offline, a lock and an unlock at the end) is walked on each, as WALK_SECTIONS always walks it.
#   walk-shards.py "<sections, comma separated; empty: the whole walk>"
# prints the walk job's matrix: [{"shard": 1, "sections": "...", "agent": true}]
# Tests: .github/tests/test_walk_shards.py
import json
import sys

SHARDS = 3
# seconds each section took in one whole walk (app.yml run 51147653520), to
# share them out evenly; only the balance depends on these
SECONDS = {"home": 83, "mail": 22, "photos": 119, "movies": 177, "files": 10, "git": 192,
           "settings": 213, "games": 40, "computers": 59, "org": 92,
           "passwords": 15, "pages": 60, "projects": 90, "music": 30, "dictation": 30, "ai": 78, "backups": 15, "translate": 65}
# passwords, pages, projects, music, dictation and backups: guesses from their
# steps (9, 37, 47, 15, 17 and 9, about 1.7 s each as Passwords' were), not
# measured yet; ai: its 21 steps at 3.7 s, each photographed;
# translate measured on a cloud machine
# walked together, on one machine: organisations' steps start from Settings
# and expect Home as Settings' steps arranged it, and home's friend,
# as Games' do (walk.rs, NEEDS)
TOGETHER = {"org": "settings", "home": "settings", "games": "settings"}


def shards(sections, n=SHARDS):
    asked = [s.strip() for s in sections.split(",") if s.strip()] or list(SECONDS)
    unknown = sorted(set(asked) - set(SECONDS) - {"shell"})
    if unknown:
        sys.exit(f"walk-shards.py: no section {', '.join(unknown)}")
    groups = {}
    for s in SECONDS:
        if s in asked:
            groups.setdefault(TOGETHER.get(s, s), []).append(s)
    bins = [[0, []] for _ in range(n)]
    for group in sorted(groups.values(), key=lambda g: (-sum(SECONDS[s] for s in g), g[0])):
        least = min(bins, key=lambda b: b[0])
        least[0] += sum(SECONDS[s] for s in group)
        least[1] += group
    used = [b[1] for b in bins if b[1]] or [["shell"]]
    # the agent test (Developer settings from end to end) runs once
    return [{"shard": i + 1, "sections": ",".join(s), "agent": i == 0} for i, s in enumerate(used)]


if __name__ == "__main__":
    print(json.dumps(shards(sys.argv[1] if len(sys.argv) > 1 else ""), separators=(",", ":")))
