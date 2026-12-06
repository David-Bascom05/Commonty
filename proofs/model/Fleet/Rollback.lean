import Std

/-! Update authorization survives restoring older software. This models the
persistent state transitions in `core/cli/src/shared/update.rs`, not signature
cryptography or the filesystem implementation. `verified` means the applicable
release signature and rollback shape have already been checked. `files` is an
opaque representation of user data, which these transitions never restore.

Counters use Nat; the publisher separately checks u64 exhaustion. A retry at the
same authorization is permitted, but one below it is not. Automatic boot recovery
may lower `kept`, never `authorized`. No Rust extraction correspondence is claimed.
-/
namespace Fleet.Rollback

structure State where
  authorized : Nat
  kept : Nat
  withdrawn : List Nat
  files : Nat
  deriving DecidableEq

structure Order where
  sequence : Nat
  withdrawn : Nat
  target : Nat
  deriving DecidableEq

def accepts (s : State) (o : Order) (verified : Bool) : Bool :=
  verified && decide (s.authorized ≤ o.sequence ∧ s.kept < o.sequence ∧
    o.target < o.withdrawn ∧ o.withdrawn < o.sequence ∧ o.sequence ∉ s.withdrawn)

def authorize (s : State) (o : Order) (verified : Bool) : State :=
  if accepts s o verified then
    { s with authorized := max s.authorized o.sequence, withdrawn := o.withdrawn :: s.withdrawn }
  else s

inductive Action where
  | order (o : Order) (verified : Bool)
  | keep (counter : Nat)
  | recover (previous : Nat)

def step (s : State) : Action → State
  | .order o verified => authorize s o verified
  | .keep counter => { s with authorized := max s.authorized counter, kept := counter }
  | .recover previous => { s with kept := previous }

def run (s : State) (actions : List Action) : State := actions.foldl step s

theorem unauthorized_unchanged (s : State) (o : Order) :
    authorize s o false = s := by simp [authorize, accepts]

theorem obsolete_unchanged (s : State) (o : Order) (h : o.sequence < s.authorized)
    (verified : Bool) : authorize s o verified = s := by
  have bad : ¬s.authorized ≤ o.sequence := Nat.not_le_of_lt h
  simp [authorize, accepts, bad]

theorem withdrawn_refused (s : State) (o : Order) (h : o.sequence ∈ s.withdrawn)
    (verified : Bool) : authorize s o verified = s := by
  simp [authorize, accepts, h]

theorem step_monotonic (s : State) (a : Action) :
    s.authorized ≤ (step s a).authorized := by
  cases a with
  | order o verified =>
    simp only [step, authorize]
    split
    · exact Nat.le_max_left _ _
    · exact Nat.le_refl _
  | keep counter => exact Nat.le_max_left _ _
  | recover previous => exact Nat.le_refl _

theorem run_monotonic (s : State) (actions : List Action) :
    s.authorized ≤ (run s actions).authorized := by
  induction actions generalizing s with
  | nil => exact Nat.le_refl _
  | cons a rest ih =>
    exact Nat.le_trans (step_monotonic s a) (ih (step s a))

theorem step_preserves_files (s : State) (a : Action) :
    (step s a).files = s.files := by
  cases a <;> simp only [step, authorize]
  split <;> rfl

theorem run_preserves_files (s : State) (actions : List Action) :
    (run s actions).files = s.files := by
  induction actions generalizing s with
  | nil => rfl
  | cons a rest ih =>
    exact (ih (step s a)).trans (step_preserves_files s a)

theorem step_preserves_withdrawal (s : State) (a : Action) (n : Nat)
    (h : n ∈ s.withdrawn) : n ∈ (step s a).withdrawn := by
  cases a with
  | order o verified =>
    simp only [step, authorize]
    split
    · exact List.mem_cons_of_mem _ h
    · exact h
  | keep counter => exact h
  | recover previous => exact h

theorem run_preserves_withdrawal (s : State) (actions : List Action) (n : Nat)
    (h : n ∈ s.withdrawn) : n ∈ (run s actions).withdrawn := by
  induction actions generalizing s with
  | nil => exact h
  | cons a rest ih =>
    exact ih (step s a) (step_preserves_withdrawal s a n h)

end Fleet.Rollback
