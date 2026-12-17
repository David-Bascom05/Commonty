import Std
import Agent.Edge

/-! Authorization at admission and each synchronous backend phase. This refines
Edge's synchronous lock abstraction: polling may miss an entire lock/unlock,
so grants are reconciled against the current epoch when actually used. Stop
invalidates a request revision even if the program is subsequently reapproved.

Source correspondence: gate.rs session/current/stop, server.rs still/confirmed
and authorized_scope, Device::client_inner, serve.rs run and pre-publication
checks. This is a model of those decisions, not extraction of Rust, kernel IPC,
threads, storage, or external writes. Stop revisions fail closed on u64
exhaustion in Rust. Unlock epochs are modeled as distinct, monotonic Nat values:
these results assume the device lock's finite u64 epoch does not wrap. They do
not prove overflow handling for that counter. Device mutex acquisition and each
checked phase entry are linearization boundaries;
withdrawal after an external effect begins cannot undo it. The current backend
runs synchronously; newly spawned work must explicitly propagate authorization.
-/
namespace Agent.Authorization
open Agent.Edge

structure Ticket where
  epoch : Nat
  revision : Nat

structure State where
  session : Option Nat
  gateEpoch : Option Nat
  allowed : List (Program × Service)
  revision : Program → Nat
  running : Bool

/-- No polling assumption: use sites reconcile before consulting consent. -/
def reconcile (s : State) : State :=
  if s.gateEpoch = s.session then s
  else { s with gateEpoch := s.session, allowed := [], revision := fun _ => 0 }

def live (s : State) (p : Program) (service : Service) (t : Ticket) : Bool :=
  s.running && decide (s.session = some t.epoch) && decide (s.gateEpoch = some t.epoch) &&
  decide (s.revision p = t.revision) && decide ((p, service) ∈ s.allowed)

def phase (s : State) (p : Program) (service : Service) (t : Ticket) : Bool :=
  live (reconcile s) p service t

/-- An accepted Stop, applied to the program whose existing grant it removes. -/
def stop (s : State) (p : Program) : State :=
  { s with
    allowed := s.allowed.filter (fun grant => !(grant.1 == p))
    revision := fun q => if q = p then s.revision q + 1 else s.revision q }

def allow (s : State) (p : Program) (service : Service) : State :=
  { s with allowed := (p, service) :: s.allowed }

/-- None is withdrawal/error, some false is an ordinary declined risk. The
backend propagates None out of the whole request, including its ordinary refs. -/
def confirmed (before after : State) (p : Program) (service : Service)
    (t : Ticket) (answer : Bool) : Option Bool :=
  if phase before p service t && phase after p service t then some answer else none

/-- Starting a checked effect phase; not physical completion or exactly-once. -/
def commit (s : State) (p : Program) (service : Service) (t : Ticket)
    (decision : Option Bool) : Bool :=
  decide (decision = some true) && phase s p service t

theorem missed_cleanup_refuses_old_consent (s : State) (p : Program) (service : Service)
    (t : Ticket) (changed : s.gateEpoch ≠ s.session) : phase s p service t = false := by
  simp [phase, reconcile, changed, live]

theorem phase_requires_current_epoch (s : State) (p : Program) (service : Service)
    (t : Ticket) (runs : phase s p service t = true) : s.session = some t.epoch := by
  unfold phase reconcile at runs
  split at runs
  · simp only [live, Bool.and_eq_true, decide_eq_true_eq] at runs
    exact runs.1.1.1.2
  · simp [live] at runs

theorem locked_refuses_phase (s : State) (p : Program) (service : Service) (t : Ticket)
    (locked : s.session = none) : phase s p service t = false := by
  cases h : phase s p service t
  · rfl
  · have epoch := phase_requires_current_epoch s p service t h
    simp [locked] at epoch

theorem stop_reapprove_refuses_old_ticket (s : State) (p : Program) (service : Service)
    (epoch : Nat) (consistent : s.gateEpoch = s.session) :
    phase (allow (stop s p) p service) p service { epoch, revision := s.revision p } = false := by
  simp [phase, reconcile, allow, stop, consistent, live]

