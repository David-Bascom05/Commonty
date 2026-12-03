import CoreProofs.MergeVersions
import CoreProofs.Hash
import CoreProofs.Migration
import CoreProofs.RepairPlan
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

/-- Neighbours in order is the same as sorted, for a strict order. -/
theorem sortedBy_iff_adj {α K : Type} [LinearOrder K] (key : α → K) (l : List α) :
    SortedBy key l ↔ ∀ j (h : j + 1 < l.length), key l[j] < key l[j + 1] := by
  unfold SortedBy
  rw [← List.isChain_iff_pairwise (R := fun x y => key x < key y), List.isChain_iff_getElem]

@[step]
theorem order.hashes_strictly_sorted_loop_spec (a : Slice Hash) (i : Usize) (h1 : 1 ≤ i.val)
    (hi : i.val ≤ a.length + 1)
    (hpre : ∀ j (h : j + 1 < a.val.length), j + 1 < i.val → hkey a.val[j] < hkey a.val[j + 1]) :
    order.hashes_strictly_sorted_loop a i ⦃ b =>
      b = true ↔ ∀ j (h : j + 1 < a.val.length), hkey a.val[j] < hkey a.val[j + 1] ⦄ := by
  unfold order.hashes_strictly_sorted_loop
  simp only []
  split
  · step as ⟨ i2, hi2 ⟩
    step as ⟨ x, hx ⟩
    step as ⟨ y, hy ⟩
    step as ⟨ o, hlt, heq, hgt ⟩
    have hj : i2.val + 1 < a.length := by scalar_tac
    have hxy : a.val[i2.val + 1] = y := by rw [hy]; congr 1; scalar_tac
    cases o with
    | lt =>
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok, ↓reduceIte]
      step as ⟨ i3, hi3 ⟩
      have hpre' : ∀ j (h : j + 1 < a.val.length), j + 1 < i3.val → hkey a.val[j] < hkey a.val[j + 1] := by
        intro j hj1 hj2
        rcases Nat.lt_or_ge (j + 1) i.val with h | h
        · exact hpre j hj1 h
        · have : j = i2.val := by scalar_tac
          subst this; rw [hxy, ← hx]; exact hlt.mp rfl
      step
      all_goals first | exact hpre' | scalar_tac | exact ‹_›
    | eq =>
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok, Bool.false_eq_true, ↓reduceIte]
      rw [WP.spec_ok]
      simp only [Bool.false_eq_true, false_iff, not_forall]
      refine ⟨i2.val, hj, ?_⟩
      rw [hxy, ← hx, heq.mp rfl]; exact lt_irrefl _
    | gt =>
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok, Bool.false_eq_true, ↓reduceIte]
      rw [WP.spec_ok]
      simp only [Bool.false_eq_true, false_iff, not_forall]
      refine ⟨i2.val, hj, ?_⟩
      rw [hxy, ← hx]; exact not_lt.mpr (hgt.mp rfl).le
  · rw [WP.spec_ok]
    simp only [true_iff]
    intro j hj; exact hpre j hj (by scalar_tac)
termination_by a.length + 1 - i.val
decreasing_by all_goals scalar_decr_tac

/-- `hashes_strictly_sorted` checks exactly the precondition the binary search needs. -/
theorem order.hashes_strictly_sorted_spec (a : Slice Hash) :
    order.hashes_strictly_sorted a ⦃ b => b = true ↔ HSorted a.val ⦄ := by
  unfold order.hashes_strictly_sorted
  step as ⟨ b, hb ⟩ <;> try (intro j hj h; omega)
  rw [hb, HSorted, ← SortedBy, sortedBy_iff_adj]

