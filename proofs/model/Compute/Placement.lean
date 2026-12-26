import Std
set_option autoImplicit false
set_option relaxedAutoImplicit false
/-!
Where a member's computer, site or database may run, and the owner's pin cap
(docs/design/compute.md, Where things run and The box owner's view), as
`core/compute/core/src/placement.rs` checks them. The box facts are what the
controller establishes (ownership from the signed box record, attestation from
the TPM quote, the owner's opt-out), never a box's own claim.
-/
namespace Compute.Placement

inductive Choice where
  | any | mineOnly
  deriving DecidableEq

structure BoxFacts where
  ours : Bool
  attested : Bool
  hostsForOthers : Bool
  leaving : Bool
  deriving DecidableEq

def mayRun (c : Choice) (b : BoxFacts) : Bool :=
  if b.leaving then false
  else if b.ours then true
  else match c with
    | .mineOnly => false
    | .any => b.attested && b.hostsForOthers

/-- "My hardware only" never runs on anyone else's box. -/
theorem mine_only_stays_home (b : BoxFacts) (h : mayRun .mineOnly b = true) : b.ours = true := by
  unfold mayRun at h
  cases hl : b.leaving <;> cases ho : b.ours <;> simp_all

/-- Another owner's box runs a member's work only if it is genuine Commonty
    and its owner hosts for others. -/
theorem others_genuine_and_willing (c : Choice) (b : BoxFacts)
    (h : mayRun c b = true) (ho : b.ours = false) :
    b.attested = true ∧ b.hostsForOthers = true := by
  unfold mayRun at h
  cases hl : b.leaving <;> cases c <;> simp_all

/-- A leaving or banned box takes nothing new. -/
theorem leaving_takes_nothing (c : Choice) (b : BoxFacts) (h : b.leaving = true) :
    mayRun c b = false := by
  simp [mayRun, h]

/-! ## The pin cap: every box keeps the rest for the fleet -/

structure Res where
  cpu : Nat
  mem : Nat
  deriving DecidableEq

def Res.add (a b : Res) : Res := ⟨a.cpu + b.cpu, a.mem + b.mem⟩

def fits (a l : Res) : Prop := a.cpu ≤ l.cpu ∧ a.mem ≤ l.mem

instance (a l : Res) : Decidable (fits a l) := by unfold fits; infer_instance

def limit (cap : Res) (percent : Nat) : Res :=
  ⟨cap.cpu * min percent 100 / 100, cap.mem * min percent 100 / 100⟩

def pinAllowed (cap pinned req : Res) (percent : Nat) : Bool :=
  decide (fits (pinned.add req) (limit cap percent))

def pin (cap : Res) (percent : Nat) (pinned req : Res) : Res :=
  if pinAllowed cap pinned req percent then pinned.add req else pinned

/-- Whatever pins are asked, in any order, what is pinned stays under the cap. -/
theorem pins_stay_under_cap (cap : Res) (percent : Nat) (asks : List Res) (start : Res)
    (h : fits start (limit cap percent)) :
    fits (asks.foldl (pin cap percent) start) (limit cap percent) := by
  induction asks generalizing start with
  | nil => exact h
  | cons r rs ih =>
    apply ih
    unfold pin pinAllowed
    split
    · next hp => exact of_decide_eq_true hp
    · exact h

/-- So with the fleet's 50%, `cap` being all the member's boxes together, at
    least half of their CPU and memory is never reserved. -/
theorem half_stays_unreserved (cap : Res) (asks : List Res) :
    cap.cpu * 50 / 100 ≤ cap.cpu - (asks.foldl (pin cap 50) ⟨0, 0⟩).cpu ∧
    cap.mem * 50 / 100 ≤ cap.mem - (asks.foldl (pin cap 50) ⟨0, 0⟩).mem := by
  have h := pins_stay_under_cap cap 50 asks ⟨0, 0⟩ (by simp [fits, limit])
  simp only [fits, limit, show min 50 100 = 50 from rfl] at h
  omega

/-! ## Chip-in: giving part of an allowance never gives more than it -/

def chipInAllowed (mayAccess : Bool) (own gave extra : Res) : Bool :=
  mayAccess && decide (fits (gave.add extra) own)

def chip (own : Res) (gave : Res) (ask : Bool × Res) : Res :=
  if chipInAllowed ask.1 own gave ask.2 then gave.add ask.2 else gave

/-- Whatever chip-ins a member asks, to whatever they can access, what they
    have given in all stays within their own allowance. -/
theorem chip_ins_within_allowance (own : Res) (asks : List (Bool × Res)) (start : Res)
    (h : fits start own) : fits (asks.foldl (chip own) start) own := by
  induction asks generalizing start with
  | nil => exact h
  | cons a as ih =>
    apply ih
    unfold chip chipInAllowed
    split
    · next hp => simp only [Bool.and_eq_true, decide_eq_true_eq] at hp; exact hp.2
    · exact h

/-- And nothing is given to what the member cannot access. -/
theorem no_chip_in_without_access (own gave extra : Res) :
    chipInAllowed false own gave extra = false := by
  simp [chipInAllowed]

end Compute.Placement
