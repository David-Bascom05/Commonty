import Std
set_option autoImplicit false
set_option relaxedAutoImplicit false
/-!
Claim by stick and the fleet owner's pinned boxes
(core/control/worker/src/ticket.rs, engine.rs `ticket-*` and `pin-*`).

A ticket is signed by a device for an account, with an id and an expiry.
A box offers it (the controller holds a pending claim for the device it
names), and the app completes it. The model keeps, per ticket id, nothing,
a pending claim, or a spent one. Signatures and the names log are the
stated assumptions: `signed` and `member` are what the Worker checks.
-/
namespace Control.Claim

structure Ticket where
  id : Nat
  account : Nat
  device : Nat
  expires : Nat
  deriving DecidableEq

inductive Slot where
  | none
  | pending (box : Nat) (t : Ticket)
  | spent (t : Ticket)
  deriving DecidableEq

abbrev Tickets := Nat → Slot

/-- A box offers a ticket: signed, by a member's device, unexpired, never
    seen, the box nobody's. -/
def offer (s : Tickets) (now box : Nat) (t : Ticket) (signed member unjoined : Bool) : Tickets :=
  if signed && member && decide (now < t.expires) && decide (s t.id = .none) && unjoined then
    fun i => if i = t.id then .pending box t else s i
  else s

/-- The app completes: the pending claim for this ticket and box, by the
    device the ticket names, for the account it names, unexpired. -/
def complete (s : Tickets) (now box device account : Nat) (t : Ticket) : Option Tickets :=
  if s t.id = .pending box t && decide (device = t.device) && decide (account = t.account)
      && decide (now < t.expires) then
    some (fun i => if i = t.id then .spent t else s i)
  else none

theorem offered_only_unused (s : Tickets) (now box : Nat) (t : Ticket) (sg m u : Bool)
    (h : s t.id ≠ .none) : offer s now box t sg m u = s := by
  simp [offer, h]

theorem expired_never_offered (s : Tickets) (now box : Nat) (t : Ticket) (sg m u : Bool)
    (h : t.expires ≤ now) : offer s now box t sg m u = s := by
  have : ¬ now < t.expires := by omega
  simp [offer, this]

theorem forged_never_offered (s : Tickets) (now box : Nat) (t : Ticket) (m u : Bool) :
    offer s now box t false m u = s := by
  simp [offer]

/-- Only the device and account the ticket names complete it. -/
theorem only_the_signer_completes (s s' : Tickets) (now box device account : Nat) (t : Ticket)
    (h : complete s now box device account t = some s') :
    device = t.device ∧ account = t.account ∧ now < t.expires ∧ s t.id = .pending box t := by
  unfold complete at h
  split at h
  · rename_i g
    simp at g
    exact ⟨g.1.1.2, g.1.2, g.2, g.1.1.1⟩
  · cases h

theorem expired_never_completed (s : Tickets) (now box device account : Nat) (t : Ticket)
    (h : t.expires ≤ now) : complete s now box device account t = none := by
  have : ¬ now < t.expires := by omega
  simp [complete, this]

/-- Single use: a completed ticket is spent; it neither completes again nor
    is offered again. -/
theorem spent_after_completion (s s' : Tickets) (now box device account : Nat) (t : Ticket)
    (h : complete s now box device account t = some s') : s' t.id = .spent t := by
  unfold complete at h
  split at h
  · cases h; simp
  · cases h

theorem single_use (s s' : Tickets) (now now' box box' device account : Nat) (t : Ticket)
    (h : complete s now box device account t = some s') :
    complete s' now' box' device account t = none := by
  have sp := spent_after_completion s s' now box device account t h
  simp [complete, sp]

theorem spent_never_offered_again (s s' : Tickets) (now now' box box' device account : Nat) (t : Ticket)
    (sg m u : Bool) (h : complete s now box device account t = some s') :
    offer s' now' box' t sg m u = s' := by
  apply offered_only_unused
  rw [spent_after_completion s s' now box device account t h]
  simp

/-! The fleet owner's pinned boxes: claimed only by the fleet owner's own
    device, only a pinned box nobody owns. -/
def pinClaim (fleetOwner speaks recordCurrent pinned unowned : Bool) : Bool :=
  fleetOwner && speaks && recordCurrent && pinned && unowned

theorem pin_claim_needs_all (a b c d e : Bool) (h : pinClaim a b c d e = true) :
    a = true ∧ b = true ∧ c = true ∧ d = true ∧ e = true := by
  simp [pinClaim] at h
  exact ⟨h.1.1.1.1, h.1.1.1.2, h.1.1.2, h.1.2, h.2⟩

theorem owned_box_never_pin_claimed (a b c d : Bool) : pinClaim a b c d false = false := by
  simp [pinClaim]

theorem other_account_never_pin_claims (b c d e : Bool) : pinClaim false b c d e = false := by
  simp [pinClaim]

end Control.Claim
