import Control.Safety
set_option autoImplicit false
set_option relaxedAutoImplicit false
namespace Control

structure Resources where
  cpu : Ledger
  memory : Ledger
  scratch : Ledger

def Resources.conserved (s : Resources) : Prop :=
  Conserved s.cpu ∧ Conserved s.memory ∧ Conserved s.scratch

def reserveAll (s : Resources) (cpu memory scratch : Nat) (eligible : Bool) : Resources :=
  if eligible && decide (cpu ≤ s.cpu.free ∧ memory ≤ s.memory.free ∧ scratch ≤ s.scratch.free) then
    ⟨reserve s.cpu cpu true, reserve s.memory memory true, reserve s.scratch scratch true⟩
  else s

theorem all_conserved (s : Resources) (cpu memory scratch : Nat) (eligible : Bool)
    (h : s.conserved) : (reserveAll s cpu memory scratch eligible).conserved := by
  unfold reserveAll
  split
  · exact ⟨reserve_conserved _ _ _ h.1, reserve_conserved _ _ _ h.2.1,
      reserve_conserved _ _ _ h.2.2⟩
  · exact h

theorem all_or_none (s : Resources) (cpu memory scratch : Nat) (eligible : Bool)
    (h : s.cpu.free < cpu ∨ s.memory.free < memory ∨ s.scratch.free < scratch) :
    reserveAll s cpu memory scratch eligible = s := by
  have no : ¬ (cpu ≤ s.cpu.free ∧ memory ≤ s.memory.free ∧ scratch ≤ s.scratch.free) := by omega
  simp [reserveAll, no]

/-- The receipt is consumed in the same durable transaction as admission.
    `checked` stands for signature/scope verification at the actual adapter. -/
structure Receipt where
  nonce : Nat
  expires : Nat
  revision : Nat
  consumed : Bool
  deriving DecidableEq

def consumeReceipt (s : Receipt) (nonce now floor : Nat) (checked : Bool) : Receipt :=
  if checked && !s.consumed && decide (nonce = s.nonce ∧ now < s.expires ∧ floor ≤ s.revision)
  then { s with consumed := true } else s

theorem receipt_one_use (s : Receipt) (nonce now floor : Nat) (checked : Bool) :
    consumeReceipt (consumeReceipt s nonce now floor checked) nonce now floor checked =
      consumeReceipt s nonce now floor checked := by
  unfold consumeReceipt
  split <;> simp_all

theorem expired_receipt (s : Receipt) (nonce now floor : Nat) (checked : Bool)
    (h : s.expires ≤ now) : consumeReceipt s nonce now floor checked = s := by
  have no : ¬ now < s.expires := by omega
  simp [consumeReceipt, no]

theorem stale_revision (s : Receipt) (nonce now floor : Nat) (checked : Bool)
    (h : s.revision < floor) : consumeReceipt s nonce now floor checked = s := by
  have no : ¬ floor ≤ s.revision := by omega
  simp [consumeReceipt, no]

structure Quota where
  spent : Nat
  held : Nat
  free : Nat
  limit : Nat
  deriving DecidableEq
structure Hold where
  minutes : Nat
  started : Bool
  settled : Bool
  deriving DecidableEq
def Quota.conserved (s : Quota) : Prop := s.spent + s.held + s.free = s.limit

def settleHold (s : Quota) (h : Hold) : Quota × Hold :=
  if h.settled || decide (s.held < h.minutes) then (s,h)
  else if h.started then
    ({s with spent := s.spent + h.minutes, held := s.held - h.minutes}, {h with settled := true})
  else
    ({s with free := s.free + h.minutes, held := s.held - h.minutes}, {h with settled := true})

theorem hold_settles_once (s : Quota) (h : Hold) :
    settleHold (settleHold s h).1 (settleHold s h).2 = settleHold s h := by
  unfold settleHold
  split
  · rfl
  · split <;> simp

theorem settlement_conserved (s : Quota) (h : Hold) (valid : s.conserved) :
    (settleHold s h).1.conserved := by
  unfold settleHold
  split
  · exact valid
  · rename_i no
    have le : h.minutes ≤ s.held := by
      have noLt : ¬ s.held < h.minutes := by
        intro lt
        apply no
        simp [lt]
      omega
    split <;> simp only [Quota.conserved] at * <;> omega

/-- One manifest publication is the commit point; staged rows cannot alter the
    visible state. This models atomic publication, not a proof of SQLite IO. -/
