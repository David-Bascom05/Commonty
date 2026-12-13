-- Installed, reviewed obligation statements. Candidate theorem bodies may
-- change; they must still inhabit these precise types. This is runner policy,
-- not a candidate-provided audit list.
import CoreProofs.HomeLoss
import CoreProofs.Retention
open Aeneas Aeneas.Std Result
namespace RepositoryStorageObligations
open StorageCore
example : retention.MINIMUM_SECONDS ⦃ n => n.val = 7776000 ⦄ := retention.minimum_spec
example (established verified : Bool) :
    retention.advance_policy established verified ⦃ r => r = (established || verified) ⦄ :=
  retention.advance_policy_spec established verified
example (established verified : Bool) :
    retention.admit established verified ⦃ r => r = (!established || verified) ⦄ :=
  retention.admit_spec established verified
example (start now : U64) :
    retention.elapsed start now ⦃ r => r = true ↔ start.val + 7776000 ≤ now.val ⦄ :=
  retention.elapsed_spec start now
example (live pinned retired valid : Bool) (start now : U64) :
    retention.reclaim live pinned retired valid start now ⦃ r =>
      r = true ↔ live = false ∧ pinned = false ∧ retired = true ∧ valid = true ∧
        start.val + 7776000 ≤ now.val ⦄ :=
  retention.reclaim_spec live pinned retired valid start now
example (hs : Slice durable.Holder) (ps : Slice place.Place) (k m : U64)
    (hc : 2 * ps.length + hs.length ≤ Usize.max) :
    durable.survives_home_loss hs ps k m ⦃ r => r = true ↔
      ValidRatio k.val m.val ∧ ps.length ≠ 0 ∧ (ps.val.map (·.id)).Nodup ∧
      ∀ p ∈ ps.val, HomeSurvives hs.val ps.val k.val m.val
        (downIds ps.val ++ unknownIds hs.val ps.val) p.home ⦄ :=
  durable.survives_home_loss_spec hs ps k m hc
example (retired current lower upper : Nat) (h₁ : retired ≤ upper)
    (h₂ : lower ≤ current) (h₃ : upper + 7776000 ≤ lower) :
    retired + 7776000 ≤ current := retention.bounds_preserve_minimum retired current lower upper h₁ h₂ h₃
end RepositoryStorageObligations
set_option format.width 100000
#print axioms StorageCore.retention.minimum_spec
#print axioms StorageCore.retention.advance_policy_spec
#print axioms StorageCore.retention.admit_spec
#print axioms StorageCore.retention.elapsed_spec
#print axioms StorageCore.retention.reclaim_spec

#print axioms StorageCore.durable.survives_home_loss_spec
#print axioms StorageCore.retention.bounds_preserve_minimum
