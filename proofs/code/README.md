# verify: Rust storage core to Lean, through Charon and Aeneas

The Rust in `core/storage/core` is translated to Lean by Charon (Rust MIR to LLBC) and
Aeneas (LLBC to a pure Lean program in a `Result` monad). Theorems about the
translated functions are proved here, in `proofs/code/lean`, against the Aeneas Lean
library.

## Versions (pinned)

```
aeneas        github:AeneasVerif/aeneas bdd300bddcc9704c6c46273d38478ed30af1c5f3 (2026-12-02)
charon        github:AeneasVerif/charon c15e066e00d7e4968a743d5095aa8e14e5a7c530, `charon version` 0.1.332
rust          nightly-2026-11-25 (inside the charon package; nothing to install)
lean          leanprover/lean4:v4.36.0 (same as backends/lean in aeneas, and as proofs/model)
mathlib       v4.36.0 (fc4f59e577feb1a4956671bc04ac18aaaf8cd842), from the prebuilt cache
aeneas (Lean) same aeneas rev, subDir backends/lean, required by proofs/code/lean/lakefile.toml
```

`proofs/code/flake.nix` takes both tools from the Aeneas flake (which pins Charon and
its nightly); `proofs/code/flake.lock` fixes the rev. To move to a newer Aeneas, change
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
- `core-lean/Core/`: core/storage/core translated (`./extract-core.sh`, source rev in
  `core-lean/SOURCE_REV`). `Types.lean`/`Funs.lean` are generated and used
  unchanged; `FunsExternal.lean`/`TypesExternal.lean` are Aeneas' templates with
  no std model in them.
- `core-lean/CoreProofs/`: the proofs about it. `BLOCKERS.md`: what did not
  translate and the Rust changes that fixed it.
- `./check.sh`: builds everything and audits that the headline theorems use
  only Lean's standard axioms (no `sorry`, no axiom from an untranslated body).

