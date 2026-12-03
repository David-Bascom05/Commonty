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
  `core-lean/SOURCE_REV`). `Types.lean`/`Funs.lean` are generated and used
  unchanged; `FunsExternal.lean`/`TypesExternal.lean` are Aeneas' templates with
  no std model in them.
- `core-lean/CoreProofs/`: the proofs about it. `BLOCKERS.md`: what did not
  translate and the Rust changes that fixed it.
- `./check.sh`: builds everything and audits that the headline theorems use
  only Lean's standard axioms (no `sorry`, no axiom from an untranslated body).

## What is proved about storage/core (6c1a8c1)

Every theorem is about the Lean that Aeneas generated from the Rust (`core-lean/Core`,
source commit in `core-lean/SOURCE_REV`), extracted with no patch and no hand-written std
model, so it also covers panics and overflow: each `f ⦃ r => P r ⦄` means `f` returns (no
panic, no overflow) and its result satisfies `P`. `./check.sh` builds all of it and checks
that every listed headline theorem rests only on Lean's three standard axioms. Every function
of the crate translates and every function has a theorem; nothing is left unproved.

"proved" names the property and theorem; "spec" marks a helper whose functional spec the
proved ones use (it is still a full theorem about the generated code).

```
module    function                status  property                                          theorem
account   same_hash               spec    true <-> equal                                    account.same_hash_spec
          contains_key, subset    spec    membership; every key of a in b                   account.{contains_key,subset}_spec
          may_sign                proved  true <-> the root or a device of the account      account.may_sign_spec
          step_ok                 proved  generation +1, or the same when no device left    account.step_ok_spec
          links_ok, chain_ok      proved  first link the root's, each later one signed by   account.{links_ok,chain_ok}_spec
                                          the root or a device of the link before and a
                                          valid step (the model's AccountChain.ChainOk)
          opens, needs_rewrite    spec    bundle gen <= held; bundle gen < current          account.{opens,needs_rewrite}_spec
          next_rewrite            proved  the first bundle older than current; none <->     account.next_rewrite_spec
                                          every bundle current (re-encryption done)
          may_replace             proved  an extension, or a longer branch the root         account.may_replace_spec
                                          signed; never shorter, never another branch      account.may_replace_never_back
                                          but the root's
durable   surviving               proved  = #distinct pieces < n held outside failed       durable.surviving_spec
          rebuildable             proved  true <-> valid ratio and >= k pieces survive      durable.rebuildable_spec
                                          k+m on distinct places, any <= m lost: true       durable.rebuildable_of_distinct
          spare                   proved  survivors - k, floored; 0 for a bad ratio         durable.spare_spec
          Holder ==               spec    field equality                                    durable.Holder.eq_spec
gc        deletable               proved  never a referenced or pinned chunk; = filter      gc.deletable_safe, gc.deletable_spec
          live_set                proved  sorted union of referenced and pinned             gc.live_set_union
          bundle_fate             proved  Delete <-> no chunk of the bundle is live; total  gc.bundle_fate_delete_iff
                                          for every input (no length hypothesis)
          add_u128                spec    exact u128 sum                                    gc.add_u128_spec
history   thin                    proved  keeps pinned, in-window, and a newest version     history.thin_keeps
          newest                  spec    latest time, ties to the later position           history.newest_spec
          age, tier, bucket,
          newest_in_bucket        spec    exact values, total                               history.{age,tier,bucket,newest_in_bucket}_spec
          MONTH, DEFAULT_THIN     proved  30 days; Thin 30 days / 365 days, no overflow     history.MONTH_spec, history.DEFAULT_THIN_spec
index     compare_id              proved  three-way lexicographic order on (device, seq)    index.compare_id_spec
          compare_version         proved  three-way lexicographic order on all fields       index.compare_version_spec
          compare_parent          spec    order on Option id                                index.compare_parent_spec
          merge_ids               proved  sorted union; comm, assoc, idem                   index.merge_ids_{spec,comm,assoc,idem}
          merge_versions          proved  sorted union                                      index.merge_versions_spec
          merge                   proved  comm, assoc, idem, keeps canonical; = Finset      index.merge_{comm,assoc,idem,canonical,union}
                                          union (the model's Storage.merge)
          sort_ids                proved  canonical, same members                           index.sort_ids_spec
          sort_versions           proved  canonical (strictly sorted), same members         index.sort_versions_spec
          insert                  proved  canonical, = old members plus the new version     index.insert_spec
          forget                  proved  tombstones: keeps every id, adds exactly the ids  index.forget_spec
          contains_id             proved  binary search = membership (sorted input)        index.contains_id_spec
          parents                 proved  canonical list of every parent id                index.parents_spec
          heads                   proved  head <-> no version names it as parent           index.heads_spec
                                          (the model's ¬Superseded)
          ids_canonical,
          versions_canonical,
          canonical               proved  true <-> the Canonical predicate                  index.{ids,versions}_canonical_spec, index.canonical_spec
          in_history, history     proved  = indices of that path's versions not forgotten   index.in_history_spec, index.history_spec
          wins_over               proved  later time, then larger id                        index.wins_over_spec
          listed                  proved  head, not deleted, not forgotten                  index.listed_spec
          listing                 proved  (canonical index) every listed version exactly    index.listing_spec
                                          once; per path one plain entry that no listed
                                          version of the path beats; every other listed
                                          version of the path is a conflict entry
          conflict_name           proved  path[..d] ++ " (conflict from " ++ device ++ ")"  index.conflict_name_spec
                                          ++ path[d..], d the last '.' of the file name
                                          past its first byte (else the end)
          copy_parent, clone      proved  identity                                          index.copy_parent_spec, index.Version.clone_spec
nearest   by_distance             proved  every index once, sorted by (distance, index)     nearest.by_distance_spec
          nearest                 proved  <= k valid held indices, nearest first, and none  nearest.nearest_spec
                                          left out is nearer
          nearer                  spec    = (distance, index) comparison                    nearest.nearer_spec
pad       padme                   proved  = the Padmé length (padmeN): >= len, a multiple   pad.padme_spec, padmeN_ge,
                                          of 2^(E-S) less than one step above when it       padmeN_step
                                          rounds; no overflow, no panic
          bit_len, pow2           spec    bits of x; 2^min(n,63)                            pad.{bit_len,pow2}_spec
order     compare_hash            proved  lexicographic order on bytes                      order.compare_hash_spec
          compare_bytes           proved  lexicographic order on bytes                      order.compare_bytes_spec
          compare_u64             spec                                                      order.compare_u64_spec
          contains_hash           proved  binary search = membership (sorted input)        order.contains_hash_spec
          contains_u64, count_u64 spec    membership, count                                 order.contains_u64_spec, order.count_u64_spec
          sort_u64                proved  ascending permutation of the input                order.sort_u64_spec
          sort_u64_descending     proved  descending permutation of the input               order.sort_u64_descending_spec
          distinct_u64            proved  strictly ascending, same members                  order.distinct_u64_spec
          hashes_strictly_sorted  proved  true <-> strictly sorted                          order.hashes_strictly_sorted_spec
          same_bool               proved  true <-> equal                                    order.same_bool_spec
place     choose                  proved  never reuses a disk (all distinct, none of the    place.choose_never_reuses_disk
                                          stripe's stored disks); regions spread first      place.choose_spec
          disk_used               spec    stored here or already taken                      place.disk_used_spec
          survivable              proved  largest t with the t largest groups <= m          place.survivable_spec
          level_key               proved  region / home / box / disk id by level            place.level_key_spec
          group_sizes             proved  per distinct domain its count, largest first      place.group_sizes_spec
          spread                  proved  per level: #distinct domains of the chosen        place.spread_spec
                                          places, failures = survivable of their sizes
                                          (unknown ids count as a domain of their own)
          up_disks, up_regions,
          up_boxes                proved  = #distinct ids / regions / boxes that are up    place.up_{disks,regions,boxes}_spec
          roomy_disks             proved  = #distinct up disks with room                    place.roomy_disks_spec
          find_place, crowding,
          less_crowded, has_room  spec                                                      place.*_spec
ratio     effective_ratio         proved  = the model's effectiveSafe, every input:         ratio.effective_ratio_spec
                                          none <-> bad ratio or no disks
                                  proved  spare never drops as disks are added              ratio.effective_ratio_spare_mono
          ratio_for               proved  the deepest rule covering the path, else 2+1      ratio.ratio_for_spec
          pick, deeper_rule,
          in_folder               proved  invariant / depth order / folder prefix           ratio.{pick,deeper_rule,in_folder}_spec
          piece_len               proved  multiple of 64, >= 64, k*p >= len, and under      ratio.piece_len_spec, ratio.piece_len_enough
                                          ceil(len/k) + 64 (no wasted block)
          current                 proved  the migration's current (k, m)                    ratio.current_spec
          start                   proved  old set full, new empty, margin old_m             ratio.start_spec
          apply                   proved  any step keeps one set complete, margin kept      ratio.apply_safe
          lose_new                proved  costs at most one unit of margin                  ratio.lose_new_spec
          next_step               proved  write missing new first; drop old only once      ratio.next_step_spec
                                          the new set is complete
          readable                proved  = margin 0; readable from any margin             ratio.readable_spec, migration_readable
          new_complete, count_true,
          filled, valid_ratio     spec                                                      ratio.*_spec
repair    plan                    proved  each missing piece: one task or waiting, never    repair.plan_one_repairer
                                          two tasks; repairer = rule's choice
          alive_places            proved  sorted live places; same for any report order     repair.alive_places_spec,
                                                                                            repair.alive_places_agree
          repairer                proved  alive[piece mod |alive|], none iff no one alive   repair.repairer_spec
          apply_task              proved  adds exactly the new holder; never lowers         repair.apply_task_{spec,never_worse}
                                          survivors
          apply_remove            proved  removes exactly that holder; never lowers         repair.apply_remove_{spec,never_worse}
                                          survivors when the piece is kept elsewhere
          tasks_for               proved  = the tasks whose repairer is that place          repair.tasks_for_spec
          give_way_to             proved  some y only if y > me, the owner's record keeps   repair.give_way_to_spec
                                          the piece at y and not at me; y the highest
                                  proved  two boxes never drop for each other, whatever     repair.give_way_to_never_both
                                          two records they read
          piece_alive, piece_silence,
          max_gen, kept_copy,
          contains_holder, threshold spec total (no panic)                                  repair.*_spec
spot      pass_chance             proved  >= model's (1-p)^N: an upper bound on cheating    spot.pass_chance_spec
          pass_chance_distinct    proved  = prod (h-j)/(T-j) exactly, denominator nonzero   spot.pass_chance_distinct_spec
          gcd                     proved  = Nat.gcd (1 when both are 0)                     spot.gcd_spec
          checks_needed           proved  answer n => (1-1/T)^n <= target                   spot.checks_needed_sound
          ceil_div, ONE           spec                                                      spot.ceil_div_spec, spot.ONE_spec
throttle  take                    proved  per step: granted + left <= before + rate*secs;   throttle.take_budget
                                          granted only if want <= burst
                                  proved  never starves a request within burst              throttle.take_eventually
                                  proved  any window: granted <= burst + rate * seconds     throttle_window_exact (from take_budget)
          refill                  proved  <= burst, + at most rate per second               throttle.refill_spec
          add_capped, times       spec    checked arithmetic, capped                        throttle.*_spec
```

