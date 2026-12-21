import Mathlib

/-!
Temporary devices in the account chain (device-backups.md, Signing in on a blank machine;
storage/store/src/account.rs: `temporary_ok`, `signers_at`, `temporary_fresh`; the box's
`put_account` and `signers` in storage/net/src/server.rs).

A link names its signer, its devices, and the time each temporary device among them goes.
`TempOk` is the chain rule: a link's temporary devices are its own; a device the link before
listed keeps what that link said of it; a link a temporary device of the link before signs
lists exactly the devices before it but itself. A box takes a device's records and requests
only while the newest link lists it and, for a temporary device, only before its time by the
box's own clock (`Accepted`).

* `temporary_signs_only_its_leaving`: a link a temporary device signs adds nobody and keeps
  everyone but itself.
* `time_never_moves`: along a chain, a temporary device listed throughout keeps the time it was
  given: no link makes it last, or last longer.
* `expired_refused`: once its time has come by the box's clock, a box refuses it, whatever
  any device says.
* `fresh_bounded`: a box takes a chain only when each temporary device a link adds goes at
  most `life` (and the clocks' difference) after the box's clock (`temporary_fresh`).
-/

set_option linter.unusedSectionVars false

namespace Storage.Temporary

def life : ℕ := 24 * 3600
def skew : ℕ := 600

structure Link (K : Type*) where
  signer : K
  devices : List K
  until : K → Option ℕ

variable {K : Type*}

def LinkOk (prev l : Link K) : Prop :=
  (∀ k, l.until k ≠ none → k ∈ l.devices) ∧
    (∀ d ∈ prev.devices, d ∈ l.devices → l.until d = prev.until d) ∧
    (prev.until l.signer ≠ none → ∀ d, d ∈ l.devices ↔ d ∈ prev.devices ∧ d ≠ l.signer)

/-- Every link after `prev` keeps the rule with the one before it. -/
def TempOk : Link K → List (Link K) → Prop
  | _, [] => True
  | prev, l :: rest => LinkOk prev l ∧ TempOk l rest

theorem temporary_signs_only_its_leaving (prev l : Link K) (h : LinkOk prev l)
    (ht : prev.until l.signer ≠ none) : ∀ d ∈ l.devices, d ∈ prev.devices ∧ d ≠ l.signer :=
  fun d hd => (h.2.2 ht d).mp hd

theorem time_never_moves (prev : Link K) (rest : List (Link K)) (h : TempOk prev rest) (d : K)
    (hd : d ∈ prev.devices) (hall : ∀ l ∈ rest, d ∈ l.devices) :
    ∀ l ∈ rest, l.until d = prev.until d := by
  induction rest generalizing prev with
  | nil => intro l hl; simp at hl
  | cons l rest ih =>
    intro x hx
    have hl : d ∈ l.devices := hall l (by simp)
    have heq : l.until d = prev.until d := h.1.2.1 d hd hl
    rcases List.mem_cons.mp hx with rfl | hx
    · exact heq
    · rw [← heq]
      exact ih l h.2 hl (fun y hy => hall y (List.mem_cons_of_mem _ hy)) x hx

/-- A box's word on device `k` at its clock `t`, by the newest link `l`. -/
def Accepted (l : Link K) (t : ℕ) (k : K) : Prop :=
  k ∈ l.devices ∧ ∀ u, l.until k = some u → t < u

theorem expired_refused (l : Link K) (t u : ℕ) (k : K) (hu : l.until k = some u) (ht : u ≤ t) :
    ¬ Accepted l t k := fun h => absurd (h.2 u hu) (not_lt.mpr ht)

/-- What a box at clock `t` takes of the temporary devices a link adds (`temporary_fresh`). -/
def Fresh (prev l : Link K) (t : ℕ) : Prop :=
  ∀ k u, l.until k = some u → k ∉ prev.devices → u ≤ t + life + skew

theorem fresh_bounded (prev l : Link K) (t : ℕ) (hf : Fresh prev l t) (hok : LinkOk prev l)
    (k : K) (u : ℕ) (hu : l.until k = some u) : u ≤ t + life + skew ∨ prev.until k = some u := by
  by_cases hk : k ∈ prev.devices
  · right
    rw [← hu]
    exact (hok.2.1 k hk (hok.1 k (by simp [hu]))).symm
  · exact Or.inl (hf k u hu hk)

end Storage.Temporary
