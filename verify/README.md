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

## What is proved about storage/core (081b171)

Every theorem is about the Lean that Aeneas generated from the Rust (`core-lean/Core`,
source commit in `core-lean/SOURCE_REV`), so it also covers panics and overflow: each
`f ⦃ r => P r ⦄` means `f` returns (no panic, no overflow) and its result satisfies `P`.
`./check.sh` builds all of it and checks that every listed theorem rests only on Lean's three
standard axioms. Every function of the crate translates; nothing is blocked.

Status per function. "proved" names the property and theorem; "spec" means a helper with a
functional spec used by the proved ones; "-" is not proved yet, with the reason.

```
module    function                status  property                                          theorem
durable   surviving               proved  = #distinct pieces < n held outside failed       durable.surviving_spec
          rebuildable             proved  true <-> valid ratio and >= k pieces survive      durable.rebuildable_spec
                                          k+m on distinct places, any <= m lost: true       durable.rebuildable_of_distinct
          spare                   proved  survivors - k, floored; 0 for a bad ratio         durable.spare_spec
gc        deletable               proved  never a referenced or pinned chunk; = filter      gc.deletable_safe, gc.deletable_spec
          live_set                proved  sorted union of referenced and pinned             gc.live_set_union
          bundle_fate             proved  Delete <-> no chunk of the bundle is live         gc.bundle_fate_delete_iff
history   thin                    proved  keeps pinned, in-window, and a newest version     history.thin_keeps
          newest                  spec    latest time, ties to the later position           history.newest_spec
          age/tier/bucket/
          newest_in_bucket        spec    total (no panic)                                  history.*_spec
index     compare_id              proved  three-way lexicographic order on (device, seq)    index.compare_id_spec
          compare_version         proved  three-way lexicographic order on all fields       index.compare_version_spec
          merge_ids               proved  sorted union; comm, assoc, idem                   index.merge_ids_{spec,comm,assoc,idem}
          merge_versions          proved  sorted union                                      index.merge_versions_spec
          merge                   proved  comm, assoc, idem, keeps canonical; = Finset      index.merge_{comm,assoc,idem,canonical,union}
                                          union (the model's Storage.merge)
          sort_ids                proved  canonical, same members                           index.sort_ids_spec
          forget                  proved  tombstones: keeps every id, adds exactly the ids  index.forget_spec
          contains_id             proved  binary search = membership (sorted input)        index.contains_id_spec
          parents                 proved  canonical list of every parent id                index.parents_spec
          heads                   proved  head <-> no version names it as parent           index.heads_spec
                                          (the model's ¬Superseded)
          compare_parent,
          copy_parent, clone      spec    order / identity                                  index.compare_parent_spec, ...
          sort_versions           -       same shape as sort_ids; not done (time)
          insert                  -       merge_versions with one version; not stated yet
          versions_canonical,
          ids_canonical, canonical -      the Canonical predicate is used as a hypothesis instead
          listing, listed,
          wins_over               -       not done (time): nested loops over path groups
          history, in_history,
          conflict_name           -       not done (time)
nearest   by_distance             proved  every index once, sorted by (distance, index)     nearest.by_distance_spec
          nearest                 proved  <= k valid held indices, nearest first, and none  nearest.nearest_spec
                                          left out is nearer
          nearer                  spec    = (distance, index) comparison                    nearest.nearer_spec
order     compare_hash            proved  lexicographic order on bytes                      order.compare_hash_spec
          compare_bytes           proved  lexicographic order on bytes                      order.compare_bytes_spec
          compare_u64             spec                                                      order.compare_u64_spec
          contains_hash           proved  binary search = membership (sorted input)        order.contains_hash_spec
          contains_u64, count_u64 spec    membership, count                                 order.contains_u64_spec, ...
          sort_u64                proved  ascending permutation of the input                order.sort_u64_spec
          same_bool, sort_u64_descending,
          distinct_u64, hashes_strictly_sorted  -  not needed by the proved properties yet
place     choose                  proved  never reuses a disk (all distinct, none of the    place.choose_never_reuses_disk
                                          stripe's stored disks); regions spread first      place.choose_spec
          survivable              proved  largest t with the t largest groups <= m          place.survivable_spec
          find_place, crowding,
          less_crowded, has_room  spec                                                      place.*_spec
          spread, group_sizes,
          level_key               -       not done (time); survivable is the core of it
          up_disks/regions/boxes,
          roomy_disks             -       counters, not done
ratio     effective_ratio         proved  = model's effective for D >= k disks; DIFFERS     ratio.effective_ratio_spec,
                                          below k (counterexample 4+4 on 2 disks)           ratio.effective_ratio_below_k_differs
          start                   proved  old set full, new empty, margin old_m             ratio.start_spec
          apply                   proved  any step keeps one set complete, margin kept      ratio.apply_safe
          lose_new                proved  costs at most one unit of margin                  ratio.lose_new_spec
          next_step               proved  write missing new first; drop old only once      ratio.next_step_spec
                                          the new set is complete
          readable                proved  = margin 0; readable from any margin             ratio.readable_spec, migration_readable
          new_complete, count_true,
          filled, first_with,
          valid_ratio             spec                                                      ratio.*_spec
          ratio_for, pick,
          deeper_rule, in_folder  -       not done (time)
          piece_len, current      -       not done
repair    plan                    proved  each missing piece: one task or waiting, never    repair.plan_one_repairer
                                          two tasks; repairer = rule's choice
          alive_places            proved  sorted live places; same for any report order     repair.alive_places_spec,
                                                                                            repair.alive_places_agree
          repairer                proved  alive[piece mod |alive|], none iff no one alive   repair.repairer_spec
          apply_task              proved  adds exactly the new holder; never lowers         repair.apply_task_{spec,never_worse}
                                          survivors
          apply_remove            proved  removes exactly that holder; never lowers         repair.apply_remove_{spec,never_worse}
                                          survivors when the piece is kept elsewhere
          piece_alive, piece_silence,
          max_gen, kept_copy,
          contains_holder, threshold spec total (no panic)                                  repair.*_spec
          tasks_for               -       filter, not done
spot      pass_chance             proved  >= model's (1-p)^N: an upper bound on cheating    spot.pass_chance_spec
          checks_needed           proved  answer n => (1-1/T)^n <= target                   spot.checks_needed_sound
          ceil_div                spec                                                      spot.ceil_div_spec
          pass_chance_distinct, gcd -     not done (time)
throttle  take                    proved  per-step budget; never starves                    throttle.take_budget, throttle.take_eventually
                                  proved  any window: let through <= start + rate * secs    budget_window (sums take_budget)
                                          (an oversized request counts as one full bucket)
          refill                  proved  <= burst, + at most rate per second               throttle.refill_spec
          add_capped, times       spec    saturating arithmetic                             throttle.*_spec
```

