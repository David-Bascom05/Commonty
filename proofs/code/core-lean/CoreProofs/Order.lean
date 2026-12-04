import Aeneas
import Core.Funs
open Aeneas Aeneas.Std Result

namespace StorageCore

@[simp] theorem Vec.deref_val {T : Type} (v : alloc.vec.Vec T) :
    (alloc.vec.Vec.deref v).val = v.val := by
  simp [alloc.vec.Vec.deref]

@[step]
theorem order.contains_u64_loop_spec (list : Slice U64) (x : U64) (i : Usize)
    (hi : i.val ≤ list.length) :
    order.contains_u64_loop list x i ⦃ b => b = true ↔ x ∈ list.val.drop i.val ⦄ := by
  unfold order.contains_u64_loop
  simp only []
  split
  · step as ⟨ y, hy ⟩
    have hd : list.val.drop i.val = y :: list.val.drop (i.val + 1) := by
      rw [hy]; exact List.drop_eq_getElem_cons (by scalar_tac)
    split
    · rename_i hxy; rw [hd]; simp [hxy]
    · step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi3]
      simp_all [eq_comm]
  · have : list.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by list.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- `contains_u64` is list membership. -/
@[step]
theorem order.contains_u64_spec (list : Slice U64) (x : U64) :
    order.contains_u64 list x ⦃ b => b = true ↔ x ∈ list.val ⦄ := by
  unfold order.contains_u64
  step*
  simp_all

end StorageCore
