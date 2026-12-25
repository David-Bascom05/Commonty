#!/usr/bin/env python3
"""Check recorded extraction source hashes, including added/deleted files.

This is an interim freshness guard, NOT proof that extraction ran correctly
or that all extraction dependencies are captured. See repository-ci.md.
"""
from pathlib import Path
import hashlib
import sys

CORES = (
    ("core-lean", "core/storage/core/src"),
    ("accounts-lean", "core/accounts/core/src"),
    ("mail-lean", "core/mail/core/src"),
    ("control-lean", "core/control/core/src"),
    ("updates-lean", "core/updates/core/src"),
    ("ci-lean", "core/ci/core/src"),
    ("records-lean", "core/records/rules/src"),
)


def source_manifest(root: Path, source: str) -> str:
    directory = root / source
    if not directory.is_dir() or directory.is_symlink():
        raise ValueError(f"missing or symlinked source directory: {source}")
    lines = []
    for path in sorted(directory.rglob("*")):
        if path.is_symlink():
            raise ValueError(f"symlink is not an extraction source: {path}")
        if path.is_dir():
            continue
        if not path.is_file():
            raise ValueError(f"not a regular source file: {path}")
        name = path.relative_to(root).as_posix()
        if "\n" in name or "\r" in name or "\\" in name:
            raise ValueError(f"unsupported source name: {name!r}")
        lines.append(f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {name}\n")
    if not lines:
        raise ValueError(f"empty source directory: {source}")
    return "".join(lines)


def check(root: Path, cores=CORES) -> list[str]:
    errors = []
    for lean, source in cores:
        try:
            actual = source_manifest(root, source)
            recorded = (root / "proofs/code" / lean / "SOURCE_HASHES").read_text()
            if actual != recorded:
                errors.append(f"{source}: extraction source hashes differ; run the matching extract script")
        except (OSError, ValueError) as error:
            errors.append(f"{source}: {error}")
    return errors


if __name__ == "__main__":
    errors = check(Path(__file__).resolve().parents[2])
    for error in errors:
        print(error, file=sys.stderr)
    if not errors:
        print("Extraction source hashes match (correspondence proof still required).")
    sys.exit(bool(errors))