Findings:
- `ratio::effective_ratio` matches the model's `effective` (k' = min(k, s), m' = s - k',
  s = min(n, D)) only when there are at least `k` disks. Below `k` the code keeps
  `ceil(D*k/n)` data pieces and the rest parity, where the model keeps D data pieces and no
  parity: target 4+4 on 2 disks gives 1+1 in the code and 2+0 in the model
  (`ratio.effective_ratio_below_k_differs`). One of the two should change.
- `throttle::take` lets a request bigger than the bucket through when the bucket is full, so
  in a window the bytes let through can exceed `start + rate * seconds` by that request's
  excess over `burst`. The proved budget counts such a request as one full bucket.
- `gc::bundle_fate` sums sizes in u128 and doubles the live total; it is total only for
  fewer than 2^63 chunks (a hypothesis of the theorem, never reached in practice).

Relation to the abstract models (storage-proofs 2217a8b, `proofs/storage/Storage`):
their types are mathematical (ids in `ℕ`, an index as a `Finset`, abstract repair states)
and differ from the generated ones, and building their Lake project would write into their
worktree, so this project does not import it. Where a model function exists it is copied with
its source and proved equal or refined:
- merge: `mergeL_toFinset`, `index.merge_union`: as sets the extracted merge is `Finset`
  union, which is `Storage.merge`; their `merge_comm`, `converge`, `keep_both` apply.
- heads: `index.heads_spec` is `Storage.heads`' `¬ Superseded` on the extracted index.
- effective ratio: `modelEffective` copied from `Storage.effective` (PlacementDistinct.lean).
- spot checks: `modelPass` is the right side of `Storage.SpotCheck.pass_probability`,
  which the model proves equal to the exact probability.
- migration: `OneComplete` is the model's `Inv.oneComplete`; `ratio.apply_safe` keeps it
  for every step the code can take, wrong ones included.

Trusted, besides Lean, the Aeneas library and Charon/Aeneas' translation: the model of
`u64::saturating_mul` in `core-lean/Core/FunsExternal.lean` (`bool !=` and `Option: Debug`
stay axioms, reached by no function proved), and one textual fix `extract-core.sh` applies
to the generated Lean for an Aeneas bug (BLOCKERS.md). Assumptions in the statements: inputs
fit in memory (sums of lengths below `usize::MAX`), and the sorted inputs the Rust doc
comments require.
