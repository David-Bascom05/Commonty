# What stops storage/core reaching Lean

Extracted from storage-core `c98dda4` ("storage core: every function is total")
with `verify/extract-core.sh`. 171 functions translate; 4 do not. Every fix
below was applied to a copy and re-extracted: with all of them, every function
translates and the Lean builds. `verify/blockers.patch` is the whole change
(`git apply` it in storage-core; it touches only these four places and changes
no behaviour).

## Functions that fail

1. `ratio::next_step`: "Breaks to outer loops are not supported yet".
   Two loops in a row, each with an early `return`, read to Aeneas as a jump
   out of an enclosing loop. Fix: one loop in a helper.
   ```rust
   fn first_with(v: &[bool], value: bool) -> usize { /* index loop, return i */ v.len() }
   pub fn next_step(m: &Migration) -> Step {
       let i = first_with(&m.new_have, false);
       if i < m.new_have.len() { return Step::WriteNew(i as u64); }
       let j = first_with(&m.old_have, true);
       if j < m.old_have.len() { return Step::DropOld(j as u64); }
       Step::Done
   }
   ```

2. `ratio::ratio_for`: "Could not match the contexts" (ratio.rs 37-51).
   A loop body that reads `rules[i]` and `rules[b]` through borrows while
   reassigning `best`. Moving only the comparison into a helper is not enough;
   move the whole step:
   ```rust
   fn pick(rules: &[Rule], path: &[u8], i: usize, best: Option<usize>) -> Option<usize>
   // loop body becomes: best = pick(rules, path, i, best);
   ```

3. `index::history`: "Could not match the contexts" (index.rs 358-360).
   `let v = &idx.versions[i];` held across `out.push(..)`. Fix: the test in a
   helper `fn in_history(idx: &Index, path: &[u8], i: usize) -> bool`.

4. `repair::plan`: "Could not match the contexts" (repair.rs 192-194).
   Same pattern: `let r = &reports[j];` held across `remove.push(r.holder)`.
   Fix (one line): `let r = reports[j];` (`Report` is `Copy`).

Until fixed, the Lean of these four is `sorry` (`ratio_for`, `history`, `plan`) or
an axiom (`next_step`), so nothing about them is proved; `check.sh` makes sure no
proved theorem leans on them.

Rule for the implementation: in a loop, do not keep a `&xs[i]` borrow alive
across a `push` or an assignment to loop state. Copy the element, or move the
body into a helper that takes the slice and the index.

## Std gaps, modelled by hand (trusted)

These translate to `axiom`s. `verify/core-lean/Core/FunsExternal.lean` gives
each a Lean definition following the Rust source, so proofs can go through
them; they are trusted the way the Aeneas library is. Each Rust change below
would remove the model.

- `Ordering == Ordering` (`compare_x(..) == Ordering::Less`, `!=`): used in
  `hashes_strictly_sorted`, `versions_canonical`, `ids_canonical`,
  `ratio_for`, `history`, `listing`, `wins_over`. Rust: `matches!(o, Ordering::Less)`
  or a `match`.
- `Option<VersionId>::clone`, `Option<VersionId>::eq`: from
  `#[derive(Clone, PartialEq)]` on `Version` (its `parent` field). Used by every
  `Version` clone, so by `merge_versions`, `insert`, `sort_versions`. Rust: a
  hand-written `Clone`/`PartialEq` for `Version` matching on `parent`, or keep
  the model.
- `bool != bool`: from `#[derive(PartialEq)]` on `Place`/`Report`. Rust: same.
- `Vec::pop`: `runs.pop()` in `sort_versions` and `sort_ids`. Rust:
  `if runs.len() == 1 { runs[0].clone() } else { Vec::new() }`.
- `Vec::default`: from `#[derive(Default)]` on `Index`. Rust: drop the derive
  or write `Index { versions: Vec::new(), forgotten: Vec::new() }`.

Left as axioms (no function we prove reaches them): `u64: Hash` (from
`#[derive(Hash)]` on `VersionId`) and `Option: Debug`.
