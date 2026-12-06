import Std

/-! A rollout resume acknowledges one identity's failure sequence. The durable
Fleet enrollment counter is consumed before cross-object reset calls and is
not stored in the Box object that `/forget` erases. Restarts retain that ledger.
This models the Worker decisions; storage durability, signatures and the
legacy alerts-admin authorization boundary are explicit IO assumptions. -/
namespace Fleet.RolloutIdentity

structure Failure where
  identity : Nat
  sequence : Nat
  deriving DecidableEq

/-- Legacy scalar acknowledgements migrate to none; new ones carry identity. -/
def acknowledged (ack : Option Failure) (failure : Failure) : Bool :=
  match ack with
  | none => false
  | some old => old.identity == failure.identity && failure.sequence ≤ old.sequence

structure State where
  epoch : Nat
  boxIdentity : Option Nat
  deriving DecidableEq

/-- Persist this transition before invoking any Box mutation. -/
def reserveEpoch (s : State) : State := { s with epoch := s.epoch + 1 }

def forget (s : State) : State := { s with boxIdentity := none }

def install (s : State) : State := { s with boxIdentity := some s.epoch }

def restart (s : State) : State := s

theorem identity_mismatch_refused (old failure : Failure)
    (different : old.identity ≠ failure.identity) :
    acknowledged (some old) failure = false := by
  simp [acknowledged, different]

theorem newer_failure_not_acknowledged (old failure : Failure)
    (newer : old.sequence < failure.sequence) :
    acknowledged (some old) failure = false := by
  simp [acknowledged, Nat.not_le.mpr newer]

theorem legacy_acknowledges_nothing (failure : Failure) :
    acknowledged none failure = false := rfl

theorem reserve_strict (s : State) : s.epoch < (reserveEpoch s).epoch := by
  simp [reserveEpoch]

theorem forgetting_retains_epoch (s : State) : (forget s).epoch = s.epoch := rfl

/-- Regardless of its sequence, a failure under a fresh enrollment cannot be
    covered by any acknowledgement from the previously allocated identities. -/
theorem fresh_identity_not_acknowledged (s : State) (old : Failure) (sequence : Nat)
    (allocated : old.identity ≤ s.epoch) :
    acknowledged (some old) { identity := (reserveEpoch s).epoch, sequence } = false := by
  apply identity_mismatch_refused
  simp only [reserveEpoch]
  omega

/-- Losing the Box or crashing before list publication does not roll back the
    separately persisted Fleet counter. Retrying consumes another identity. -/
theorem interrupted_reenrollment_not_acknowledged (s : State) (sequence oldSequence : Nat) :
    let first := reserveEpoch s
    let retry := reserveEpoch (restart (forget (install first)))
    acknowledged (some { identity := first.epoch, sequence := oldSequence })
      { identity := retry.epoch, sequence } = false := by
  apply identity_mismatch_refused
  simp [reserveEpoch, restart, forget, install]

/-- The caller also scopes this event ledger by release and box name. -/
def notify (sent : List Failure) (failure : Failure) : Bool := decide (failure ∉ sent)

theorem same_event_not_renotified (sent : List Failure) (failure : Failure) :
    notify (failure :: sent) failure = false := by simp [notify]

theorem fresh_identity_not_suppressed (sent : List Failure) (epoch sequence : Nat)
    (old : ∀ f ∈ sent, f.identity ≤ epoch) :
    notify sent { identity := epoch + 1, sequence } = true := by
  simp only [notify, decide_eq_true_eq]
  intro present
  have bound := old { identity := epoch + 1, sequence } present
  dsimp at bound
  omega

theorem fresh_sequence_not_suppressed (sent : List Failure) (identity sequence : Nat)
    (old : ∀ f ∈ sent, f.identity = identity → f.sequence < sequence) :
    notify sent { identity, sequence } = true := by
  simp only [notify, decide_eq_true_eq]
  intro present
  have bound := old { identity, sequence } present rfl
  dsimp at bound
  omega

/-- Identity publication is last: every failure-bearing intermediate state
still has the old identity, and cleanup precedes the new identity's visibility.
The JS adapter also clears active-failure and health before this publication. -/
structure BoxState where
  identity : Nat
  failure : Option Failure

def BoxState.coherent (s : BoxState) : Prop :=
  ∀ f, s.failure = some f → f.identity = s.identity

def resetPrefix (s : BoxState) (identity stage : Nat) : BoxState :=
  match stage with
  | 0 => s
  | 1 => { s with failure := none }
  | _ + 2 => { identity, failure := none }

theorem interrupted_reset_preserves_identity (s : BoxState) (identity stage : Nat)
    (initial : s.coherent) : (resetPrefix s identity stage).coherent := by
  cases stage with
  | zero => exact initial
  | succ stage =>
    cases stage <;> simp [resetPrefix, BoxState.coherent]
end Fleet.RolloutIdentity