Changes since 815f94b (Rust at 6c1a8c1):
- `account` is new: who may sign an owner's account (`may_sign`), the chain rule
  (`chain_ok`, the model's `Storage.AccountChain.ChainOk` with generations), the order of a
  revoke's re-encryption (`next_rewrite`) and which chain a box takes (`may_replace`, the
  rule `Storage.AccountChain.Accepts` models; `may_replace_never_back` is the monotonicity
  `revoked_stays_out` rests on).
- `pad::padme` is new: the length a sealed chunk is padded to.

Changes since 25f700c (Rust at 815f94b):
- `repair::give_way_to` is new: the only rule by which a box drops a good copy (the owner's
  keep record leaves it out and keeps the piece at a higher place). Its spec is what the
  model's `ownerRule` in `proofs/storage/Storage/WorkerAdversary.lean` assumes;
  `give_way_to_never_both` is the order that makes `keeps_copy` hold.

Changes since be41968 (Rust at 25f700c):
- `effective_ratio` is now the safety-first rule `effectiveSafe` (`min m (D-1)` spare pieces
  below `n` disks, the rest data), proved equal for every input; spare monotonicity carries
  over through `effectiveSafe_spare_mono`.

Changes since 081b171 (Rust at 3a7440f):
- `effective_ratio` now matches the model's proportional rule `effectiveProp`
  (`max 1 ⌈D·k/n⌉` data pieces below `n` disks) for every input, and the model's
  `effectiveProp_spare_mono` carries over to the code (`ratio.effective_ratio_spare_mono`).
  The old 4+4-on-2-disks difference is gone.
