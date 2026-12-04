import Aeneas
import Example.Example
open Aeneas Aeneas.Std Result

namespace VerifyExample

/-- How many elements of `l` are at least `k`. -/
def countGe (k : Nat) (l : List U64) : Nat := (l.filter (fun x => decide (k ≤ x.val))).length

theorem countGe_le (k : Nat) (l : List U64) : countGe k l ≤ l.length := by
  unfold countGe; exact List.length_filter_le _ _

@[step]
theorem count_at_least_loop_spec (xs : Slice U64) (k : U64) (n i : Usize)
    (hi : i.val ≤ xs.length) (hn : n.val ≤ i.val) :
    count_at_least_loop xs k n i ⦃ r =>
      r.val = n.val + countGe k.val (xs.val.drop i.val) ⦄ := by
  unfold count_at_least_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have hd : xs.val.drop i.val = x :: xs.val.drop (i.val + 1) := by
      rw [hx]; exact List.drop_eq_getElem_cons (by scalar_tac)
    split
    · step as ⟨ n1, hn1 ⟩
      step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd]
      have : k.val ≤ x.val := by scalar_tac
      simp [countGe, this, hn1, hi3]
      omega
    · step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd]
      have : ¬ k.val ≤ x.val := by scalar_tac
      simp [countGe, this, hi3]
  · have : xs.length - i.val = 0 := by scalar_tac
    simp_all [countGe]
termination_by xs.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- The extracted `count_at_least` returns exactly the number of elements `≥ k`. -/
theorem count_at_least_spec (xs : Slice U64) (k : U64) :
    count_at_least xs k ⦃ r => r.val = countGe k.val xs.val ⦄ := by
  unfold count_at_least
  step*
  simp_all [countGe]

@[step]
theorem push_unique_loop_spec (v : alloc.vec.Vec U32) (x : U32) (i : Usize)
    (hlen : v.length < Usize.max) (hi : i.val ≤ v.length)
    (hnot : ∀ j, j < i.val → v.val[j]! ≠ x) :
    push_unique_loop v x i ⦃ r =>
      (x ∈ v.val → r = v) ∧ (x ∉ v.val → r.val = v.val ++ [x]) ⦄ := by
  unfold push_unique_loop
  simp only []
  split
  · step as ⟨ y, hy ⟩
    split
    · simp_all
    · step as ⟨ i3, hi3 ⟩
      step
      · intro j hj
        by_cases hji : j = i.val
        · subst hji
          have hl : i.val < v.val.length := by scalar_tac
          simp_all
        · exact hnot j (by scalar_tac)
      · simp_all
  · have hall : x ∉ v.val := by
      intro hm
      obtain ⟨j, hj, hjx⟩ := List.getElem_of_mem hm
      exact hnot j (by scalar_tac) (by simp_all)
    step*
termination_by v.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- The extracted `push_unique` leaves `v` alone when `x` is in it and appends `x` otherwise. -/
theorem push_unique_spec (v : alloc.vec.Vec U32) (x : U32) (hlen : v.length < Usize.max) :
    push_unique v x ⦃ r =>
      (x ∈ v.val → r = v) ∧ (x ∉ v.val → r.val = v.val ++ [x]) ⦄ := by
  unfold push_unique
  step*
  simp_all

end VerifyExample