## What is proved about core/storage/core (core-lean/SOURCE_REV)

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
          step_ok                 proved  generation +1 (a device) or up by any (the root),  account.step_ok_spec
                                          or the same when no device left and no
                                          previous generation is sealed
          links_ok, chain_ok      proved  first link the first root's, each later one       account.{links_ok,chain_ok}_spec
                                          signed by the root in force or a device of the
                                          link before, a valid step, seals only to its
                                          recovery half and devices, the recovery half
                                          kept but at a hand-over, no root as a device
                                          (the model's HandOver.ChainOk)
          seals_ok, link_seals_ok proved  every recipient the recovery half or a device     account.seals_ok_spec
          was_root, no_root_device proved the first root or one handed to before; none     account.{was_root,no_root_device}_spec
          root_at, pinned         proved  the root in force (a fold); past every hand-over  account.{root_at,pinned}_spec
          hand_over_ok,           proved  by the root in force or a vouched device that     account.{hand_over_ok,recovery_ok}_spec
          device_hands_over               witnesses it (device_hands_over_spec),
                                          generation up and sealed,
          recovery_ok, was_device         to a key never a root nor ever a device           account.was_device_spec
          (chain_ok)              proved  after a hand-over at i the old root signs no      account.old_root_refused
                                          later link, is no device from i on and never the
                                          root in force again (Signers refuse it)
          (chain_ok)              proved  from a hand-over to the next, every link seals    account.sealed_after_hand_over
                                          only to the new recovery half and its devices
          opens, needs_rewrite    spec    bundle gen <= held; bundle gen < current          account.{opens,needs_rewrite}_spec
          next_rewrite            proved  the first bundle older than current; none <->     account.next_rewrite_spec
                                          every bundle current (re-encryption done)
          may_replace             proved  an extension, or a longer branch the root in      account.may_replace_spec
                                          force signed, leaving after the last hand-over;  account.may_replace_never_back
                                          never shorter, never another branch but the
                                          root's; a held hand-over is left only by the     account.may_replace_keeps_hand_over
                                          race
          race_wins               proved  the race, exactly (RaceWins): the new branch      account.race_wins_spec
                                          hands over after the fork and a device vouched
                                          for there took part in it; none in the held one
          (may_replace, race)     proved  past a pin, only RaceWins                         account.past_pin_only_race
          vouched_step,           proved  the devices vouched for up to a link: the first   account.{vouched_step,vouched_after,
          vouched_after, vouched          link's, those a vouched device (not the root)     vouched}_spec
                                          added; the recovery path's hand-over re-bases
          witness_ok              proved  the witness vouched (a device of the link before  account.witness_ok_spec
                                          when none is)
          hands_over_after,       proved  a hand-over from a point on; a device of the set  account.{hands_over_after,backed_from}_spec
          backed_from                     signed or witnessed while still listed (the set
                                          follows the branch)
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
          default_policy          proved  DEFAULT_THIN exactly for 8 MiB or more that       history.default_policy_spec
                                          changes often, else Forever
          changes_often,
          count_since             proved  >= 1 version a week over 13 weeks, exact (u128);  history.{changes_often,count_since}_spec
                                          #versions at or after since
          LARGE_FILE, WEEK,
          RATE_WINDOW             spec    8 MiB, 7 days, 13 weeks                           history.*_spec
inbox     seal_gen                proved  the account's generation exactly when the inbox  inbox.seal_gen_spec,
                                          key's is it, else none; never another one        inbox.seal_gen_current
          takes                   proved  true <-> item generation <= newest held           inbox.takes_spec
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
          local_first             proved  the places choose gave, or changed only when the  place.local_first_spec
                                          spread is no worse at any level (SpreadOf: what
                                          spread_spec says; NoWorse: every count >=)
          may_take_local          proved  exact: size known, <= 90% full, no fuller than    place.may_take_local_spec
                                          the fleet (cross-multiplied in u128)
          no_worse, copy_ids      proved  every field >=; a copy                            place.{no_worse,copy_ids}_spec
          local_parity,
          try_slots, try_places   spec    a spare index on a local place; a change kept     place.*_spec
                                          only with its spread no worse
          local_data, fits_local,
          LOCAL_FILE              spec    returns; exact fits; 64 MiB                       place.*_spec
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
waiting   first_look, look        proved  a look adds what the clock says passed, at most 3 waiting.look_spec
                                          days, and never takes any back
          over                    proved  lets go only after 30 true days, whatever the     waiting.over_thirty_days
                                          clock says, if it was set at most once between
                                          the looks; each further time costs at most 3 days waiting.waited_le
          goes                    proved  `over`, and 30 days past the date the deletion    waiting.goes_spec
                                          carries                                           waiting.goes_thirty_days
```

Changes since 6c1a8c1 (Rust at ede6d84):
- `account::step_ok`: the root may move the generation past several (taking an account back
  goes above every generation a branch made), and only a link that moves it may seal the
  one before (`sealed_prev`), so walking the generations always goes down.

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
  model's `ownerRule` in `proofs/model/Storage/WorkerAdversary.lean` assumes;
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

Relation to the abstract models (storage-proofs, `proofs/model/Storage`):
their types are mathematical (ids in `ℕ`, an index as a `Finset`, abstract repair states)
and differ from the generated ones, and building their Lake project would write into their
worktree, so this project does not import it. Where a model function exists it is copied with
its source and proved equal or refined:
- merge: `mergeL_toFinset`, `index.merge_union`: as sets the extracted merge is `Finset`
  union, which is `Storage.merge`; their `merge_comm`, `converge`, `keep_both` apply.
- heads: `index.heads_spec` is `Storage.heads`' `¬ Superseded` on the extracted index.
- effective ratio: `CoreProofs/ModelEffective.lean` is `Storage.effectiveSafe` and its
  `effectiveSafe_spare_mono`, copied from `proofs/model/Storage/EffectiveRatio.lean`.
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

## What is proved about core/accounts/core (SOURCE_REV in accounts-lean/)

`./extract-accounts.sh` translates `core/accounts/core` at a commit (default `HEAD`) into
`accounts-lean/Accounts/` (namespace `AccountsCore`); `accounts-lean/AccountsProofs/` proves it,
built as the `Accounts` and `AccountsProofs` libraries of `lean/lakefile.toml`. Every function
translates with no patch; `FunsExternal.lean` holds one axiom, `Debug` of field-less enums,
which no proved function reaches. `./check.sh` refuses to run when `accounts-lean` is older
than `core/accounts/core/src`, and audits the headline theorems below with the storage ones.

The model's username rule and succession rule are copied verbatim into
`AccountsProofs/Model.lean` and `AccountsProofs/Succession.lean` from `proofs/model/Accounts`;
`org.successor_spec` proves `org::successor` computes the model's `successor`, and
`username.valid_spec` proves the Rust decides exactly
`Accounts.ValidName` (a new name) and `username.standing_spec` `Accounts.StandingName` (a name
in the log) on the same bytes: the model's item 2 (`Accounts.name_safe`) holds of every name
the code accepts.

```
module    function                status  property                                          theorem
username  valid                   proved  true <-> Accounts.ValidName (the model's rule)    username.valid_spec
          well_formed             proved  true <-> Accounts.WellFormed                      username.well_formed_spec
          reserved                proved  true <-> bytes in Accounts.reservedWords          username.reserved_spec
          reserved_is             proved  true <-> the i-th reserved word                   username.reserved_is_spec
          reserved_below          proved  true <-> bytes in the first n reserved words      username.reserved_below_spec
          standing                proved  true <-> Accounts.StandingName (the log's rule)   username.standing_spec
          has_stem                proved  true <-> Accounts.HasStem (a stem, look-alikes)   username.has_stem_spec
          contains, stem_at,
          stem_is, looks          proved  a stem read at an index, Accounts.Looks           username.*_spec
          Name::new               proved  some exactly when valid, holding those bytes      username.Name.new_spec
          Name::stored            proved  some exactly when standing, holding those bytes   username.Name.stored_spec
          bytes_ok, name_byte,
          www, same, copy_bytes,
          same_name, Name::bytes  spec    loop/byte facts, equality, copy                   username.*_spec
log       fresh                   proved  Ok <-> a claimed or renamed name is ValidName     log.fresh_spec
          fresh_at                proved  Ok <-> index < 3 (the cutover) or fresh           log.fresh_at_spec
          apply                   proved  Ok <-> check allows; refused changes nothing;     log.apply_spec
                                          old seq -> Replayed; Ok does effect + seq + time
                                  proved  keeps NamesInv: no two accounts hold one name,    log.apply_inv
                                          keys distinct, names valid, <= 5 old names,
                                          <= 5 open requests per member, every removed
                                          key an account's and never the owner's
                                  proved  seq <= signer's last: Replayed, nothing changed   log.apply_replayed
                                  proved  after Ok the seq is the signer's last             log.apply_records_seq
                                  proved  names change only by the signer's own Rename;     log.apply_own_key
                                          an admin flag turns on only by the owner's
                                          ApproveAdmin of that account, off only by an
                                          admin's Demote/Remove of it, never the owner's
                                  proved  Demote/Remove of the owner: refused, unchanged    log.apply_owner_kept
                                  proved  the owner is never removed; its admin flag stays  log.apply_owner_stays
                                  proved  a removed account's Rename, RequestInvite,        log.apply_removed_refused
                                          Heartbeat refused; nobody proposes, approves or
                                          removes it again; nothing changes
                                  proved  removed stays removed and keeps its names         log.apply_removed_kept
                                  proved  Remove keeps every key, name and earlier name     log.apply_remove_keeps_names
                                  proved  CancelInvite of a key with an account refused;    log.apply_cancel_open_only
                                          an applied one touches no account
                                  proved  the owner moves only at the first claim, to the   log.apply_owner
                                          claimer
                                  proved  before any account an invite leaves only its own  log.apply_first_invites
                                          key invited; the first claim leaves none
          replay                  proved  any log that replays builds a NamesInv state;     log.replay_spec
                                          no hypothesis, never panics
          check                   proved  Ok <-> fresh seq, time not back, action's rules   log.check_spec
          check_heartbeat,
          heartbeat_allowed       proved  Ok <-> account exists, last seen a day ago        log.check_heartbeat_spec
          check_invite_guest      proved  Ok <-> a member (no admin), a key the log names   log.check_invite_guest_spec
                                          nowhere; no cap on guests
          check_close             proved  Ok <-> a guest's own account, not removed, never  log.check_close_spec
                                          the owner's
          guest_invite_live       proved  Ok <-> the claimer's guest invite (if any) is     log.guest_invite_live_spec
                                          open and its maker still a member
          is_guest                proved  true <-> the first account with the key is a      log.is_guest_spec
                                          guest's, not removed
          check_claim, _rename,
          _invite, _request,
          _propose, _approve,
          _decline, _cancel,
          _demote, _remove,
          rename_allowed          proved  Ok <-> the rule as a predicate (ClaimOK, ...)     log.check_*_spec, log.rename_allowed_spec
          effect                  proved  exactly what each action changes (EffectPost)     log.effect_spec
          set_seq, rename_account,
          make_admin, make_member proved  setSeq; one account renamed, old name kept;       log.set_seq_spec, log.rename_account_spec,
                                          one admin flag set / cleared                      log.make_admin_spec, log.make_member_spec
          holder, account_of,
          last_seq, holds,
          in_names, contains_key,
          requested, open_requests,
          without_requests,
          without_key, is_removed,
          is_member,
          is_admin, may_join,
          same_key, new_names     spec    first match / none, count, filter, equality       log.*_spec
          clone, == (derives)     spec    identity, equality                                log.*.clone_spec, eq_spec
org       act                     proved  never panics; refused changes nothing; per-op     org.act_spec
                                          result (Remove/Leave: key gone, epoch + 1)
                                  proved  a non-owner never makes, demotes or removes an    org.act_owners_by_owners
                                          owner
                                  proved  the last owner stays an owner                     org.act_last_owner_stays
                                  proved  nobody raises their own rank                      org.act_no_self_raise
                                  proved  demoting to guest: only guest entries, same       org.act_demote
                                          epoch (no read-key change)
          accepts_write           proved  true <-> the signer's own entry's role writes     org.accepts_write_spec
          succeed                 proved  refused while an owner is active; NoSuccessor     org.succeed_spec
                                          iff no active admin or member; else the model's
                                          successor is the one owner, keys/epoch unchanged
          successor               proved  = Accounts.Succession.successor of the members    org.successor_spec,
                                          (unique, never a guest or inactive)               org.successor_correct
          oldest_active,
          has_active_owner,
          retire_owners, active,
          active_at, rank,
          may_assign              spec    loops, the year rule, ranks, assign table         org.*_spec
                                  proved  a guest's request other than Leave is refused,    org.act_guest
                                          nothing changes
          may                     proved  exactly the permission table                      org.may_spec
          keys_for                proved  current epoch exactly for members                 org.keys_for_spec
          drop_member             proved  member filtered out, epoch + 1, Exhausted at max  org.drop_member_spec
          member_of, owners,
          without, last_owner,
          is_owner, is_manager,
          may_write, may_remove,
          family, work, new_org,
          things_leave, member_is spec    first match, count, filter, presets, tables       org.*_spec
          clone, == (derives)     spec    identity, equality                                org.*.clone_spec, eq_spec
usage     charge                  proved  Some (used+add) exactly when it fits the limit    usage.charge_spec
          charge_shared           proved  each member +ceil(add/n) and within its limit;    usage.charge_shared_spec
                                          n * share >= add; None if anyone is full
          stored                  proved  ceil(len/k) * (k+m), None iff k = 0 or overflow   usage.stored_spec
          capacity                proved  limit/(k+m)*k, never above the limit              usage.capacity_spec
          limit, release,
          ceil_div, all_fit,
          add_each                spec    max, truncated sub, ceiling, loops                usage.*_spec
hold      may_claim, held_by_other proved  true <-> no other invite's live hold on the name  hold.may_claim_spec, hold.held_by_other_spec
          check_hold              proved  Ok <-> the model's HoldOK                         hold.check_hold_spec
          release                 proved  = the live holds of other invites, in order       hold.release_spec
          place                   proved  refused as check_hold refuses; else the released  hold.place_spec
                                          holds and one of the invite's: its live hold on
                                          this name kept, or a new one ending now + 30 min
                                  proved  afterwards every hold on the name is the invite's  hold.place_exclusive
                                  proved  no hold ends past now + 30 min                    hold.place_short
                                  proved  holding again keeps the hold, unchanged           hold.place_no_extension
          live, by, on, hold_of,
          other_live_on, kept,
          may_hold, HOLD_SECS     spec    comparisons, first match, filter step             hold.*_spec
signin    speaker_ok              proved  the model's SpeakerOk: a registered account's     signin.speaker_ok_spec
                                          root or listed ways, else its own key; never
                                          for an account the names log removed
                                  proved  false for every key once the account is removed   signin.speaker_ok_removed
          check                   proved  Ok <-> not removed and the model's                signin.check_spec
                                          register/add/remove rules
                                  proved  a removed account's every step: Err Removed       signin.check_removed
                                  proved  a revoke of an unvouched way by a way not         signin.check_remove_ok
                                          barred is never refused for room (g)
                                  proved  an added key co-signed and is nobody's (h)        signin.check_adds_proven
                                  proved  a passing step is signed by the account's key     signin.check_speaker
                                          (registering) or its root or a listed way
          check_entry             proved  Ok only when the signer speaks for the entry      signin.check_entry_speaker
          check_root, move_root   proved  only the root in force hands over, co-signed,     signin.{check_root,move_root}_spec
                                          witnessed by a vouched way the table lets         signin.root_hand_over
                                          witness (`MayTable .. Witness`), to a free key; the
                                          old root joins the removed, nothing it asked is
                                          pending, the ask clock and both add counts start
                                          over, every way left is vouched
          check_remove,           proved  a vouched way's removal is asked first, done by   signin.{check_remove,completes,may_ask}_spec
          completes, may_ask              the asker after its wait (a day from a vouched
                                          way, a week from the root or an unvouched way)
                                          unless disputed, or at once by the root; the root
                                          or an unvouched way asks at most hourly, and an
                                          unvouched way never again after a contest
          check_contest,          proved  a vouched way contests the root's or an           signin.{check_contest,check_dispute,check_cancel}_spec
          check_dispute,                  unvouched way's first asks; another vouched way
          check_cancel                    disputes a vouched way's ask (the root decides);
                                          the root cancels any ask
          may, may_in             proved  Ok <-> the table (accounts.md, Who may do what):  signin.{may,may_in}_spec
                                          root all; held target only contests; else use
                                          and contest always, sign in unless asked of,
                                          dispute/remove/grant/redirect by the rows
                                  proved  asked of: no grant, remove or redirect; held      may_target_cannot_escape,
                                          target: contest only; held asker: no remove,      may_held_target_only_contests,
                                          grant, redirect or dispute; any held ask: no      may_held_asker_frozen,
                                          non-root grant or redirect; not held: always use  may_frozen_no_grant,
                                          and contest                                       may_one_device_silences_none
                                  proved  a disputed asker loses only the power to remove   may_disputed_asker_only_loses_remove
                                          (and to finish its own asks)
                                  proved  a way asked of after it asked still finishes      may_finish_begun_before
                                          its own ask (`remove_power`: Finish since)
                                  proved  asks counted per asker, at most 256 between       may_ask_bounded,
                                          rotations; the root is never refused by the       may_ask_root_not_counted,
                                          count; a way's count stops only that way          may_ask_own_count
                                  proved  a way whose removal a device asked (not to be     may_witness_not_asked_by_device
                                          contested) never witnesses a new root
          check_add, check_remove proved  a step asks `may` (no holds in the log); a        signin.target_cannot_escape
                                          completion but the root's is the asker's, after
                                          its wait, never disputed
                                          (taken for good), the storage name stays
          remove_way              proved  the way off the list, kept as removed, only that  signin.remove_way_spec
                                          registration changed
          unvouch,                proved  a removed way vouched and endorsed no more; its   signin.{unvouch,pending_free_of}_spec
          pending_free_of                 asks, made by it or of it, gone
          apply                   proved  Ok <-> check allows; refused changes nothing      signin.apply_spec
          drop_ways, drop_all     proved  the registration's ways all moved to its removed  signin.drop_ways_spec
                                          list, nothing else changed
                                  proved  afterwards it lists no way; every taken key       signin.drop_ways_drops
                                          (the dropped ones too) stays taken
          check_register,
          check_add, check_remove,
          taken, uses, speaks,
          find, listed, named,
          asked_for, has_account,
          free_way, fresh,
          without                 spec    the rules as predicates, loops                    signin.*_spec
guess     may_guess               proved  the model's MayGuess                              guess.may_guess_spec
          lock_for                proved  = the model's lockFor: 0, then an hour doubling,  guess.lock_for_spec
                                          at most a week; no overflow
          guessed                 proved  the model's guessed (no saturation below max)     guess.guessed_spec
```

Not proved in `signin`/`guess`: `effect`, `add_way` and the derives beyond what `apply_spec`
needs (`apply_spec` takes that `effect` returns, i.e. no list at `usize::MAX`), `ways_in`,
`reminder`, `count_ways`, `finished`, `find` of `guess` (no property depends on them). The
lifetime properties (a revoked way never speaks again, one key one account) are the model's
(`proofs/model/Accounts/SignIn.lean`), whose rules `check_spec` shows the Rust decides.
`WaysCaps` (no removed list within 32 of `usize::MAX`) joins `Caps` as an assumption, and
`DropCaps` (a registration's removed and listed ways fit in a `usize` together) for `drop_ways`.
The model knows revoked ways but not accounts the names log removed; after `drop_ways` such an
account lists no way and its keys stay taken, so the model's lifetime properties hold of it as
of any account whose ways were all revoked.

Assumptions in the statements: inputs fit in memory (`Caps`: every list of the state below
`usize::MAX`; `replay` needs none, since a state grows by at most one per entry), and for
`check`/`apply` that no two accounts hold one name, which `apply` itself keeps
(`log.apply_inv`) and `replay` starts from. Not proved: the derived `Debug` impls (formatting).

## What is proved about core/mail/core (SOURCE_REV in mail-lean/)

`./extract-mail.sh` translates `core/mail/core` into `mail-lean/Mail/` (namespace `MailCore`);
`mail-lean/MailProofs/` proves it, built as the `Mail` and `MailProofs` libraries. Every
function translates with no patch and needs no external function (no `Debug` on field-less
enums, whose std model is missing; `FunsExternal.lean` is empty). `./check.sh` refuses an out-of-date `mail-lean` and audits the theorems below.
The model is `proofs/model/Mail`: these show the Rust's steps are the model's steps.

```
module     function          property                                                   theorem
hold       may_drop          a device took it in, or 2 boxes (1 when only 1 is named)   hold.may_drop_spec
stream     take              opens only before the last, at the next index, at most 26  stream.take_spec
           nonce             3 zeros, the index big-endian, the last flag; injective    stream.nonce_spec, stream.nonce_inj
address    has_dot           true <-> 46 in the bytes                                   address.has_dot_spec
           username_ok       true -> no dot                                             address.username_ok_no_dot
           alias_ok          true -> a dot                                              address.alias_ok_dot
directory  holder            none <-> free; some k -> the model's Holds                 directory.holder_spec
           make_alias        Ok: was free, has a dot, appended on for the asker,         directory.make_alias_spec
                             names untouched; refused: unchanged
           switch_alias      names, and every alias's name and account, unchanged;      directory.switch_alias_spec
                             refused: unchanged
           take_names        Ok: every old name kept for its account, no dot, each       directory.take_names_spec
                             once (the model's Step.names guards); refused: unchanged
           deliver           some k -> the lowered address is the model's Delivers k:     directory.deliver_spec
                             no dot and a name of k, or a dot and an alias of k that is on
           well_kept         true -> the model's Inv: names dotless and once, aliases     directory.well_kept_spec
                             dotted and once
           new_directory     empty                                                       directory.new_directory_spec
address    kind              Username -> no dot; Alias -> a dot                          address.kind_spec
           lower             ASCII lowercasing, byte for byte                            address.lower_spec
stream     pieces_for, fits  the piece count; size <= 25 MiB                             stream.{pieces_for,fits}_spec
           start             index 0, not done                                           stream.start_spec
```

Helpers proved on the way (specs): `same`, `same_key`, `name_at`, `alias_at`, the counting
loops (no overflow), `names_shaped`, `names_once`, `names_kept`, `seen_before`,
`alias_seen_before`, `passed`, `letter_or_digit`, `address_byte`, `bytes_ok`, `lower_byte`,
`alias_made`, `alias_of`, `acks_needed`. Every function of the crate has a theorem; the
derived `Clone`/`Debug` impls and the constants are not separately stated.
`make_alias_spec` assumes the aliases vector is below `usize::MAX` long.

## What is proved about core/updates/core (SOURCE_REV in updates-lean/)

`./extract-updates.sh` translates the committed pure update policy into
`updates-lean/Updates/` without patches or handwritten external models.
`UpdatesProofs/Policy.lean` imports `Fleet.Policy` directly from the model project.
All four public functions have total-success correspondence theorems:

- `plan_spec`: optional kept/observed counters and failed/withdrawn flags produce
  exactly the model decision. Corollaries reject older observed authorization and
  withdrawn releases.
- `authorize_spec`: authorization is the maximum of previous and candidate counters;
  `authorization_never_decreases` proves monotonicity.
- `rollback_allowed_spec`: rollback requires ordered counters, urgency, compatible
  protocol and matching signer roots. Corollaries refuse mismatched roots and
  incompatible targets.
- `next_counter_spec`: increment succeeds exactly below u64 maximum;
  `exhausted_counter_refused` proves maximum cannot wrap.

Runtime correspondence: CLI `shared/update.rs` calls `plan` and `authorize`;
`shared/release.rs` calls `next_counter` and the ordering portion of
`rollback_allowed`; `bin/commonty-agent.rs` calls `rollback_allowed` with the
actual protocol/root comparison results. `Fleet.Policy.rollback_authorize_matches`
connects the authorization maximum to the existing rollback transition model.
The code audit checks these ten extracted theorems and both model bridge theorems.
CI, the local checker and `proofs-current` reject stale extracted source.

This boundary does not prove signatures, parser/metadata correctness, artifact
hashes, filesystem durability, the calling CLI's IO or full transition sequence,
format compatibility, Worker rollout logic, account-admin delegation or fencing.
The boolean inputs assume those checks were performed correctly. An untrusted
host can ignore the updater, and an observed counter cannot establish that an
unseen newer authorization or revocation does not exist. Runtime integration is
covered separately by Rust, Worker and Nix VM tests.