- `throttle::take` no longer lets an oversized request through, so the budget is exact:
  `burst + rate * seconds` over any window, no exception for big requests.
- `gc::bundle_fate` is total: `gc.bundle_fate_delete_iff` has no length hypothesis.
- `place::choose` uses `disk_used` and `times` uses `checked_mul`, so `extract-core.sh`
  applies no patch and `FunsExternal.lean` has no model.

Relation to the abstract models (storage-proofs, `proofs/storage/Storage`):
their types are mathematical (ids in `ℕ`, an index as a `Finset`, abstract repair states)
and differ from the generated ones, and building their Lake project would write into their
worktree, so this project does not import it. Where a model function exists it is copied with
its source and proved equal or refined:
- merge: `mergeL_toFinset`, `index.merge_union`: as sets the extracted merge is `Finset`
  union, which is `Storage.merge`; their `merge_comm`, `converge`, `keep_both` apply.
- heads: `index.heads_spec` is `Storage.heads`' `¬ Superseded` on the extracted index.
- effective ratio: `CoreProofs/ModelEffective.lean` is `Storage.effectiveSafe` and its
  `effectiveSafe_spare_mono`, copied from `proofs/storage/Storage/EffectiveRatio.lean`.
- spot checks: `modelPass` is the right side of `Storage.SpotCheck.pass_probability`,
  which the model proves equal to the exact probability.
- migration: `OneComplete` is the model's `Inv.oneComplete`; `ratio.apply_safe` keeps it
  for every step the code can take, wrong ones included.

Trusted, besides Lean, the Aeneas library and Charon/Aeneas' translation: nothing else.
`bool !=` and `Option: Debug` (from derives) stay axioms in `FunsExternal.lean`; no proved
function reaches them, and the audit would fail if one did. Assumptions in the statements:
inputs fit in memory (sums of lengths below `usize::MAX`), the sorted inputs the Rust doc
comments require (e.g. `listing` takes a canonical index, `contains_*` sorted slices), and
for `throttle_window_exact` a bucket that starts at most full.
