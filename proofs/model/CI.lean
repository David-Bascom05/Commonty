import Std
set_option autoImplicit false
set_option relaxedAutoImplicit false
namespace CI

inductive Phase where
  | prepared | running | candidate | unknown | accepted | cancelled
  deriving DecidableEq

inductive Event where
  | start | output | lost | verify | cancel | controllerOutage
  deriving DecidableEq

/-- One durable attempt. A different attempt is admitted by the control-plane
    fencing/reservation protocol, never by restarting this state machine. -/
structure Attempt where
  phase : Phase
  starts : Nat
  publications : Nat
  deriving DecidableEq

def step (s : Attempt) (e : Event) : Attempt :=
  match s.phase, e with
  | .prepared, .start => { s with phase := .running, starts := s.starts + 1 }
  | .running, .output => { s with phase := .candidate }
  | .running, .lost => { s with phase := .unknown }
  | .candidate, .verify => { s with phase := .accepted, publications := s.publications + 1 }
  | .prepared, .cancel => { s with phase := .cancelled }
  | _, _ => s

def Valid (s : Attempt) : Prop :=
  s.starts = (if s.phase = .prepared ∨ s.phase = .cancelled then 0 else 1) ∧
  s.publications = (if s.phase = .accepted then 1 else 0)

theorem step_valid (s : Attempt) (e : Event) (h : Valid s) : Valid (step s e) := by
  rcases s with ⟨phase, starts, publications⟩
  cases phase <;> cases e <;> simp_all [step, Valid]

theorem trace_valid (events : List Event) (s : Attempt) (h : Valid s) :
    Valid (events.foldl step s) := by
  induction events generalizing s with
  | nil => exact h
  | cons e es ih => exact ih (step s e) (step_valid s e h)

theorem no_repeat_execution_or_publication (events : List Event) :
    (events.foldl step ⟨.prepared, 0, 0⟩).starts ≤ 1 ∧
    (events.foldl step ⟨.prepared, 0, 0⟩).publications ≤ 1 := by
  have h := trace_valid events ⟨.prepared, 0, 0⟩ (by simp [Valid])
  unfold Valid at h
  constructor
  · rw [h.1]; split <;> omega
  · rw [h.2]; split <;> omega

theorem unknown_never_restarts (starts publications : Nat) (e : Event) :
    step ⟨.unknown, starts, publications⟩ e = ⟨.unknown, starts, publications⟩ := by
  cases e <;> rfl

theorem outage_keeps_computation (s : Attempt) : step s .controllerOutage = s := by
  rcases s with ⟨phase, starts, publications⟩
  cases phase <;> rfl

/-- A receipt is an authenticated fact supplied by the authority adapter, not
    an assertion of ownership or validity from the execution host. -/
structure StartGrant where
  job : Nat
  attempt : Nat
  boxEpoch : Nat
  policyRevision : Nat
  expires : Nat
  ownerTarget : Bool
  permitted : Bool
  deriving DecidableEq

def startAllowed (g : StartGrant) (job attempt epoch revision now : Nat)
    (privateJob deployment : Bool) : Bool :=
  g.permitted && decide (g.job = job ∧ g.attempt = attempt ∧ g.boxEpoch = epoch ∧
    revision ≤ g.policyRevision ∧ now < g.expires) &&
    (!(privateJob || deployment) || g.ownerTarget)

theorem private_requires_owner (g : StartGrant) (job attempt epoch revision now : Nat)
    (deployment : Bool) (h : g.ownerTarget = false) :
    startAllowed g job attempt epoch revision now true deployment = false := by
  simp [startAllowed, h]

theorem stale_policy_cannot_start (g : StartGrant) (job attempt epoch revision now : Nat)
    (privateJob deployment : Bool) (h : g.policyRevision < revision) :
    startAllowed g job attempt epoch revision now privateJob deployment = false := by
  have hn : ¬ revision ≤ g.policyRevision := by omega
  simp [startAllowed, hn]

theorem expired_cannot_start (g : StartGrant) (job attempt epoch revision now : Nat)
    (privateJob deployment : Bool) (h : g.expires ≤ now) :
    startAllowed g job attempt epoch revision now privateJob deployment = false := by
  have hn : ¬ now < g.expires := by omega
  simp [startAllowed, hn]

theorem another_attempt_cannot_start (g : StartGrant) (job attempt epoch revision now : Nat)
    (privateJob deployment : Bool) (h : g.attempt ≠ attempt) :
    startAllowed g job attempt epoch revision now privateJob deployment = false := by
  simp [startAllowed, h]

end CI
