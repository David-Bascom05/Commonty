import CoreProofs.Durable
open Aeneas Aeneas.Std Result

namespace StorageCore

deriving instance DecidableEq for durable.Holder

/-- The repairer rule: with live holders sorted by place, piece `p` goes to holder
`p mod (number of live holders)`; none when no holder is alive. -/
@[step]
theorem repair.repairer_spec (alive : Slice U64) (piece : U64) :
    repair.repairer alive piece ⦃ r =>
      match r with
      | none => alive.length = 0
      | some b => ∃ h : piece.val % alive.length < alive.length,
          b = alive.val[piece.val % alive.length] ⦄ := by
  unfold repair.repairer
  step as ⟨ b, hb ⟩
  split
  · rename_i hbt; simp only [hbt, eq_iff_iff, true_iff] at hb; simp [hb]
  · rename_i hbf
    have hlen : 0 < alive.length := by
      have : ¬ alive.length = 0 := fun h => hbf (by simp [hb, h])
      omega
    have hmax : alive.length ≤ U64.max := by
      have := alive.property; have := Usize.bounds_eq; scalar_tac
    step as ⟨ i1, hi1 ⟩
    have hi1v : i1.val = alive.length := by
      rw [hi1, UScalar.cast_val_mod_pow_of_inBounds_eq] <;> simp <;> scalar_tac
    step as ⟨ i2, hi2 ⟩
    step as ⟨ i3, hi3 ⟩
    have hmod : piece.val % alive.length < alive.length := Nat.mod_lt _ hlen
    have hi3v : i3.val = piece.val % alive.length := by
      have := alive.property
      rw [hi3, UScalar.cast_val_mod_pow_of_inBounds_eq] <;> rw [hi2, hi1v]
      have := Usize.bounds_eq
      scalar_tac
    step as ⟨ i4, hi4 ⟩
    exact ⟨hmod, by rw [hi4]; simp [hi3v]⟩

@[step]
theorem durable.Holder.eq_spec (a b : durable.Holder) :
    durable.Holder.Insts.CoreCmpPartialEqHolder.eq a b ⦃ r => r ↔ a = b ⦄ := by
  unfold durable.Holder.Insts.CoreCmpPartialEqHolder.eq
  obtain ⟨p1, q1, g1⟩ := a; obtain ⟨p2, q2, g2⟩ := b
  split <;> (try split) <;> simp_all

@[step]
theorem repair.apply_task_loop_spec (holders : Slice durable.Holder)
    (out : alloc.vec.Vec durable.Holder) (i : Usize) (hi : i.val ≤ holders.length)
    (hcap : out.length + (holders.length - i.val) ≤ Usize.max) :
    repair.apply_task_loop holders out i ⦃ r => r.val = out.val ++ holders.val.drop i.val ⦄ := by
  unfold repair.apply_task_loop
  simp only []
  split
  · step as ⟨ h, hh ⟩
    have hd : holders.val.drop i.val = h :: holders.val.drop (i.val + 1) := by
      rw [hh]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ out1, hout1 ⟩
    step as ⟨ i2, hi2 ⟩
    step as ⟨ r, hr ⟩
    · simp [alloc.vec.Vec.length, hout1] at *; scalar_tac
    · rw [hr, hout1, hd, hi2]; simp
  · have : holders.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by holders.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- A rebuilt piece written: the sibling list gains exactly the new holder. -/
@[step]
theorem repair.apply_task_spec (holders : Slice durable.Holder) (task : repair.Task)
    (hcap : holders.length < Usize.max) :
    repair.apply_task holders task ⦃ out =>
      out.val = holders.val ++ [{ piece := task.piece, place := task.target, gen := task.gen }] ⦄ := by
  unfold repair.apply_task
  step as ⟨ out, hout ⟩
  step as ⟨ r, hr ⟩
  rw [hr, hout]; simp

@[step]
theorem repair.apply_remove_loop_spec (holders : Slice durable.Holder) (gone : durable.Holder)
    (out : alloc.vec.Vec durable.Holder) (i : Usize) (hi : i.val ≤ holders.length)
    (hout : out.length ≤ i.val) :
    repair.apply_remove_loop holders gone out i ⦃ r =>
      r.val = out.val ++ (holders.val.drop i.val).filter (fun h => decide (h ≠ gone)) ⦄ := by
  unfold repair.apply_remove_loop
  simp only []
  split
  · step as ⟨ h, hh ⟩
    have hd : holders.val.drop i.val = h :: holders.val.drop (i.val + 1) := by
      rw [hh]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ b, hb ⟩
    · exact durable.Holder.eq_spec h gone
    split
    · rename_i hbt
      have hne : h ≠ gone := hb.mp hbt
      step as ⟨ out1, hout1 ⟩
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      · simp [alloc.vec.Vec.length, hout1] at *; scalar_tac
      · rw [hr, hout1, hd, hi2]; simp [hne]
    · rename_i hbf
      have heq : h = gone := by by_contra hc; exact hbf (hb.mpr hc)
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi2]; simp [heq]
  · have : holders.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by holders.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- A duplicate removed: the sibling list loses exactly that holder. -/
@[step]
theorem repair.apply_remove_spec (holders : Slice durable.Holder) (gone : durable.Holder) :
    repair.apply_remove holders gone ⦃ r => r.val = holders.val.filter (fun h => decide (h ≠ gone)) ⦄ := by
  unfold repair.apply_remove
  step*
  simp_all

/-- Property 2 at the code level, rebuild step: writing a rebuilt piece never lowers the number
of surviving pieces, so never lowers `spare` and never turns `rebuildable` false. -/
theorem repair.apply_task_never_worse (holders : Slice durable.Holder) (task : repair.Task)
    (hcap : holders.length < Usize.max) (n : ℕ) (failed : List U64) :
    repair.apply_task holders task ⦃ out =>
      (survSet holders.val n failed).card ≤ (survSet out.val n failed).card ⦄ := by
  apply WP.spec_mono (repair.apply_task_spec holders task hcap)
  intro out hout
  rw [hout, survSet_append]
  exact Finset.card_le_card Finset.subset_union_left

/-- Property 2 at the code level, cleanup step: removing a holder whose piece another holder
outside `failed` still has never lowers the surviving count. -/
theorem repair.apply_remove_never_worse (holders : Slice durable.Holder) (gone : durable.Holder)
    (n : ℕ) (failed : List U64)
    (hkept : ∃ h ∈ holders.val, h ≠ gone ∧ h.piece = gone.piece ∧ h.place ∉ failed) :
    repair.apply_remove holders gone ⦃ out =>
      (survSet holders.val n failed).card ≤ (survSet out.val n failed).card ⦄ := by
  apply WP.spec_mono (repair.apply_remove_spec holders gone)
  intro out hout
  apply Finset.card_le_card
  intro x hx
  rw [hout]
  simp only [survSet, List.mem_toFinset, List.mem_map, List.mem_filter, Bool.and_eq_true,
    decide_eq_true_eq] at hx ⊢
  obtain ⟨h, ⟨hmem, hlt, hnf⟩, rfl⟩ := hx
  by_cases hg : h = gone
  · obtain ⟨h', hm', hne', hp', hnf'⟩ := hkept
    refine ⟨h', ⟨⟨hm', by simpa using hne'⟩, by rw [hp', ← hg]; exact hlt, hnf'⟩, by rw [hp', hg]⟩
  · exact ⟨h, ⟨⟨hmem, by simpa using hg⟩, hlt, hnf⟩, rfl⟩

end StorageCore
