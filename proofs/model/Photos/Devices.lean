/-!
Several devices, each with a view of storage up to `lag` seconds old (photos.md, Duplicates;
`core/photos/store/src/library.rs`). An original is freed only by a pass that re-reads storage,
for a mark written at least `grace` before, and only if no entry it can see refers to it. A
device writes a new entry that refers to an original only while it sees no mark on it. It may
change an entry it still sees, marked or not: emptying writes the mark just before that entry is
deleted, so such a change is written less than `lag` after the mark, as a new entry unseen would be.

- `written_before_seen`: an entry written while its writer could not yet see the mark was
  written less than `lag` after it.
- `seen_by_the_freer`: with `grace` at least twice `lag`, the freeing pass sees every such entry.
- `never_freed_while_referred`: so no original an entry refers to is ever freed, whatever the
  devices' views and timing.
-/

namespace Photos.Devices

/-- An entry as stored: when it was written, and which original it refers to. -/
structure Entry (K : Type) where
  written : Nat
  content : K

/-- A writer at time `s`, whose view is at most `lag` old, saw no mark written at `w`: the mark
came after its view, so `w > s - lag`. -/
theorem written_before_seen {lag w s v : Nat} (view_age : s ≤ v + lag) (unseen : v < w) :
    s < w + lag := by omega

/-- The freeing pass at `t`, `grace` after the mark, sees what was written before `t - lag`. -/
theorem seen_by_the_freer {lag grace w s t : Nat} (hg : 2 * lag ≤ grace) (hs : s < w + lag)
    (ht : w + grace ≤ t) : s + lag ≤ t := by omega

/-- Every entry referring to `k` was written less than `lag` after `k`'s mark (writers check
for the mark; the mark is only written when no visible entry refers). The pass frees `k` only
if no entry visible at `t` (written by `t - lag`) refers to it, and only `grace` after the mark.
Then no entry at all refers to `k`. -/
theorem never_freed_while_referred {K : Type} {lag grace w t : Nat} {k : K}
    (entries : List (Entry K)) (hg : 2 * lag ≤ grace)
    (writers_checked : ∀ e ∈ entries, e.content = k → e.written < w + lag)
    (after_grace : w + grace ≤ t)
    (none_visible : ∀ e ∈ entries, e.written + lag ≤ t → e.content ≠ k) :
    ∀ e ∈ entries, e.content ≠ k := by
  intro e he hk
  have hs := writers_checked e he hk
  exact none_visible e he (seen_by_the_freer hg hs after_grace) hk

end Photos.Devices
