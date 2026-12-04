import CoreProofs.Place
open Aeneas Aeneas.Std Result

namespace StorageCore

def sumV (l : List U64) : ℕ := (l.map (·.val)).sum

theorem sumV_take_succ (l : List U64) (t : ℕ) (h : t < l.length) :
    sumV (l.take (t + 1)) = sumV (l.take t) + l[t].val := by
  rw [List.take_succ_eq_append_getElem h]; unfold sumV; rw [List.map_append, List.sum_append]; simp

@[step]
theorem place.survivable_loop_spec (s : Slice U64) (m lost : U64) (t : Usize)
    (ht : t.val ≤ s.length) (hl : lost.val = sumV (s.val.take t.val)) (hm : lost.val ≤ m.val) :
    place.survivable_loop s m lost t ⦃ r =>
      t.val ≤ r.val ∧ r.val ≤ s.length ∧ sumV (s.val.take r.val) ≤ m.val ∧
      (∀ h : r.val < s.length, m.val < sumV (s.val.take r.val) + s.val[r.val].val) ⦄ := by
  unfold place.survivable_loop
  simp only []
  split
  · have htl : t.val < s.val.length := by scalar_tac
    step as ⟨ x, hx ⟩
    split
    · step as ⟨ d, hd ⟩
      split
      · step as ⟨ l1, hl1 ⟩
        step as ⟨ t1, ht1 ⟩
        have hl' : l1.val = sumV (s.val.take t1.val) := by
          rw [ht1, sumV_take_succ _ _ htl, ← hl, ← hx, hl1]
        have hm' : l1.val ≤ m.val := by scalar_tac
        step as ⟨ r, h1, h2, h3, h4 ⟩
        exact ⟨by scalar_tac, h2, h3, h4⟩
      · rw [WP.spec_ok]
        refine ⟨le_refl _, by scalar_tac, by rw [← hl]; exact hm, fun _ => ?_⟩
        rw [← hl, ← hx]; scalar_tac
    · rw [WP.spec_ok]
      refine ⟨le_refl _, by scalar_tac, by rw [← hl]; exact hm, fun _ => ?_⟩
      rw [← hl, ← hx]; scalar_tac
  · rw [WP.spec_ok]
    refine ⟨le_refl _, ht, by rw [← hl]; exact hm, fun h => absurd h (by scalar_tac)⟩
termination_by s.length - t.val
decreasing_by all_goals scalar_decr_tac

/-- `survivable` is the largest `t` such that the `t` largest groups together hold at most `m`
pieces: losing any `t` groups (the worst case being the largest) loses at most `m` pieces, and
one more group could lose more. -/
theorem place.survivable_spec (s : Slice U64) (m : U64) :
    place.survivable s m ⦃ r =>
      r.val ≤ s.length ∧ sumV (s.val.take r.val) ≤ m.val ∧
      (∀ h : r.val < s.length, m.val < sumV (s.val.take r.val) + s.val[r.val].val) ⦄ := by
  unfold place.survivable
  step as ⟨ t, h1, h2, h3, h4 ⟩
  · simp [sumV]
  have hc : (UScalar.cast .U64 t).val = t.val := by
    have := s.property; have := Usize.bounds_eq
    rw [UScalar.cast_val_mod_pow_of_inBounds_eq] <;> scalar_tac
  simp only [hc]
  exact ⟨h2, h3, h4⟩

end StorageCore
