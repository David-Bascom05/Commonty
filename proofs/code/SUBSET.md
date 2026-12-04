# Rust that Aeneas can prove (aeneas bdd300bd, charon 0.1.332, 2026-12-03)

Measured on `proofs/code/probe/src/lib.rs` (one function per feature), not taken
from docs. "Axiom" means it translates but the std function has no Lean model:
the function exists in Lean but nothing can be proved about the call until
someone writes a model. Treat axiom as unsupported.

## Works, with proof support

- `while i < v.len() { ... v[i] ... i += 1 }` over `Vec<T>` and `&[T]`.
  Best-supported loop shape; use it for anything we want proved.
- `for i in 0..n` (u32/u64/usize ranges), `for x in s.iter()` on a slice or
  a `Vec` (`v.iter()`), `for (i, x) in s.iter().enumerate()`.
- `break`, `break value` from `loop`, `continue`, `return` inside a single
  (non-nested) loop. Nested loops are fine when only the inner loop is left.
- Plain recursion.
- Structs, tuples, enums with data, `match`, `if let`, `matches!`.
- `#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]` on plain types.
- Integers u8..u128, i8..i128, usize, `as` casts, bit ops, shifts.
  Plain `+ - *` panic on overflow, so each proof must show no overflow (fine
  when there is an obvious bound). `checked_*`, `wrapping_*`,
  `saturating_*`, `min`, `max` are modelled.
- `Option`/`Result` values, `match`, `if let`, `matches!`; `Option::map`,
  `unwrap`, `unwrap_or`; `?` on `Result` (not on `Option`).
- Local closures called directly, and closures passed to `Option::map`.
- Traits with generic functions `fn f<T: Tr>(x: &T)`.
- Methods with `&mut self` on structs, `v[i].field = x`, `v[i].vec.push(x)`.
- `Vec`: `new`, `with_capacity`, `vec![a, b]`, `vec![x; n]`, `len`, `v[i]`,
  `v[i] = x`, `push`, `insert`, `swap`, `contains`, `get`, `clone`,
  `extend_from_slice`, `Vec<Vec<T>>`.
- Slices: `len`, `s[i]`, `&s[a..b]`. Fixed arrays `[u8; 32]`, `==` on them,
  const generics.
- `&mut` arguments, returning `&mut` into a `Vec`.
- `assert!` / `panic!` (become `fail`; the proof shows they are not hit).

## Does not work

Hard errors (the function body is dropped):

- `return` from inside a nested loop.
- `break 'outer` / `continue 'outer` (labelled jumps to an outer loop).
  A plain `break` of the inner loop plus a flag is fine.
- `dyn Trait` (body becomes `sorry`).
- Passing `&mut T` where a generic `T` is expected (`id(&mut x)`), including
  `Self` in trait impls instantiated with `&mut`: Aeneas emits it, the Lean
  does not compile.

- A `bool` `let` built from a comparison inside a loop, e.g.
  `let used = a || n > 0;`: Aeneas emits `ok (n > 0)` untyped, which Lean takes
  as a `Prop` (the file does not build). Put it in a `fn ... -> bool`.

Translate but break the build of the whole Lean file (avoid entirely):

- Iterator adapters: `.filter(..)`, `.map(..)` on iterators, `.any`,
  `.all`, `.count`, `.sum`, `.collect`. Write the loop by hand.

Axioms (no model, no proofs):

- `?` on `Option`. Use `match` (or `Result`).
- `Option<&T>::copied()` / `cloned()`, e.g. `v.get(i).copied()`; `first()`.
  Index after a length check instead.
- `Vec::pop`, `remove`, `swap_remove`, `retain`, `dedup`, `truncate`,
  `clear`, `as_slice`, `sort`, `sort_unstable`, `sort_by_key`, and
  `for x in &vec` (use `vec.iter()` or an index loop). Build a new `Vec` with
  `push` instead of removing; write our own insertion sort (an index-loop
  insertion sort with `swap` translates).
- `HashMap`, `HashSet`, `BTreeMap`, `BTreeSet`, `#[derive(Hash)]`.
  Use sorted `Vec`s (or `Vec<(K, V)>`) with our own lookup.
- `String` methods (even `len`). Keep names/paths out of the pure core;
  use ids (`u64`, `[u8; 32]`).
- `u64::saturating_mul` (`saturating_add` is fine). Use `checked_mul` and match.
- Anything in `std::` beyond the above: time, I/O, threads, randomness.

## How to write the pure core so the proofs are cheap

- Inputs and outputs are plain data: `Vec`, slices, arrays, ints, structs,
  enums. No traits objects, no iterators, no maps.
- Loops are `while i < xs.len()` with an index; one loop per helper function
  when there are two levels (inner loop in its own `fn`).
- Pick the integer width that cannot overflow on real inputs, or use
  `checked_*`/`saturating_*` and say what happens at the edge.
- Keep each function small: the proof of each `fn` uses the lemmas of the ones
  it calls, so ten small functions beat one big one.
