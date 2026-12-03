# What stops storage/core reaching Lean

Current source: storage-core `081b171` (`./extract-core.sh <checkout> 081b171`).
Every function translates. The four blockers found at `c98dda4` (`next_step`,
`ratio_for`, `history`, `plan`) were fixed in `25d87f5` with `blockers.patch`.

## Open

1. Aeneas bug, `place::choose` (place.rs 145): `let used_here =
   contains_u64(existing, p.id) || taken > 0;` inside a loop becomes
   `ok (taken > 0#u64)` with no expected type, which Lean reads as a `Prop`,
   and the file does not build. `extract-core.sh` adds the missing `decide`
   (same meaning, nothing trusted) until the Rust changes. Rust fix, tested:
   ```rust
   fn disk_used(existing: &[u64], taken: u64, id: u64) -> bool {
       contains_u64(existing, id) || taken > 0
   }
   // in choose: let used_here = disk_used(existing, taken, p.id);
   ```
   The rule: a `bool` built from a comparison in a `let` inside a loop needs a
   function returning `bool` around it (or an `if`).

## Std gaps (trusted models)

- `u64::saturating_mul` (throttle.rs `times`): modelled in
  `core-lean/Core/FunsExternal.lean` from the Rust docs. Rust fix to remove it:
  `match a.checked_mul(b) { Some(x) => x, None => u64::MAX }`.
- `bool != bool` and `Option: Debug` stay axioms: they come from derives and no
  function the proofs use reaches them. Rust fix: drop `#[derive(Debug)]` from
  types in the core, or keep them; the audit checks they are not used.
