import AccountsProofs.Username
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace AccountsCore

abbrev Key := Array U8 32#usize

@[step]
theorem log.same_key_loop_spec (a b : Key) (i : Usize) (hi : i.val ≤ 32) :
    log.same_key_loop a b i ⦃ r => r = true ↔ a.val.drop i.val = b.val.drop i.val ⦄ := by
  unfold log.same_key_loop
  split
  · step as ⟨ x, hx ⟩
    step as ⟨ y, hy ⟩
    have hda : a.val.drop i.val = x :: a.val.drop (i.val + 1) := by
      rw [hx]; exact List.drop_eq_getElem_cons (by scalar_tac)
    have hdb : b.val.drop i.val = y :: b.val.drop (i.val + 1) := by
      rw [hy]; exact List.drop_eq_getElem_cons (by scalar_tac)
    split
    · rename_i hne
      rw [WP.spec_ok, hda, hdb]; simp only [Bool.false_eq_true, false_iff, List.cons.injEq]
      have hne' : x.val ≠ y.val := by simpa using hne
      exact fun h => hne' (by rw [h.1])
    · rename_i heq
      step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hda, hdb, hi3]
      have : x = y := (UScalar.eq_equiv x y).2 (by simpa using heq)
      simp [this]
  · have ha : a.val.drop i.val = [] := by simp; scalar_tac
    have hb : b.val.drop i.val = [] := by simp; scalar_tac
    simp [ha, hb]
termination_by 32 - i.val
decreasing_by all_goals scalar_decr_tac

/-- `same_key` is key equality. -/
@[step]
theorem log.same_key_spec (a b : Key) : log.same_key a b ⦃ r => r = true ↔ a = b ⦄ := by
  unfold log.same_key
  step as ⟨ r, hr ⟩
  rw [hr]; simp only [List.drop_zero]
  exact (Array.eq_iff a b).symm

end AccountsCore
