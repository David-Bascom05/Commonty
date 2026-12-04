# Checking the proofs

Two sets of Lean proofs, both Lean 4.36.0 and Mathlib v4.36.0 from its prebuilt
cache:

- `proofs/model`: models of storage and accounts (state machines and
  algorithms). `Axioms.lean` prints what each main theorem rests on.
- `proofs/code/`: proofs on the Rust itself, translated to Lean by Charon and Aeneas
  (`proofs/code/README.md`). `proofs/code/lean/Audit.lean` prints what each rests on.

A theorem may rest only on `propext`, `Classical.choice` and `Quot.sound` (any of
them, or none): no `sorryAx`, no added axiom.

## On every change

`.github/workflows/proofs.yml`, when `proofs/`, `core/storage/core` or
`core/accounts/core` change:

- `current`: `core/storage/core/src` and `core/accounts/core/src` have no change since the
  commit in `proofs/code/core-lean/SOURCE_REV` and `proofs/code/accounts-lean/SOURCE_REV`.
- `models`: builds `proofs/model` and runs `Axioms.lean`.
- `code`: builds `proofs/code/lean` (the Aeneas Lean library comes by git at the rev
  in `lake-manifest.json`) and runs `Audit.lean`.

Locally, without Lean, `nix build .#checks.x86_64-linux.proofs-current` compares
the Rust with `proofs/code/*/SOURCE_HASHES`, which the extract scripts write
(`proofs/code/record-source.sh`).

## Locally

```sh
export PATH="$HOME/.elan/bin:$PATH"

# the models
cd proofs/model
lake exe cache get
FBUILD_MEM=6G ~/.local/bin/fbuild lake build
FBUILD_MEM=6G ~/.local/bin/fbuild lake env lean Axioms.lean

# the code: builds, runs Audit.lean, and refuses an out-of-date accounts-lean
cd ../code/lean
lake exe cache get
cd .. && ./check.sh
```

When the Rust changed: `proofs/code/extract-core.sh` or `proofs/code/extract-accounts.sh`
(they write `SOURCE_REV` and `SOURCE_HASHES`), then the proofs again.
