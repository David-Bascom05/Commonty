import Std
set_option autoImplicit false
set_option relaxedAutoImplicit false
/-!
Placement invariants added on 2026-12-07 (docs/internal/control-plane.md):
the account-admin bridge, owner eligibility, the requirement model and its
resource rule, replicated placement and mail handover.

Each gate is modelled as the conjunction the Worker checks
(`core/control/worker/src/{admin,owner,scheduler,entitlement}.rs`); the
premises are the observable checks (a current admin in the replayed names
log, a device that still speaks, a fresh order, a sequence above the floor),
never an `authorized` flag. Signature unforgeability and the names log's own
rules are the stated cryptographic and accounts assumptions.
-/
namespace Control.Placement

/-! ## Admin orders: authority from the names log, each order once -/

structure Order where
  admin : Nat
  sequence : Nat
  currentAdmin : Bool   -- the replayed names log names the signer a current admin
  speaks : Bool         -- its device still speaks for it with grant power
  fresh : Bool
  scopeMatches : Bool   -- signed for this exact action
  logRead : Bool        -- the names log could be read
  deriving DecidableEq

/-- The per-admin sequence floor the controller keeps. -/
abbrev Floors := Nat → Nat

def admits (floors : Floors) (o : Order) : Bool :=
  o.logRead && o.currentAdmin && o.speaks && o.fresh && o.scopeMatches
    && decide (floors o.admin < o.sequence)

def take (floors : Floors) (o : Order) : Floors :=
  if admits floors o then fun a => if a = o.admin then o.sequence else floors a else floors

theorem admitted_order_is_a_current_admins (floors : Floors) (o : Order)
    (h : admits floors o = true) :
    o.logRead = true ∧ o.currentAdmin = true ∧ o.speaks = true ∧ o.fresh = true
      ∧ o.scopeMatches = true := by
  simp [admits] at h
  exact ⟨h.1.1.1.1.1, h.1.1.1.1.2, h.1.1.1.2, h.1.1.2, h.1.2⟩

theorem no_names_log_no_order (floors : Floors) (o : Order) (h : o.logRead = false) :
    admits floors o = false := by
  simp [admits, h]