theorem withdrawal_during_confirmation_aborts (s : State) (p : Program) (service : Service)
    (epoch : Nat) (answer : Bool) (consistent : s.gateEpoch = s.session) :
    confirmed s (allow (stop s p) p service) p service
      { epoch, revision := s.revision p } answer = none := by
  simp [confirmed, stop_reapprove_refuses_old_ticket s p service epoch consistent]

theorem canceled_no_commit (s : State) (p : Program)
    (service : Service) (t : Ticket) : commit s p service t none = false := by
  simp [commit]

theorem later_withdrawal_refuses_commit (s : State) (p : Program) (service : Service)
    (epoch : Nat) (consistent : s.gateEpoch = s.session) :
    commit (allow (stop s p) p service) p service
      { epoch, revision := s.revision p } (some true) = false := by
  simp [commit, stop_reapprove_refuses_old_ticket s p service epoch consistent]

/-- Turning Developer settings off invalidates every phase, without waiting
for a currently open dialog to disappear. -/
theorem turned_off_refuses_phase (s : State) (p : Program) (service : Service) (t : Ticket) :
    phase { s with running := false } p service t = false := by
  unfold phase reconcile
  split <;> simp [live]

/-- The device reevaluates idle/pending-lock state after acquiring its mutex;
no cached session flag substitutes for this gate. A phase already started is
outside this predicate, as are effects already handed to external systems. -/
def devicePhase (unlocked : Bool) (pending now deadline : Nat) (authorized : Bool) : Bool :=
  unlocked && decide (pending = 0) && decide (now < deadline) && authorized

theorem idle_expiry_refuses_queued_phase (unlocked authorized : Bool)
    (pending now deadline : Nat) (expired : deadline ≤ now) :
    devicePhase unlocked pending now deadline authorized = false := by
  simp [devicePhase, Nat.not_lt.mpr expired]

theorem pending_lock_refuses_queued_phase (unlocked authorized : Bool)
    (pending now deadline : Nat) (requested : pending ≠ 0) :
    devicePhase unlocked pending now deadline authorized = false := by
  simp [devicePhase, requested]

theorem withdrawn_scope_refuses_queued_phase (unlocked : Bool) (pending now deadline : Nat) :
    devicePhase unlocked pending now deadline false = false := by simp [devicePhase]

/-! Levels chosen with an Allow (docs/design/cli.md, Levels; server.rs `ask` and
`Backend::remember`). The level is kept with the Allow, in one write under the remembering
lock that Stop also holds, and only when the asking program's ticket is still live there: a
Stop or a lock between the answer and the save keeps no level. The newest choice replaces an
older one, Default included. A run asked at Ask (`ask_once`) keeps nothing. -/

def keepLevel (s : State) (kept : Program → Service → Option Level) (p : Program)
    (service : Service) (t : Ticket) (yes : Bool) (lv : Level) : Program → Service → Option Level :=
  if yes && phase (allow s p service) p service t then
    fun q x => if q = p ∧ x = service then some lv else kept q x
  else kept

theorem stopped_keeps_no_level (s : State) (kept : Program → Service → Option Level) (p : Program)
    (service : Service) (epoch : Nat) (yes : Bool) (lv : Level) (consistent : s.gateEpoch = s.session) :
    keepLevel (stop s p) kept p service { epoch, revision := s.revision p } yes lv = kept := by
  simp [keepLevel, stop_reapprove_refuses_old_ticket s p service epoch consistent]

theorem locked_keeps_no_level (s : State) (kept : Program → Service → Option Level) (p : Program)
    (service : Service) (t : Ticket) (yes : Bool) (lv : Level) (locked : s.session = none) :
    keepLevel s kept p service t yes lv = kept := by
  have h : phase (allow s p service) p service t = false :=
    locked_refuses_phase (allow s p service) p service t (by simp [allow, locked])
  simp [keepLevel, h]

theorem denied_keeps_no_level (s : State) (kept : Program → Service → Option Level) (p : Program)
    (service : Service) (t : Ticket) (lv : Level) :
    keepLevel s kept p service t false lv = kept := by
  simp [keepLevel]

/-- The newest choice wins, whatever was kept before it (Default too). -/
theorem newest_level_wins (s : State) (kept : Program → Service → Option Level) (p : Program)
    (service : Service) (t : Ticket) (lv : Level)
    (live : phase (allow s p service) p service t = true) :
    keepLevel s kept p service t true lv p service = some lv := by
  simp [keepLevel, live]

end Agent.Authorization