structure Durable (α : Type) where
  visible : α
  staged : Option α

def stage {α : Type} (s : Durable α) (next : α) : Durable α := {s with staged := some next}
def crash {α : Type} (s : Durable α) : Durable α := {s with staged := none}
def publish {α : Type} (s : Durable α) : Durable α :=
  match s.staged with | none => s | some next => ⟨next, none⟩

theorem staged_invisible {α : Type} (s : Durable α) (next : α) :
    (crash (stage s next)).visible = s.visible := rfl

theorem publish_survives {α : Type} (s : Durable α) (next : α) :
    (crash (publish (stage s next))).visible = next := rfl

/-- Fairness uses monotonic queue tickets. A retry receives a new ticket,
    preventing an endlessly failing old job from staying at the front. -/
def firstEligible : List (Nat × Bool) → Option Nat
  | [] => none
  | (ticket, eligible) :: rest => if eligible then some ticket else firstEligible rest

theorem eligible_progress (jobs : List (Nat × Bool))
    (h : ∃ ticket, (ticket,true) ∈ jobs) : ∃ ticket, firstEligible jobs = some ticket := by
  induction jobs with
  | nil => simp at h
  | cons job rest ih =>
    rcases job with ⟨ticket, eligible⟩
    cases eligible with
    | true => exact ⟨ticket, rfl⟩
    | false =>
      obtain ⟨other, member⟩ := h
      have inRest : (other,true) ∈ rest := by simpa using member
      exact ih ⟨other,inRest⟩

/-- Preparation only stages encrypted input. The first execution permit fixes
    the billing clock; subsequent fresh permits cannot reset it. -/
structure TimedHold where
  minutes : Nat
  start : Option Nat
  finalCharge : Option Nat
  deriving DecidableEq

def prepare (h : TimedHold) : TimedHold := h
def startExecution (h : TimedHold) (now : Nat) : TimedHold :=
  if h.finalCharge.isSome then h else
    match h.start with | some _ => h | none => {h with start := some now}

def closeExecution (h : TimedHold) (approved : Option Nat) : TimedHold :=
  if h.finalCharge.isSome then h else
    {h with finalCharge := some (match h.start with
      | none => 0
      | some _ => min h.minutes (approved.getD h.minutes))}

theorem prepare_unbilled (h : TimedHold) : (prepare h).start = h.start := rfl

theorem start_clock_sticky (h : TimedHold) (first later : Nat) :
    startExecution (startExecution h first) later = startExecution h first := by
  unfold startExecution
  split
  · simp_all
  · cases hs : h.start <;> simp_all

theorem final_charge_sticky (h : TimedHold) (first later : Option Nat) :
    closeExecution (closeExecution h first) later = closeExecution h first := by
  unfold closeExecution
  split <;> simp_all

theorem new_charge_bounded (h : TimedHold) (approved : Option Nat)
    (fresh : h.finalCharge = none) :
    ∃ charge, (closeExecution h approved).finalCharge = some charge ∧ charge ≤ h.minutes := by
  simp only [closeExecution, fresh, Option.isSome_none, Bool.false_eq_true, ↓reduceIte]
  cases h.start <;> simp [Nat.min_le_left]

theorem unknown_charges_full (h : TimedHold) (time : Nat)
    (running : h.start = some time) (fresh : h.finalCharge = none) :
    (closeExecution h none).finalCharge = some h.minutes := by
  simp [closeExecution, running, fresh]

theorem unused_charges_zero (h : TimedHold) (approved : Option Nat)
    (unstarted : h.start = none) (fresh : h.finalCharge = none) :
    (closeExecution h approved).finalCharge = some 0 := by
  simp [closeExecution, unstarted, fresh]

/-- A verified partial terminal charge divides the original hold between spent
    and refunded capacity; neither repeated close nor an unknown host report
    can mint additional credit. -/
def settleCharge (s : Quota) (held charged : Nat) : Quota :=
  if held ≤ s.held ∧ charged ≤ held then
    {s with held := s.held - held, spent := s.spent + charged, free := s.free + (held - charged)}
  else s

theorem partial_conserved (s : Quota) (held charged : Nat) (valid : s.conserved) :
    (settleCharge s held charged).conserved := by
  unfold settleCharge
  split
  · rename_i bounds
    simp only [Quota.conserved] at *
    omega
  · exact valid

end Control
