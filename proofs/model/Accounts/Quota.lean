import Accounts.Export

/-! Monthly issuance and one-shot refund accounting. Runtime arithmetic maps
 to accounts-core/quota.rs. Worker atomic persistence, token uniqueness,
 RFC9474 security and controller signature verification are external checked
 boundaries, not axioms or cryptographic claims made by these theorems.
 Controller hold tombstones are modeled separately in Control's ledger. -/
namespace Accounts.Quota

def maxU64 : Nat := Accounts.Export.maxU64
structure Mint where
  sequence : Nat
  issued : Nat
  deriving DecidableEq

def mint (old : Mint) (sequence count : Nat) : Option Mint :=
  if 0 < count ∧ count ≤ 32 ∧ old.sequence < maxU64 ∧ sequence = old.sequence + 1 ∧
      old.issued + count ≤ maxU64 ∧ old.issued + count ≤ 1000 then
    some ⟨sequence, old.issued + count⟩ else none

theorem mint_bound (old next : Mint) (sequence count : Nat)
    (accepted : mint old sequence count = some next) : next.issued ≤ 1000 := by
  simp only [mint] at accepted
  split at accepted
  · rename_i h
    cases Option.some.inj accepted
    exact h.2.2.2.2.2
  · cases accepted

theorem mint_exact_increment (old next : Mint) (sequence count : Nat)
    (accepted : mint old sequence count = some next) :
    next.sequence = old.sequence + 1 ∧ next.issued = old.issued + count := by
  simp only [mint] at accepted
  split at accepted
  · rename_i h
    cases Option.some.inj accepted
    exact ⟨h.2.2.2.1, rfl⟩
  · cases accepted

theorem mint_strictly_spends (old next : Mint) (sequence count : Nat)
    (accepted : mint old sequence count = some next) : old.issued < next.issued := by
  simp only [mint] at accepted
  split at accepted
  · rename_i h
    cases Option.some.inj accepted
    exact Nat.lt_add_of_pos_right h.1
  · cases accepted

theorem stale_sequence_refused (old : Mint) (sequence count : Nat)
    (stale : sequence ≤ old.sequence) : mint old sequence count = none := by
  have different : sequence ≠ old.sequence + 1 := by omega
  simp [mint, different]

theorem exhausted_refused (old : Mint) (sequence count : Nat)
    (full : 1000 ≤ old.issued) : mint old sequence count = none := by
  simp only [mint]
  split
  · rename_i h
    exfalso
    omega
  · rfl

theorem sequence_overflow_refused (old : Mint) (sequence count : Nat)
    (overflow : maxU64 ≤ old.sequence) : mint old sequence count = none := by
  simp [mint, Nat.not_lt.mpr overflow]

def refund (reserved charged : Nat) (finalized : Bool) : Option Nat :=
  if finalized then none else
  if 0 < reserved ∧ reserved ≤ 10080 ∧ charged ≤ reserved then some (reserved - charged) else none

theorem finalized_refuses_second_refund (reserved charged : Nat) :
    refund reserved charged true = none := rfl

theorem refund_conserves (reserved charged returned : Nat)
    (accepted : refund reserved charged false = some returned) : charged + returned = reserved := by
  simp only [refund, Bool.false_eq_true, ↓reduceIte] at accepted
  split at accepted <;> simp_all; omega

theorem refund_bounded (reserved charged returned : Nat)
    (accepted : refund reserved charged false = some returned) : returned ≤ reserved ∧ reserved ≤ 10080 := by
  simp only [refund, Bool.false_eq_true, ↓reduceIte] at accepted
  split at accepted <;> simp_all; omega

theorem overcharge_refused (reserved charged : Nat) (tooMuch : reserved < charged) :
    refund reserved charged false = none := by simp [refund, Nat.not_le.mpr tooMuch]

/-- A persisted refund batch debits a single finalized hold's remaining credit;
    its exact retry returns the saved response without running this transition. -/
def batch (remaining oldSequence sequence count : Nat) : Option (Nat × Nat) :=
  if oldSequence < maxU64 ∧ sequence = oldSequence + 1 ∧ 0 < count ∧ count ≤ 32 ∧ count ≤ remaining then
    some (remaining - count, sequence) else none

theorem refund_batch_conserves (remaining oldSequence sequence count next nextSequence : Nat)
    (accepted : batch remaining oldSequence sequence count = some (next, nextSequence)) :
    next + count = remaining ∧ nextSequence = oldSequence + 1 := by
  simp only [batch] at accepted
  split at accepted <;> simp_all; omega

theorem refund_batch_replay_refused (remaining sequence count : Nat) :
    batch remaining sequence sequence count = none := by
  simp [batch]

def currentPeriod (current offered : Nat) : Bool := current == offered

theorem expired_period_refused (current offered : Nat) (old : offered < current) :
    currentPeriod current offered = false := by
  simp [currentPeriod, Nat.ne_of_gt old]

end Accounts.Quota
