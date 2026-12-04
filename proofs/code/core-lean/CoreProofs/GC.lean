import CoreProofs.Hash
open Aeneas Aeneas.Std Result

namespace StorageCore

/-- What cleanup may delete: stored, and neither referenced nor pinned. -/
def deletableL (stored referenced pinned : List Hash) : List Hash :=
  stored.filter (fun x => decide (x ∉ referenced) && decide (x ∉ pinned))

@[step]
theorem gc.deletable_loop_spec (stored referenced pinned : Slice Hash)
    (out : alloc.vec.Vec Hash) (i : Usize)
    (hr : HSorted referenced.val) (hp : HSorted pinned.val)
    (hi : i.val ≤ stored.length) (hout : out.val = deletableL (stored.val.take i.val) referenced.val pinned.val) :
    gc.deletable_loop stored referenced pinned out i ⦃ r =>
      r.val = deletableL stored.val referenced.val pinned.val ⦄ := by
  unfold gc.deletable_loop
  simp only []
  have hlen : out.val.length ≤ i.val := by
    rw [hout, deletableL]
    exact (List.length_filter_le _ _).trans (by simp)
  split
  · step as ⟨ a, ha ⟩
    have htake : stored.val.take (i.val + 1) = stored.val.take i.val ++ [a] := by
      rw [ha]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hstep : deletableL (stored.val.take (i.val + 1)) referenced.val pinned.val =
        out.val ++ (if a ∉ referenced.val ∧ a ∉ pinned.val then [a] else []) := by
      rw [htake, deletableL, List.filter_append, ← deletableL, ← hout]
      by_cases c1 : a ∈ referenced.val <;> by_cases c2 : a ∈ pinned.val <;> simp [c1, c2]
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      step as ⟨ i2, hi2 ⟩
      step; assumption
    · rename_i hbf
      have hnr : a ∉ referenced.val := fun h => hbf (hb.mpr h)
      step as ⟨ b1, hb1 ⟩
      split
      · rename_i hb1t
        step as ⟨ i2, hi2 ⟩
        step; assumption
      · rename_i hb1f
        have hnp : a ∉ pinned.val := fun h => hb1f (hb1.mpr h)
        step as ⟨ out1, hout1 ⟩
        step as ⟨ i2, hi2 ⟩
        step; assumption
  · have : stored.val.take i.val = stored.val := by simp; scalar_tac
    simp_all
termination_by stored.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- `deletable` returns exactly the stored ids that are neither referenced nor pinned, in
stored order, when both lists are strictly sorted as the callers promise. -/
@[step]
theorem gc.deletable_spec (stored referenced pinned : Slice Hash)
    (hr : HSorted referenced.val) (hp : HSorted pinned.val) :
    gc.deletable stored referenced pinned ⦃ r =>
      r.val = deletableL stored.val referenced.val pinned.val ⦄ := by
  unfold gc.deletable
  step*
  simp [deletableL]

/-- Property 5 at the code level: cleanup never selects a referenced or pinned chunk. -/
theorem gc.deletable_safe (stored referenced pinned : Slice Hash)
    (hr : HSorted referenced.val) (hp : HSorted pinned.val) :
    gc.deletable stored referenced pinned ⦃ r =>
      ∀ x ∈ r.val, x ∈ stored.val ∧ x ∉ referenced.val ∧ x ∉ pinned.val ⦄ := by
  apply WP.spec_mono (gc.deletable_spec stored referenced pinned hr hp)
  intro r hr x hx
  rw [hr, deletableL, List.mem_filter] at hx
  simp_all

end StorageCore