/-- An order once taken is never taken again, nor any older one of that admin. -/
theorem no_replay (floors : Floors) (o o' : Order) (h : admits floors o = true)
    (same : o'.admin = o.admin) (older : o'.sequence ≤ o.sequence) :
    admits (take floors o) o' = false := by
  have t : take floors o o'.admin = o.sequence := by
    simp [take, h, same]
  have n : ¬ (o.sequence < o'.sequence) := by omega
  simp [admits, t, n]

theorem floors_never_decrease (floors : Floors) (o : Order) (a : Nat) :
    floors a ≤ take floors o a := by
  unfold take
  split
  · rename_i h
    simp only [admits, Bool.and_eq_true, decide_eq_true_eq] at h
    by_cases e : a = o.admin
    · subst e; simp; omega
    · simp [e]
  · exact Nat.le_refl _

/-! ## Owner requests: fresh standing, nothing stored -/

structure OwnerAsk where
  signedByBoxKey : Bool  -- the per-box key made at joining signed the request
  proofSigned : Bool     -- a device signed the proof for this request's challenge
  speaks : Bool          -- that device still speaks for the account
  allowed : Bool         -- the account may still do this (standing)
  tagMatches : Bool      -- the controller's keyed tag beside the box is the account's
  logRead : Bool
  deriving DecidableEq

def ownerAdmits (a : OwnerAsk) : Bool :=
  a.logRead && a.signedByBoxKey && a.proofSigned && a.speaks && a.allowed && a.tagMatches

/-- A key seen only at joining is not enough: every check must hold now. -/
theorem owner_needs_current_standing (a : OwnerAsk) (h : ownerAdmits a = true) :
    a.speaks = true ∧ a.allowed = true ∧ a.tagMatches = true ∧ a.logRead = true := by
  simp [ownerAdmits] at h
  exact ⟨h.1.1.2, h.1.2, h.2, h.1.1.1.1.1⟩

theorem owner_key_alone_is_not_enough (a : OwnerAsk) (h : a.proofSigned = false) :
    ownerAdmits a = false := by
  simp [ownerAdmits, h]

theorem owner_fails_closed (a : OwnerAsk) (h : a.logRead = false) : ownerAdmits a = false := by
  simp [ownerAdmits, h]

/-! ## Requirements and named resources

A use of a named resource in a placement is either granted to the job, or
the box's own observed device or slot that `satisfies` added for a typed
requirement. A submitter-named id is never `own`. -/

structure Use where
  resource : Nat
  granted : Bool       -- a live grant names this job, box and contract
  observed : Bool      -- the resource comes from the box's own report
  onThisBox : Bool     -- tied to the target box
  fromNeed : Bool      -- added by satisfies from a typed requirement
  deriving DecidableEq

def own (u : Use) : Bool := u.observed && u.onThisBox && u.fromNeed

def usable (u : Use) : Bool := u.granted || own u

/-- What a submission may name: granted, and never an observed resource. -/
def submittable (u : Use) : Bool := u.granted && !u.observed && !u.fromNeed

def placeable (uses : List Use) : Bool := uses.all usable

/-- A job uses a resource only if it is granted to it, or is the box's own
    device or slot reserved for one of its typed requirements. -/
theorem placed_uses_are_granted_or_own (uses : List Use) (h : placeable uses = true)
    (u : Use) (mem : u ∈ uses) :
    u.granted = true ∨ (u.observed = true ∧ u.onThisBox = true ∧ u.fromNeed = true) := by
  simp [placeable, List.all_eq_true] at h
  have := h u mem
  simp [usable, own] at this
  rcases this with g | ⟨⟨o, b⟩, n⟩
  · exact Or.inl g
  · exact Or.inr ⟨o, b, n⟩

/-- Another member's phone, named by its id without a grant, is never placed. -/
theorem named_observed_without_grant_is_refused (u : Use) (h : u.granted = false) :
    submittable u = false := by
  simp [submittable, h]

theorem submitted_use_is_not_own (u : Use) (h : submittable u = true) : own u = false := by
  simp [submittable] at h
  simp [own, h.1.2, h.2]

/-- Needs are a conjunction: one unmet need keeps the work queued. -/
def meets (have_ : Nat → Bool) (needs : List Nat) : Bool := needs.all have_

theorem placed_meets_every_need (have_ : Nat → Bool) (needs : List Nat)
    (h : meets have_ needs = true) (n : Nat) (mem : n ∈ needs) : have_ n = true := by
  simp [meets, List.all_eq_true] at h
  exact h n mem

/-- A box-tied unit (a phone, a Windows slot) is held by at most its units. -/
def holders (units : Nat) (held : Nat) (ask : Nat) : Option Nat :=
  if held + ask ≤ units then some (held + ask) else none

theorem device_never_overcommitted (units held ask next : Nat)
    (h : holders units held ask = some next) : next ≤ units := by
  unfold holders at h
  split at h
  · cases h; omega
  · cases h

/-! ## Windows entitlements -/

structure Windows where
  attestationChecks : Bool  -- signed by a current way of the account, JobSubmit standing
  sameAccount : Bool        -- the job's account is the attestation's
  boxLicence : Bool         -- MSDM present on the box
  boxEdition : Option Nat
  memberEdition : Nat
  slotFree : Bool
  deriving DecidableEq

def windowsPlaceable (w : Windows) : Bool :=
  w.attestationChecks && w.sameAccount && w.boxLicence && w.slotFree &&
    match w.boxEdition with
    | some e => decide (e ≤ w.memberEdition)
    | none => false

theorem windows_needs_a_known_edition_no_higher (w : Windows) (h : windowsPlaceable w = true) :
    ∃ e, w.boxEdition = some e ∧ e ≤ w.memberEdition := by
  unfold windowsPlaceable at h
  cases hb : w.boxEdition with
  | none => simp [hb] at h
  | some e =>
    simp [hb] at h
    exact ⟨e, rfl, h.2⟩

theorem removed_device_attestation_does_not_count (w : Windows) (h : w.attestationChecks = false) :
    windowsPlaceable w = false := by
  simp [windowsPlaceable, h]

/-! ## Replicated placement: distinct boxes, honest redundancy -/

/-- Placing one more instance picks a box not already running the service. -/
def placeOne (on : List Nat) (candidates : List Nat) : List Nat :=
  match candidates.find? (fun b => !on.contains b) with
  | some b => b :: on
  | none => on

theorem placement_stays_on_distinct_boxes (on candidates : List Nat) (h : on.Nodup) :
    (placeOne on candidates).Nodup := by
  unfold placeOne
  split
  · rename_i b hb
    have := List.find?_some hb
    simp at this
    exact List.nodup_cons.mpr ⟨by simpa using this, h⟩
  · exact h

/-- What the service reports: fewer instances than wanted, or one home. -/
def reduced (wanted placed homes : Nat) : Bool := decide (placed < wanted) || decide (homes < 2)

theorem one_box_is_reported_reduced (wanted : Nat) (_h : 2 ≤ wanted) : reduced wanted 1 1 = true := by
  simp [reduced]

/-! ## Mail handover

A message leaves the hold only once `need` distinct named fetchers keep it
(2 when two or more are named). Keeping comes before acknowledging, so every
acknowledging box holds a copy; stopping a fetcher removes no copy. -/

structure Message where
  kept : List Nat   -- boxes holding a copy
  acks : List Nat   -- boxes that acknowledged (each kept it first)
  deriving DecidableEq

def needed (fetchers : Nat) : Nat := if 2 ≤ fetchers then 2 else 1

def keep (m : Message) (b : Nat) : Message :=
  if m.kept.contains b then m else { m with kept := b :: m.kept }

/-- A box acknowledges only what it keeps; an acknowledgement is idempotent. -/
def ack (m : Message) (b : Nat) : Message :=
  if m.kept.contains b && !m.acks.contains b then { m with acks := b :: m.acks } else m

def mayDrop (fetchers : Nat) (m : Message) : Bool := decide (needed fetchers ≤ m.acks.length)

def Sound (m : Message) : Prop := m.acks.Nodup ∧ ∀ b, b ∈ m.acks → b ∈ m.kept

theorem keep_sound (m : Message) (b : Nat) (h : Sound m) : Sound (keep m b) := by
  unfold keep
  split
  · exact h
  · exact ⟨h.1, fun x hx => List.mem_cons_of_mem _ (h.2 x hx)⟩

theorem ack_sound (m : Message) (b : Nat) (h : Sound m) : Sound (ack m b) := by
  unfold ack
  split
  · rename_i g
    simp at g
    refine ⟨List.nodup_cons.mpr ⟨by simpa using g.2, h.1⟩, ?_⟩
    intro x hx
    simp at hx
    rcases hx with rfl | hx
    · simpa using g.1
    · exact h.2 x hx
  · exact h

theorem ack_idempotent (m : Message) (b : Nat) : ack (ack m b) b = ack m b := by
  by_cases g : (m.kept.contains b && !m.acks.contains b) = true
  · have e : ack m b = { m with acks := b :: m.acks } := by
      unfold ack; rw [if_pos g]
    rw [e]
    unfold ack
    simp
  · have e : ack m b = m := by
      unfold ack; rw [if_neg g]
    rw [e]
    exact e

/-- A message the hold may drop is kept on at least `needed` distinct boxes:
    two whenever two or more fetchers are named, whoever stopped meanwhile. -/
theorem dropped_message_is_kept_twice (fetchers : Nat) (m : Message) (h : Sound m)
    (d : mayDrop fetchers m = true) : ∃ l : List Nat, l.Nodup ∧ needed fetchers ≤ l.length ∧
      ∀ b, b ∈ l → b ∈ m.kept := by
  refine ⟨m.acks, h.1, ?_, h.2⟩
  simpa [mayDrop] using d

/-- The member's index takes a message id once, however many boxes kept it. -/
def index (seen : List Nat) (id : Nat) : List Nat := if seen.contains id then seen else id :: seen

theorem index_once (seen : List Nat) (id : Nat) (h : seen.Nodup) : (index seen id).Nodup := by
  unfold index
  split
  · exact h
  · rename_i g
    exact List.nodup_cons.mpr ⟨by simpa using g, h⟩

end Control.Placement
