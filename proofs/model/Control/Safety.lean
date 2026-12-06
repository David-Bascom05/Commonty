import Std
set_option autoImplicit false
set_option relaxedAutoImplicit false
namespace Control

/-- Honest scheduler ledger: held includes unacknowledged and uncertain plans.
    It is not a claim that an untrusted host obeys resource limits. -/
structure Ledger where
  capacity : Nat
  free : Nat
  held : Nat
  generation : Nat
  deriving DecidableEq

def Conserved (s : Ledger) : Prop := s.free + s.held = s.capacity

def reserve (s : Ledger) (amount : Nat) (eligible : Bool) : Ledger :=
  if eligible && decide (amount ≤ s.free) then
    { s with free := s.free - amount, held := s.held + amount, generation := s.generation + 1 }
  else s

/-- An authenticated stop/recipient revocation receipt is an IO precondition;
    time alone is not a release transition. The receipt cannot exceed held use. -/
def release (s : Ledger) (amount : Nat) (receipt : Bool) : Ledger :=
  if receipt && decide (amount ≤ s.held) then
    { s with free := s.free + amount, held := s.held - amount }
  else s

theorem reserve_conserved (s : Ledger) (amount : Nat) (eligible : Bool)
    (h : Conserved s) : Conserved (reserve s amount eligible) := by
  unfold reserve
  split
  · rename_i guard
    have le : amount ≤ s.free := by simpa using (Bool.and_eq_true_iff.mp guard).2
    unfold Conserved at *
    dsimp
    omega
  · exact h

theorem release_conserved (s : Ledger) (amount : Nat) (receipt : Bool)
    (h : Conserved s) : Conserved (release s amount receipt) := by
  unfold release
  split
  · rename_i guard
    have le : amount ≤ s.held := by simpa using (Bool.and_eq_true_iff.mp guard).2
    unfold Conserved at *
    dsimp
    omega
  · exact h

theorem no_receipt_no_release (s : Ledger) (amount : Nat) : release s amount false = s := by
  simp [release]

theorem no_eligibility_no_reservation (s : Ledger) (amount : Nat) : reserve s amount false = s := by
  simp [reserve]

inductive Event where
  | allocate (amount : Nat) (eligible : Bool)
  | acknowledgedStop (amount : Nat) (receipt : Bool)
  | outage

def step (s : Ledger) : Event → Ledger
  | .allocate n ok => reserve s n ok
  | .acknowledgedStop n ok => release s n ok
  | .outage => s

theorem step_conserved (s : Ledger) (e : Event) (h : Conserved s) : Conserved (step s e) := by
  cases e with
  | allocate n ok => exact reserve_conserved s n ok h
  | acknowledgedStop n ok => exact release_conserved s n ok h
  | outage => exact h

theorem execution_conserved (events : List Event) (s : Ledger) (h : Conserved s) :
    Conserved (events.foldl step s) := by
  induction events generalizing s with
  | nil => exact h
  | cons e events ih => exact ih (step s e) (step_conserved s e h)

theorem outage_preserves_work (s : Ledger) : step s .outage = s := rfl

/-- Recipient state, not box cooperation. The actual effect recipient must
    authenticate scope and persist fence+commit atomically with the effect. -/
structure Recipient where
  fence : Nat
  accepted : Option Nat
  deriving DecidableEq

def accept (s : Recipient) (generation result : Nat) (verified : Bool) : Recipient :=
  if s.accepted.isNone && decide (generation = s.fence) && verified then
    { s with accepted := some result }
  else s

def fence (s : Recipient) (next : Nat) : Recipient := { s with fence := max s.fence next }

theorem stale_cannot_commit (s : Recipient) (generation result : Nat) (verified : Bool)
    (h : generation ≠ s.fence) : accept s generation result verified = s := by
  simp [accept, h]

theorem accepted_never_changes (s : Recipient) (old generation result : Nat) (verified : Bool)
    (h : s.accepted = some old) : (accept s generation result verified).accepted = some old := by
  simp [accept, h]

theorem fence_never_decreases (s : Recipient) (next : Nat) : s.fence ≤ (fence s next).fence := by
  exact Nat.le_max_left _ _

theorem fence_preserves_committed_result (s : Recipient) (next : Nat) :
    (fence s next).accepted = s.accepted := rfl
end Control
