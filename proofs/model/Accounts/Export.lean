import Mathlib

/-!
Operation-aware sanctions and box lifecycle. Runtime mapping:
`accounts-core/src/policy.rs`, `accounts-core/src/admission.rs`; the users
Worker orders the policy transitions with client signatures, and the control
Worker the box lifecycle. Natural-number arithmetic here is bounded explicitly
to Rust's u64 domain; the extracted-Rust correspondence is a separate code proof.
These theorems do not assume a trusted host.
-/
namespace Accounts.Export

def maxU64 : Nat := 2 ^ 64 - 1
def duration : Nat := 30 * 24 * 60 * 60

inductive Purpose where
  | read | write | credentials | repair | job | manage | participate
  deriving DecidableEq
inductive Status where
  | active
  | export (since deadline : Nat)
  | purged (since deadline : Nat)
  deriving DecidableEq
structure Policy where
  revision : Nat
  status : Status
  deriving DecidableEq
inductive Change where
  | ban (time : Nat)
  | extend (deadline : Nat)
  | purge (time : Nat)
  deriving DecidableEq

def allows (status : Status) (purpose : Purpose) (now : Nat) : Bool :=
  match status with
  | .active => true
  | .export _ deadline => match purpose with
    | .credentials => true
    | .read | .repair => decide (now < deadline)
    | _ => false
  | .purged _ _ => purpose == .credentials

def advance (old : Policy) (seq : Nat) (change : Change) (admin : Bool) : Option Policy := do
  if !admin || old.revision ≥ maxU64 || seq != old.revision + 1 then none else
  let status ← match old.status, change with
    | .active, .ban time => if time + duration ≤ maxU64 then some (.export time (time + duration)) else none
    | .export since deadline, .extend later => if deadline < later ∧ later ≤ maxU64 then some (.export since later) else none
    | .export since deadline, .purge time => if deadline ≤ time ∧ time ≤ maxU64 then some (.purged since deadline) else none
    | _, _ => none
  some ⟨seq, status⟩

theorem banned_upload_denied (since deadline now : Nat) :
    allows (.export since deadline) .write now = false := rfl
theorem banned_jobs_denied (since deadline now : Nat) :
    allows (.export since deadline) .job now = false := rfl
theorem banned_participation_denied (since deadline now : Nat) :
    allows (.export since deadline) .participate now = false := rfl
theorem export_read_until_deadline (since deadline now : Nat) :
    allows (.export since deadline) .read now = true ↔ now < deadline := by simp [allows]
theorem export_repair_until_deadline (since deadline now : Nat) :
    allows (.export since deadline) .repair now = true ↔ now < deadline := by simp [allows]
theorem credential_maintenance_preserved (since deadline now : Nat) :
    allows (.export since deadline) .credentials now = true := rfl

theorem non_admin_refused (old : Policy) (seq : Nat) (change : Change) :
    advance old seq change false = none := by simp [advance]

theorem stale_revision_refused (old : Policy) (seq : Nat) (change : Change) (admin : Bool)
    (h : seq ≤ old.revision) : advance old seq change admin = none := by
  have ne : seq ≠ old.revision + 1 := by omega
  simp [advance, ne]

theorem ban_deadline_exact (rev time : Nat) (hr : rev < maxU64) (ht : time + duration ≤ maxU64) :
    advance ⟨rev, .active⟩ (rev + 1) (.ban time) true = some ⟨rev + 1, .export time (time + duration)⟩ := by
  simp [advance, Nat.not_le.mpr hr, ht]

theorem extension_preserves_ban (rev since deadline later : Nat)
    (hr : rev < maxU64) (hl : deadline < later) (ht : later ≤ maxU64) :
    advance ⟨rev, .export since deadline⟩ (rev + 1) (.extend later) true = some ⟨rev + 1, .export since later⟩ := by
  simp [advance, Nat.not_le.mpr hr, hl, ht]

theorem purge_before_deadline_refused (rev since deadline time seq : Nat) (admin : Bool)
    (h : time < deadline) : advance ⟨rev, .export since deadline⟩ seq (.purge time) admin = none := by
  simp [advance, Nat.not_le.mpr h]

theorem extension_invalidates_old_purge (rev since later time : Nat) (admin : Bool) :
    advance ⟨rev + 1, .export since later⟩ (rev + 1) (.purge time) admin = none := by
  apply stale_revision_refused
  exact Nat.le_refl _

theorem terminal_purge_refuses_extension (rev since deadline later seq : Nat) (admin : Bool) :
    advance ⟨rev, .purged since deadline⟩ seq (.extend later) admin = none := by simp [advance]

theorem terminal_purge_refuses_every_change (rev since deadline seq : Nat) (change : Change) (admin : Bool) :
    advance ⟨rev, .purged since deadline⟩ seq change admin = none := by cases change <;> simp [advance]

theorem purged_data_never_read (since deadline now : Nat) :
    allows (.purged since deadline) .read now = false := rfl

inductive Lifecycle where | active | paused | retired | revoked
  deriving DecidableEq
inductive OwnerChange where | pause | retire | resume
  deriving DecidableEq
def transition (old : Lifecycle) (change : OwnerChange) (owner : Bool) : Option Lifecycle :=
  if !owner then none else match old, change with
  | .active, .pause => some .paused
  | .active, .retire | .paused, .retire => some .retired
  | .paused, .resume => some .active
  | _, _ => none
def participating (state : Lifecycle) : Bool := state == .active

theorem owner_absent_refused (old : Lifecycle) (change : OwnerChange) :
    transition old change false = none := by simp [transition]
theorem pause_immediately_unavailable :
    (transition .active .pause true).map participating = some false := rfl
theorem retire_immediately_unavailable :
    (transition .active .retire true).map participating = some false := rfl
theorem retired_never_resumes (change : OwnerChange) (owner : Bool) :
    transition .retired change owner = none := by cases change <;> simp [transition]
theorem revoked_never_resumes (change : OwnerChange) (owner : Bool) :
    transition .revoked change owner = none := by cases change <;> simp [transition]

end Accounts.Export