@[step]
theorem index.ids_canonical_loop_spec (a : Slice index.VersionId) (i : Usize) (h1 : 1 ≤ i.val)
    (hi : i.val ≤ a.length + 1)
    (hpre : ∀ j (h : j + 1 < a.val.length), j + 1 < i.val → idkey a.val[j] < idkey a.val[j + 1]) :
    index.ids_canonical_loop a i ⦃ b =>
      b = true ↔ ∀ j (h : j + 1 < a.val.length), idkey a.val[j] < idkey a.val[j + 1] ⦄ := by
  unfold index.ids_canonical_loop
  simp only []
  split
  · step as ⟨ i2, hi2 ⟩
    step as ⟨ x, hx ⟩
    step as ⟨ y, hy ⟩
    step as ⟨ o, hlt, heq, hgt ⟩
    have hj : i2.val + 1 < a.length := by scalar_tac
    have hxy : a.val[i2.val + 1] = y := by rw [hy]; congr 1; scalar_tac
    cases o with
    | lt =>
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok, ↓reduceIte]
      step as ⟨ i3, hi3 ⟩
      have hpre' : ∀ j (h : j + 1 < a.val.length), j + 1 < i3.val → idkey a.val[j] < idkey a.val[j + 1] := by
        intro j hj1 hj2
        rcases Nat.lt_or_ge (j + 1) i.val with h | h
        · exact hpre j hj1 h
        · have : j = i2.val := by scalar_tac
          subst this; rw [hxy, ← hx]; exact hlt.mp rfl
      step
      all_goals first | exact hpre' | scalar_tac | exact ‹_›
    | eq =>
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok, Bool.false_eq_true, ↓reduceIte]
      rw [WP.spec_ok]
      simp only [Bool.false_eq_true, false_iff, not_forall]
      refine ⟨i2.val, hj, ?_⟩
      rw [hxy, ← hx, heq.mp rfl]; exact lt_irrefl _
    | gt =>
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok, Bool.false_eq_true, ↓reduceIte]
      rw [WP.spec_ok]
      simp only [Bool.false_eq_true, false_iff, not_forall]
      refine ⟨i2.val, hj, ?_⟩
      rw [hxy, ← hx]; exact not_lt.mpr (hgt.mp rfl).le
  · rw [WP.spec_ok]
    simp only [true_iff]
    intro j hj; exact hpre j hj (by scalar_tac)
termination_by a.length + 1 - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem index.versions_canonical_loop_spec (a : Slice index.Version) (i : Usize) (h1 : 1 ≤ i.val)
    (hi : i.val ≤ a.length + 1)
    (hpre : ∀ j (h : j + 1 < a.val.length), j + 1 < i.val → vkey a.val[j] < vkey a.val[j + 1]) :
    index.versions_canonical_loop a i ⦃ b =>
      b = true ↔ ∀ j (h : j + 1 < a.val.length), vkey a.val[j] < vkey a.val[j + 1] ⦄ := by
  unfold index.versions_canonical_loop
  simp only []
  split
  · step as ⟨ i2, hi2 ⟩
    step as ⟨ x, hx ⟩
    step as ⟨ y, hy ⟩
    step as ⟨ o, hcmp ⟩
    obtain ⟨hlt, heq, hgt⟩ := hcmp
    have hj : i2.val + 1 < a.length := by scalar_tac
    have hxy : a.val[i2.val + 1] = y := by rw [hy]; congr 1; scalar_tac
    cases o with
    | lt =>
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok, ↓reduceIte]
      step as ⟨ i3, hi3 ⟩
      have hpre' : ∀ j (h : j + 1 < a.val.length), j + 1 < i3.val → vkey a.val[j] < vkey a.val[j + 1] := by
        intro j hj1 hj2
        rcases Nat.lt_or_ge (j + 1) i.val with h | h
        · exact hpre j hj1 h
        · have : j = i2.val := by scalar_tac
          subst this; rw [hxy, ← hx]; exact hlt.mp rfl
      step
      all_goals first | exact hpre' | scalar_tac | exact ‹_›
    | eq =>
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok, Bool.false_eq_true, ↓reduceIte]
      rw [WP.spec_ok]
      simp only [Bool.false_eq_true, false_iff, not_forall]
      refine ⟨i2.val, hj, ?_⟩
      rw [hxy, ← hx, heq.mp rfl]; exact lt_irrefl _
    | gt =>
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok, Bool.false_eq_true, ↓reduceIte]
      rw [WP.spec_ok]
      simp only [Bool.false_eq_true, false_iff, not_forall]
      refine ⟨i2.val, hj, ?_⟩
      rw [hxy, ← hx]; exact not_lt.mpr (hgt.mp rfl).le
  · rw [WP.spec_ok]
    simp only [true_iff]
    intro j hj; exact hpre j hj (by scalar_tac)
