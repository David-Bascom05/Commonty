# Checking the proofs

Two sets of Lean proofs, both Lean 4.36.0 and Mathlib v4.36.0 from its prebuilt
cache:

- `proofs/storage`: models of storage and accounts (state machines and
  algorithms). `Axioms.lean` prints what each main theorem rests on.
- `verify/`: proofs on the Rust itself, translated to Lean by Charon and Aeneas
  (`verify/README.md`). `verify/lean/Audit.lean` prints what each rests on.

A theorem may rest only on `propext`, `Classical.choice` and `Quot.sound` (any of
them, or none): no `sorryAx`, no added axiom.

## On every change

`.github/workflows/proofs.yml`, when `proofs/`, `verify/`, `storage/core` or
`accounts/core` change:

- `current`: `storage/core/src` and `accounts/core/src` have no change since the
  commit in `verify/core-lean/SOURCE_REV` and `verify/accounts-lean/SOURCE_REV`.
- `models`: builds `proofs/storage` and runs `Axioms.lean`.
- `code`: builds `verify/lean` (the Aeneas Lean library comes by git at the rev
  in `lake-manifest.json`) and runs `Audit.lean`.

Locally, without Lean, `nix build .#checks.x86_64-linux.proofs-current` compares
the Rust with `verify/*/SOURCE_HASHES`, which the extract scripts write
(`verify/record-source.sh`).

## Locally

```sh
export PATH="$HOME/.elan/bin:$PATH"

# the models
cd proofs/storage
lake exe cache get
FBUILD_MEM=6G ~/.local/bin/fbuild lake build
FBUILD_MEM=6G ~/.local/bin/fbuild lake env lean Axioms.lean

# the code: builds, runs Audit.lean, and refuses an out-of-date accounts-lean
cd ../../verify/lean
lake exe cache get
cd .. && ./check.sh
```

When the Rust changed: `verify/extract-core.sh` or `verify/extract-accounts.sh`
(they write `SOURCE_REV` and `SOURCE_HASHES`), then the proofs again.
