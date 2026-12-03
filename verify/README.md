# verify: Rust storage core to Lean, through Charon and Aeneas

The Rust in `storage/core` is translated to Lean by Charon (Rust MIR to LLBC) and
Aeneas (LLBC to a pure Lean program in a `Result` monad). Theorems about the
translated functions are proved here, in `verify/lean`, against the Aeneas Lean
library.

## Versions (pinned)

```
aeneas        github:AeneasVerif/aeneas bdd300bddcc9704c6c46273d38478ed30af1c5f3 (2026-12-02)
charon        github:AeneasVerif/charon c15e066e00d7e4968a743d5095aa8e14e5a7c530, `charon version` 0.1.332
rust          nightly-2026-11-25 (inside the charon package; nothing to install)
lean          leanprover/lean4:v4.36.0 (same as backends/lean in aeneas, and as proofs/storage)
mathlib       v4.36.0 (fc4f59e577feb1a4956671bc04ac18aaaf8cd842), from the prebuilt cache
aeneas (Lean) same aeneas rev, subDir backends/lean, required by verify/lean/lakefile.toml
```

`verify/flake.nix` takes both tools from the Aeneas flake (which pins Charon and
its nightly); `verify/flake.lock` fixes the rev. To move to a newer Aeneas, change
the rev in `flake.nix` and in `lean/lakefile.toml` together, then
`nix flake lock` and `lake update aeneas`.

## Commands

All heavy steps go through `~/.local/bin/fbuild` (memory-capped scope).

```sh
cd verify

# 1. tools (first time ~15 min: Charon's Rust build and Aeneas' OCaml build)
FBUILD_MEM=8G ~/.local/bin/fbuild nix build .#default -o result-tools
result-tools/bin/charon version            # 0.1.332 (c15e066e...)

# 2. Lean deps (Mathlib from the cache, never built)
cd lean
FBUILD_MEM=4G ~/.local/bin/fbuild lake update
FBUILD_MEM=4G ~/.local/bin/fbuild lake exe cache get
FBUILD_MEM=6G ~/.local/bin/fbuild lake build Aeneas
cd ..

# 3. Rust to Lean, for any crate (copies it to target/src first, never writes the source)
./extract.sh example Example VerifyExample
#   = charon cargo --preset=aeneas --dest-file=target/Example.llbc
#     aeneas -backend lean -loops-to-rec -dest lean -subdir Example -namespace VerifyExample target/Example.llbc

# 4. proofs
cd lean && FBUILD_MEM=6G ~/.local/bin/fbuild lake build
```

`-loops-to-rec` makes each loop a recursive `_loop` function (proved with
`unfold`, `step`, `termination_by`); the Aeneas docs recommend it for proofs.
The namespace must not be a Lean keyword (`example` failed).

## What is here

- `example/`: a tiny crate (index loops over `Vec<u64>` and slices, a struct,
  an enum, `Vec::push`). `lean/Example/Example.lean` is its translation,
  `lean/Example/Proofs.lean` proves:
  - `VerifyExample.count_at_least_spec`: `count_at_least xs k` succeeds and
    returns exactly the number of elements `>= k` (no overflow, no panic).
  - `VerifyExample.push_unique_spec`: `push_unique v x` leaves `v` unchanged
    when `x` is in it and appends `x` otherwise (given `v` is below
    `usize::MAX` long).
- `probe/`: one function per Rust feature, to see what translates. Results in
  `SUBSET.md`.
- `core-lean/`, `BLOCKERS.md`: the storage core (phase 2).
