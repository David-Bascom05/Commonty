# What stops core/storage/core reaching Lean

Current source: storage-core `3a7440f` (`./extract-core.sh <checkout> 3a7440f`).
Every function translates, with no patch to the generated Lean and no std model.

## History

- `c98dda4`: four blockers (`next_step`, `ratio_for`, `history`, `plan`); fixed in
  `25d87f5` by `blockers.patch`.
- `081b171`: an Aeneas bug turned `let used_here = contains_u64(existing, p.id) || taken > 0;`
  inside a loop into a `Prop`; `extract-core.sh` patched in a `decide`. Fixed in `3a7440f` by
  moving it into `fn disk_used(...) -> bool`, so the patch is gone.
- `081b171`: `u64::saturating_mul` (throttle `times`) needed a hand-written model. Fixed in
  `3a7440f` by `checked_mul` with a match, so `FunsExternal.lean` has no model.

## Left as axioms, unreachable

`bool != bool` and `Option: Debug` come from derives. No function the proofs cover reaches
them and `./check.sh` fails if a headline theorem ever depends on them. Dropping the
`#[derive(Debug, PartialEq)]` that produce them would remove them; nothing needs it.
