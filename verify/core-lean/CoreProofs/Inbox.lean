import CoreProofs.Order
open Aeneas Aeneas.Std Result

namespace StorageCore

/-- Saving while locked seals only at the account's current generation: the inbox key's
generation when the account the device holds is still there, and nothing (wait to be
unlocked) once the account moved, so an item is never sealed to a generation a revoke left. -/
theorem inbox.seal_gen_spec (ib account : U64) :
    inbox.seal_gen ib account ⦃ r =>
      (r = some account ↔ ib = account) ∧ (r = none ↔ ib ≠ account) ⦄ := by
  unfold inbox.seal_gen
  split <;> simp_all

/-- `seal_gen` never names a generation other than the account's. -/
theorem inbox.seal_gen_current (ib account : U64) :
    inbox.seal_gen ib account ⦃ r => ∀ g, r = some g → g = account ⦄ := by
  unfold inbox.seal_gen
  split <;> simp_all

/-- An item is taken in only with the keys of its own generation: true exactly when the device
holds that generation (its newest is at least the item's). -/
theorem inbox.takes_spec (held_newest item : U64) :
    inbox.takes held_newest item ⦃ b => b = true ↔ item.val ≤ held_newest.val ⦄ := by
  unfold inbox.takes
  simp only [WP.spec_ok, decide_eq_true_eq]
  scalar_tac

end StorageCore
