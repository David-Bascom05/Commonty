# Storage requirement coverage

`requirements.json` maps the eight agreed storage obligations to assumptions,
proofs, implementation checks and explicitly remaining gaps. A declaration does
not by itself establish that a theorem or test passed.

```sh
python3 -m unittest discover -s .github/storage -p 'test_*.py'
python3 .github/storage/coverage.py
python3 .github/storage/coverage.py --require-complete
```

The last command fails on any declared gap or unmapped obligation. Never clear
a gap merely because an unrelated foundation test passed.

The `storage` GitHub workflow runs the storage tests and the declaration
check on every pull request and push to main. It is one of the workflows the
release tools require to have passed on the exact commit being released
([repository CI](../../docs/design/repository-ci.md)). Linux storage checks do
not certify a Windows, macOS, AppImage or APK package that they did not build
and exercise.
