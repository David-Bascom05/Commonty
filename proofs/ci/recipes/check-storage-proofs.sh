#!/usr/bin/env bash
set -Eeuo pipefail
trap 'cat "$TMPDIR/audit.txt" "$TMPDIR/kernel-check.txt" 2>/dev/null || true' ERR
read -r extraction <<< "$dependencyOutputs"
test -n "$extraction"
rm -rf proofs/code/core-lean/Core
cp -R "$extraction/Core" proofs/code/core-lean/Core
chmod u+w proofs/code/core-lean/Core
cp "$externalModels"/*.lean proofs/code/core-lean/Core/
mkdir -p proofs/code/lean/.lake
# Overlay directory entries over immutable dependency files rather than copying
# gigabytes of already-checked Lean objects on every changed core obligation.
cp -as "$proofPackages" proofs/code/lean/.lake/packages
find proofs/code/lean/.lake/packages -type d -exec chmod u+w {} +
cd proofs/code/lean
# Never execute a candidate Lake build hook or candidate manifest override.
rm -f lakefile.lean lakefile.toml lake-manifest.json lean-toolchain
cat > lakefile.toml <<'TOML'
name = "verify"
version = "0.1.0"
[[require]]
name = "aeneas"
path = ".lake/packages/aeneas/backends/lean"
[[lean_lib]]
name = "Core"
srcDir = "../core-lean"
[[lean_lib]]
name = "CoreProofs"
srcDir = "../core-lean"
[[lean_lib]]
name = "Mail"
srcDir = "../mail-lean"
[[lean_lib]]
name = "MailProofs"
srcDir = "../mail-lean"
TOML
python3 - "$proofManifest" <<'PYMANIFEST'
import json,sys
from pathlib import Path
manifest=json.loads(Path(sys.argv[1]).read_text())
for package in manifest['packages']:
    directory=Path('.lake/packages')/package['name']
    if package.get('subDir'):directory/=package['subDir']
    for key in ('url','rev','inputRev','subDir'):package.pop(key,None)
    package.update(type='path',dir=str(directory),copy=False)
Path('lake-manifest.json').write_text(json.dumps(manifest))
PYMANIFEST
lake build CoreProofs
cp "$obligations" TrustedObligations.lean
lake env lean -o .lake/build/lib/lean/TrustedObligations.olean TrustedObligations.lean > "$TMPDIR/audit.txt" 2>&1
# Recheck serialized declarations from a fresh kernel environment, independently
# of tactic execution, before trusting the required theorem axiom inventory.
lake env leanchecker --fresh TrustedObligations > "$TMPDIR/kernel-check.txt" 2>&1
python3 - "$obligations" "$TMPDIR/audit.txt" <<'PY'
from pathlib import Path
import re,sys
expected=re.findall(r'^#print axioms (\S+)$',Path(sys.argv[1]).read_text(),re.M)
if not expected or len(set(expected)) != len(expected):
    raise SystemExit('empty or duplicate trusted theorem inventory')
seen=[]
pattern=re.compile(r"^'([^']+)' (?:does not depend on any axioms|depends on axioms: \[((?:propext|Classical\.choice|Quot\.sound)(?:, (?:propext|Classical\.choice|Quot\.sound))*)\])$")
for line in Path(sys.argv[2]).read_text().splitlines():
    if not line.strip(): continue
    match=pattern.fullmatch(line)
    if not match: raise SystemExit('unexpected proof audit output: '+line)
    seen.append(match.group(1))
if seen != expected: raise SystemExit('required theorem audit incomplete or reordered')
PY
mkdir -p "$out"
cp "$TMPDIR/audit.txt" "$out/axioms.txt"
cp "$TMPDIR/kernel-check.txt" "$out/kernel-check.txt"