termination_by a.length + 1 - i.val
decreasing_by all_goals scalar_decr_tac


theorem index.ids_canonical_spec (a : Slice index.VersionId) :
    index.ids_canonical a ⦃ b => b = true ↔ SortedBy idkey a.val ⦄ := by
  unfold index.ids_canonical
  step as ⟨ b, hb ⟩ <;> try (intro j hj h; omega)
  rw [hb, sortedBy_iff_adj]

theorem index.versions_canonical_spec (a : Slice index.Version) :
    index.versions_canonical a ⦃ b => b = true ↔ SortedBy vkey a.val ⦄ := by
  unfold index.versions_canonical
  step as ⟨ b, hb ⟩ <;> try (intro j hj h; omega)
  rw [hb, sortedBy_iff_adj]

/-- `canonical` checks exactly `Canonical`, the hypothesis of the merge theorems. -/
theorem index.canonical_spec (idx : index.Index) :
    index.canonical idx ⦃ b => b = true ↔ Canonical idx ⦄ := by
  unfold index.canonical
  step with index.versions_canonical_spec _ as ⟨ b, hb ⟩
  simp only [Vec.deref_val] at hb
  split
  · step with index.ids_canonical_spec _ as ⟨ c, hc ⟩
    simp only [Vec.deref_val] at hc
    rw [hc]; exact ⟨fun h => ⟨hb.mp ‹_›, h⟩, fun h => h.2⟩
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
    exact fun h => ‹¬b = true› (hb.mpr h.1)

/-- `same_bool` is equality of booleans. -/
theorem order.same_bool_spec (a b : Bool) : order.same_bool a b ⦃ r => r = (a == b) ⦄ := by
  unfold order.same_bool; cases a <;> cases b <;> simp

/-- `current`: readers use the new ratio exactly when every new piece is written. -/
theorem ratio.current_spec (m : ratio.Migration) :
    ratio.current m ⦃ r => r = (if m.new_have.val.count true = m.new_have.length
      then (m.new_k, m.new_m) else (m.old_k, m.old_m)) ⦄ := by
  unfold ratio.current
  step as ⟨ b, hb ⟩
  split
  · rw [WP.spec_ok, if_pos (hb.mp ‹_›)]
  · rw [WP.spec_ok, if_neg (fun h => ‹¬b = true› (hb.mpr h))]

@[step]
theorem repair.tasks_for_loop_spec (plan : repair.Plan) (place : U64)
    (out : alloc.vec.Vec repair.Task) (i : Usize) (hi : i.val ≤ plan.tasks.length)
    (hout : out.val = (plan.tasks.val.take i.val).filter (fun t => t.repairer == place)) :
    repair.tasks_for_loop plan place out i ⦃ r =>
      r.val = plan.tasks.val.filter (fun t => t.repairer == place) ⦄ := by
  unfold repair.tasks_for_loop
  simp only []
  have hol : out.length ≤ i.val := by
    simp only [alloc.vec.Vec.length, hout]; exact (List.length_filter_le _ _).trans (by simp)
  split
  · step as ⟨ t, ht ⟩
    have htake : plan.tasks.val.take (i.val + 1) = plan.tasks.val.take i.val ++ [t] := by
      rw [ht]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    split
    · rename_i heq
      step as ⟨ o1, ho1 ⟩
      step as ⟨ i2, hi2 ⟩
      step
      all_goals first | exact ‹_› | scalar_tac |
        (rw [hi2, htake, List.filter_append, ho1, hout]; simp [heq])
    · rename_i hne
      step as ⟨ i2, hi2 ⟩
      step
      all_goals first | exact ‹_› |
        (rw [hi2, htake, List.filter_append, hout]; simp [hne])
  · rw [WP.spec_ok]
    have : plan.tasks.val.take i.val = plan.tasks.val := by simp; scalar_tac
    rw [hout, this]
termination_by plan.tasks.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `tasks_for` gives a box exactly the tasks the plan assigns to it, in plan order. -/
theorem repair.tasks_for_spec (plan : repair.Plan) (place : U64) :
    repair.tasks_for plan place ⦃ r =>
      r.val = plan.tasks.val.filter (fun t => t.repairer == place) ⦄ := by
  unfold repair.tasks_for
  step*
  simp

end StorageCore
