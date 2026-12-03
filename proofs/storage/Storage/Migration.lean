import Storage.Durability

/-!
Property 4: changing a file's ratio is safe, even stopped halfway.

A stripe moves from ratio `old` to ratio `new`. The new pieces are written one by one onto
distinct places; old pieces are removed one by one, only once every new piece is in place.
The run may stop after any step (a crash, a box going away, the owner changing their mind).

* `migration_safe`: at every reachable point, losing any `min old.m new.m` places leaves the
  file rebuildable from the old pieces or from the new ones.
* `early_drop_unsafe`: removing an old piece before the new set is complete can leave a file
  that one failure destroys, with ratio 2+1 to 2+1.
-/

open Finset

namespace Storage.Migration

structure State where
  /-- Places holding pieces of the old encoding. -/
  oldHave : Placement
  /-- Places holding pieces of the new encoding written so far. -/
  newHave : Placement

inductive Step (new : Ratio) : State → State → Prop
  | writeNew (s : State) (p : Place) :
      p ∉ s.newHave → s.newHave.length < new.n → Step new s { s with newHave := p :: s.newHave }
  | dropOld (s : State) (p : Place) :
      s.newHave.length = new.n → Step new s { s with oldHave := s.oldHave.erase p }

/-- States reachable from the start: the old stripe complete on distinct places, nothing new. -/
inductive Reachable (old new : Ratio) (oldPl : Placement) : State → Prop
  | start : Reachable old new oldPl { oldHave := oldPl, newHave := [] }
  | step {s s' : State} : Reachable old new oldPl s → Step new s s' → Reachable old new oldPl s'

/-- The file can be rebuilt after losing the places `failed`: from the old pieces or the new. -/
def Rebuildable (old new : Ratio) (s : State) (failed : Finset Place) : Prop :=
  old.k ≤ (survivors s.oldHave failed).card ∨ new.k ≤ (survivors s.newHave failed).card

structure Inv (old new : Ratio) (s : State) : Prop where
  oldNodup : s.oldHave.Nodup
  newNodup : s.newHave.Nodup
  newLen : s.newHave.length ≤ new.n
  oneComplete : s.oldHave.length = old.n ∨ s.newHave.length = new.n

theorem step_inv {old new : Ratio} {s s' : State} (h : Step new s s') (hi : Inv old new s) :
    Inv old new s' := by
  cases h with
  | writeNew p hp hlen =>
      refine ⟨hi.oldNodup, List.nodup_cons.mpr ⟨hp, hi.newNodup⟩, ?_, ?_⟩
      · simp only [List.length_cons]; omega
      · rcases hi.oneComplete with h | h
        · exact Or.inl h
        · exfalso; omega
  | dropOld p hfull =>
      exact ⟨hi.oldNodup.erase p, hi.newNodup, hi.newLen, Or.inr hfull⟩

theorem reachable_inv {old new : Ratio} {oldPl : Placement} (hpl : oldPl.Nodup)
    (hlen : oldPl.length = old.n) {s : State} (h : Reachable old new oldPl s) : Inv old new s := by
  induction h with
  | start => exact ⟨hpl, List.nodup_nil, by simp, Or.inl hlen⟩
  | step _ hs ih => exact step_inv hs ih

/-- Property 4: at every point of a ratio change, stopped there or not, the file survives the
loss of any `min old.m new.m` places. -/
theorem migration_safe (old new : Ratio) (oldPl : Placement) (hpl : oldPl.Nodup)
    (hlen : oldPl.length = old.n) (s : State) (hs : Reachable old new oldPl s)
    (failed : Finset Place) (hf : failed.card ≤ min old.m new.m) :
    Rebuildable old new s failed := by
  have hi := reachable_inv hpl hlen hs
  rcases hi.oneComplete with h | h
  · exact Or.inl (durability_distinct s.oldHave old h hi.oldNodup failed (hf.trans (min_le_left _ _)))
  · exact Or.inr (durability_distinct s.newHave new h hi.newNodup failed (hf.trans (min_le_right _ _)))

/-- Sharper: while the old set is complete the file survives `old.m` losses; once the new set
is complete, `new.m`. -/
theorem migration_safe_phase (old new : Ratio) (oldPl : Placement) (hpl : oldPl.Nodup)
    (hlen : oldPl.length = old.n) (s : State) (hs : Reachable old new oldPl s)
    (failed : Finset Place) :
    (s.oldHave.length = old.n → failed.card ≤ old.m → Rebuildable old new s failed) ∧
    (s.newHave.length = new.n → failed.card ≤ new.m → Rebuildable old new s failed) := by
  have hi := reachable_inv hpl hlen hs
  exact ⟨fun h hf => Or.inl (durability_distinct s.oldHave old h hi.oldNodup failed hf),
    fun h hf => Or.inr (durability_distinct s.newHave new h hi.newNodup failed hf)⟩

/-! ### Why the old pieces must stay -/

def pA : Place := ⟨1, 1, 1, 1⟩
def pB : Place := ⟨2, 2, 2, 2⟩
def pC : Place := ⟨3, 3, 3, 3⟩

/-- With a step that drops an old piece before the new set is complete, a 2+1 to 2+1 change
that has written one new piece and dropped one old piece loses the file to the single failure
of `pB`, though both ratios tolerate one loss. -/
theorem early_drop_unsafe :
    let s : State := { oldHave := [pA, pB, pC].erase pA, newHave := [pB] }
    ¬ Rebuildable ⟨2, 1⟩ ⟨2, 1⟩ s {pB} := by
  intro s
  simp only [Rebuildable, not_or, not_le]
  constructor <;> decide

end Storage.Migration
