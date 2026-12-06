import Fleet.Rollback

/-! Pure policy mirrored by the extracted Rust in `core/updates/core`. Optional
counters represent a box with no kept/observed release yet, including release 0.
This is separate from IO, signature verification and trusting the host. -/
namespace Fleet.Policy

inductive Decision where
  | tryRelease
  | old
  | failed
  deriving DecidableEq

def obsolete (kept authorized : Option Nat) (candidate : Nat) : Prop :=
  (∃ n, kept = some n ∧ candidate ≤ n) ∨
  (∃ n, authorized = some n ∧ candidate < n)

instance (kept authorized : Option Nat) (candidate : Nat) :
    Decidable (obsolete kept authorized candidate) := by
  unfold obsolete
  cases kept <;> cases authorized <;> simp <;> infer_instance

def plan (kept authorized : Option Nat) (candidate : Nat)
    (failed withdrawn : Bool) : Decision :=
  if obsolete kept authorized candidate then .old
  else if failed || withdrawn then .failed
  else .tryRelease

def authorize (authorized : Option Nat) (candidate : Nat) : Nat :=
  max (authorized.getD 0) candidate

def rollbackAllowed (target withdrawn order : Nat)
    (urgent compatible sameSigners : Bool) : Prop :=
  target < withdrawn ∧ withdrawn < order ∧ urgent = true ∧ compatible = true ∧ sameSigners = true

def nextCounter (current limit : Nat) : Option Nat :=
  if current < limit then some (current + 1) else none

theorem authorize_monotonic (authorized : Option Nat) (candidate : Nat) :
    authorized.getD 0 ≤ authorize authorized candidate := Nat.le_max_left _ _

theorem rollback_authorize_matches (s : Fleet.Rollback.State) (o : Fleet.Rollback.Order)
    (verified : Bool) (h : Fleet.Rollback.accepts s o verified = true) :
    (Fleet.Rollback.authorize s o verified).authorized = authorize (some s.authorized) o.sequence := by
  simp [Fleet.Rollback.authorize, h, authorize]

end Fleet.Policy
