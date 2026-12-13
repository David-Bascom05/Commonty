# Storage requirement coverage

`requirements.json` maps the eight agreed storage obligations to assumptions,
proofs, implementation checks and explicitly remaining gaps. A declaration does
not by itself establish that a theorem or test passed.

```sh
python3 -m unittest discover -s .github/storage -p 'test_*.py'
python3 .github/storage/coverage.py
python3 .github/storage/coverage.py --require-complete
```

The last command fails on any declared gap or unmapped obligation. The installed
validation authority runs its independently installed checker against candidate
sources and requires readiness before issuing release evidence. Never clear a
gap merely because an unrelated foundation test passed.

The ordinary `storage` GitHub workflow is developer feedback. Authoritative
manual validation uses [the installed service](../../proofs/ci/README.md), which
pins the specifications, theorem statements, required-check policy and tools;
executes isolated checks; proves complete input-closure accounting; authenticates
reusable proof results; and preserves blocking failures across unchanged-input
reruns. Runtime checks execute against the exact artifact-producing closure.
No candidate workflow or editable catalogue can authorize a release by itself.

OS and app signing and installation independently require matching evidence.
Production authority provisioning and external platform artifact producers are
separate operational requirements. A missing policy or missing platform evidence
keeps those gates closed. Linux storage checks do not certify a Windows, macOS,
AppImage or APK package that they did not build and exercise.
