import Core
import Aeneas
open Aeneas Aeneas.Std Result
namespace StorageCore
@[step] theorem retention.minimum_spec :
    retention.MINIMUM_SECONDS ⦃ n => n.val = 7776000 ⦄ := by
  unfold retention.MINIMUM_SECONDS
  step*
@[step] theorem retention.advance_policy_spec (established verified : Bool) :
    retention.advance_policy established verified ⦃ r => r = (established || verified) ⦄ := by
  cases established <;> simp [retention.advance_policy]
@[step] theorem retention.admit_spec (established verified : Bool) :
    retention.admit established verified ⦃ r => r = (!established || verified) ⦄ := by
  cases established <;> simp [retention.admit]
@[step] theorem retention.elapsed_spec (start now : U64) :
    retention.elapsed start now ⦃ r => r = true ↔ start.val + 7776000 ≤ now.val ⦄ := by
  unfold retention.elapsed
  split
  · step*
  · step*
/-- Every independent barrier is mandatory, in addition to ninety elapsed days. -/
@[step] theorem retention.reclaim_spec (live pinned retired valid : Bool) (start now : U64) :
    retention.reclaim live pinned retired valid start now ⦃ r =>
      r = true ↔ live = false ∧ pinned = false ∧ retired = true ∧ valid = true ∧
        start.val + 7776000 ≤ now.val ⦄ := by
  cases live <;> cases pinned <;> cases retired <;> cases valid <;>
    simp [retention.reclaim]
  step*
/-- Conservative authenticated bounds preserve the minimum retention interval.
The signed-time verifier must establish the two bounding inequalities. -/
theorem retention.bounds_preserve_minimum (retired current lower upper : Nat)
    (retired_bound : retired ≤ upper) (current_bound : lower ≤ current)
    (elapsed : upper + 7776000 ≤ lower) : retired + 7776000 ≤ current := by
  omega
end StorageCore
