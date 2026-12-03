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
- `core-lean/Core/`: storage/core translated (`./extract-core.sh`, source rev in
  `core-lean/SOURCE_REV`). `Types.lean`/`Funs.lean` are generated; only
  `FunsExternal.lean` (std models) and `TypesExternal.lean` are hand-kept.
- `core-lean/CoreProofs/`: the proofs about it. `BLOCKERS.md`: what does not
  translate and the Rust change that fixes it (`blockers.patch`).
- `./check.sh`: builds everything and audits that the headline theorems use
  only Lean's standard axioms (no `sorry`, no axiom from an untranslated body).

## What is proved about storage/core (c98dda4)

Every theorem is about the Lean that Aeneas generated from the Rust, so it
covers panics and overflow too: each `f ⦃ r => P r ⦄` means `f` returns
(no panic, no overflow) and its result satisfies `P`.

```
1 durability  durable.surviving_spec          surviving = #distinct pieces < n held outside failed
              durable.rebuildable_spec        rebuildable = true  <->  valid ratio and >= k survive
              durable.spare_spec              spare = survivors - k (floored), 0 for a bad ratio
              durable.rebuildable_of_distinct k+m pieces on distinct places, any <= m places lost:
                                              rebuildable returns true
1 placement   place.choose_spec               each new piece goes to an eligible disk (up, room)
                                              holding the fewest pieces of the stripe
              place.choose_no_shared_disk     never a disk already holding a piece of the stripe
                                              (stored or just chosen) when an eligible one holds none
2 repair      repair.apply_task_never_worse   writing a rebuilt piece never lowers survivors
              repair.apply_remove_never_worse removing a duplicate whose piece is kept elsewhere
                                              never lowers survivors
3 repair      repair.repairer_spec            repairer = alive[piece mod #alive], none iff no one
5 cleanup     gc.deletable_spec               result = stored minus referenced minus pinned
              gc.deletable_safe               never selects a referenced or pinned chunk
              order.contains_hash_spec        the binary search is membership on sorted lists
6 thinning    history.thin_keeps              keeps every pinned version, every version in the
                                              window (30 days by default) and a newest version
7 merge       index.merge_spec                merge = sorted union (mergeL) of both lists
              index.merge_comm / _assoc / _idem / _canonical   on canonical indexes
              index.merge_union               as sets, merge is union: the proof model's merge
              index.merge_ids_comm / _assoc / _idem            the same for forgotten ids
```

Relation to the abstract models (storage-proofs, `proofs/storage/Storage`):
their types are mathematical (ids in `ℕ`, an index as a `Finset`, abstract
repair states) and differ from the generated ones, so this project does not
import theirs. Instead each code theorem above is the concrete form of their
statement, and the merge has an explicit refinement: `mergeL_toFinset` and
`index.merge_union` show the extracted merge is `Finset` union on the element
sets, which is exactly `Storage.merge`, so their `merge_comm`, `converge` and
`keep_both` apply to the extracted merge read as sets.

Trusted, besides Lean and the Aeneas library: the hand models in
`core-lean/Core/FunsExternal.lean` (`Ordering ==`, `bool !=`, `Option`
clone/eq, `Vec::pop`, `Vec::default`), and Charon/Aeneas' translation.
Assumptions in the statements: inputs fit in memory (`length + length ≤
usize::MAX`) and the sorted inputs the Rust doc comments already require.

Not proved yet: `ratio::next_step`, `ratio::ratio_for`, `index::history` and
`repair::plan` (do not translate, see BLOCKERS.md; their Lean bodies are
`sorry`/axiom and no theorem uses them); `sort_u64` and hence `alive_places`
(the order-independence that makes every box pick the same repairer);
`listing`/`heads`; `spread`/`survivable`; `bundle_fate`/`live_set`;
`spot` chances; the migration steps.
