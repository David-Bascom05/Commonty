#!/usr/bin/env python3
"""Validate storage coverage declarations, not proof execution or signatures.

The required IDs are deliberately separate from the editable catalogue. Review
of this program and the catalogue is still a trust boundary: a candidate cannot
be its own authority for weakening the specification. No release evidence is
minted here, and declaration completeness does not establish passing checks.
"""

import argparse
import json
import re
from pathlib import Path
import sys


REQUIREMENTS = frozenset({
    "home-loss", "protection-transition", "retained-references",
    "retention-boundary", "retention-time", "stored-accounting",
    "emergency-recovery", "recovery-verification",
})
ROOT = Path(__file__).resolve().parents[2]


def nonempty(value):
    return isinstance(value, str) and bool(value.strip())


def strings(value):
    return isinstance(value, list) and all(nonempty(item) for item in value)


def local_file(root, reference):
    if not nonempty(reference):
        return False
    path = Path(reference.split("#", 1)[0])
    if path.is_absolute() or ".." in path.parts:
        return False
    target = (root / path).resolve()
    return target.is_relative_to(root.resolve()) and target.is_file()


def declares(root, reference, name):
    """The mapped file itself names the check: a Rust test function, a Lean
    theorem (or audited #print axioms), or the flake VM check running a script."""
    path = Path(reference.split("#", 1)[0])
    text = (root / path).read_text(encoding="utf-8")
    word = re.escape(name)
    if path.suffix == ".rs":
        return re.search(r"#\[(?:tokio::)?test\b[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*(?:async\s+)?fn\s+" + word + r"\s*\(", text) is not None
    if path.suffix == ".lean":
        if re.search(r"#print\s+axioms\s+" + word + r"(?![\w.])", text):
            return True
        for namespace in re.findall(r"^namespace\s+([\w.]+)", text, re.M):
            if name.startswith(namespace + "."):
                rest = re.escape(name[len(namespace) + 1:])
                if re.search(r"\btheorem\s+" + rest + r"(?![\w.])", text):
                    return True
        return False
    if path.suffix == ".py" and len(path.parts) == 3 and path.parts[0] == "tests":
        checks = (root / "tests/default.nix").read_text(encoding="utf-8")
        call = r'vm\s+"' + re.escape(path.parts[1]) + r'"\s+"' + re.escape(path.stem) + r'"'
        return re.search(r"^\s*" + word + r"\s*=\s*" + call, checks, re.M) is not None
    return False


def validate(catalogue, root=ROOT):
    """Return (schema errors, incomplete obligations); never infer execution."""
    errors, gaps = [], []
    if not isinstance(catalogue, dict) or set(catalogue) != {"schema", "scope", "requirements"}:
        return ["expected schema, scope and requirements"], []
    if type(catalogue["schema"]) is not int or catalogue["schema"] != 1 or catalogue["scope"] != "storage":
        errors.append("unsupported schema or scope")
    rows = catalogue["requirements"]
    if not isinstance(rows, list):
        return errors + ["requirements must be a list"], []
    found = set()
    fields = {"id", "specification", "invariant", "assumptions", "proofs", "implementation_checks", "gaps"}
    for row in rows:
        if not isinstance(row, dict) or set(row) != fields:
            errors.append("requirement has missing or unknown fields")
            continue
        identity = row["id"]
        if not nonempty(identity):
            errors.append("requirement ID must be a nonempty string")
            continue
        if identity in found:
            errors.append(f"duplicate requirement: {identity}")
        found.add(identity)
        if not local_file(root, row["specification"]):
            errors.append(f"{identity}: specification file is missing or outside the repository")
        if not nonempty(row["invariant"]):
            errors.append(f"{identity}: invariant is missing")
        if not strings(row["assumptions"]) or not row["assumptions"]:
            errors.append(f"{identity}: explicit assumptions are required")
        if not strings(row["gaps"]):
            errors.append(f"{identity}: gaps must be nonempty strings")
        else:
            gaps.extend(f"{identity}: {gap}" for gap in row["gaps"])
        for field in ("proofs", "implementation_checks"):
            declarations = row[field]
            if not isinstance(declarations, list):
                errors.append(f"{identity}: {field} must be a list")
                continue
            if not declarations:
                gaps.append(f"{identity}: no {field} mapped")
            names = set()
            for declaration in declarations:
                if not isinstance(declaration, dict) or set(declaration) != {"id", "path"}:
                    errors.append(f"{identity}: {field} needs id and path")
                    continue
                name = declaration["id"]
                if not nonempty(name):
                    errors.append(f"{identity}: {field} has an empty ID")
                elif name in names:
                    errors.append(f"{identity}: duplicate {field} ID {name}")
                else:
                    names.add(name)
                if not local_file(root, declaration["path"]):
                    errors.append(f"{identity}: {field} file is missing or outside the repository")
                elif nonempty(name) and not declares(root, declaration["path"], name):
                    errors.append(f"{identity}: {field} {name} is not declared in {declaration['path']}")
    for identity in sorted(REQUIREMENTS - found):
        errors.append(f"missing required storage obligation: {identity}")
    for identity in sorted(found - REQUIREMENTS):
        errors.append(f"unknown storage obligation: {identity}")
    return errors, gaps


def read_json(path):
    def unique(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError(f"duplicate JSON key: {key}")
            result[key] = value
        return result
    return json.loads(path.read_text(), object_pairs_hook=unique)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--catalogue", type=Path, default=Path(__file__).with_name("requirements.json"))
    parser.add_argument("--root", type=Path, default=ROOT, help="candidate source root checked by an independently installed validator")
    parser.add_argument("--require-complete", action="store_true", help="fail on unmapped obligations; this does not certify that checks passed")
    args = parser.parse_args()
    try:
        errors, gaps = validate(read_json(args.catalogue), args.root)
    except (OSError, ValueError) as error:
        print(f"Invalid storage coverage: {error}", file=sys.stderr)
        return 1
    for error in errors:
        print(f"ERROR: {error}", file=sys.stderr)
    for gap in gaps:
        print(f"GAP: {gap}")
    print("Declaration validation only; not signed validation evidence or release authorization.")
    return int(bool(errors or (args.require_complete and gaps)))


if __name__ == "__main__":
    sys.exit(main())
