/-! # Passwords: emergency access (docs/design/passwords.md, "Emergency access")

The rules each holder of a share keeps (core/passwords/src/emergency.rs, `MemoryHolder`), as a state
machine. A member names a grantee; the vault's key is split in two shares, each kept by a different
holder (the boxes, the users Worker). The grantee asks; each holder releases its share only after the
wait, by its own signed time; a refusal from the member ends the request for good; ending the grant
deletes the share.

What is proved, for one holder (and so for both):

* `released_after_wait`: a share is out only if it was asked for and the wait had passed, by that
  holder's evidence of time (the Worker's log time; for the boxes the second Roughtime answer's
  earliest bound past the first's latest by the wait).
* `refused_never_releases`: after a refusal that came before the release, the share never comes out.
* `key_needs_both_waits`: the key is whole only when both holders have released, so each waited.

Assumptions: the holders' signed times are true bounds on the time (the Roughtime and Worker
assumptions of storage.md), and a request or refusal reaching a holder was signed by the grantee's or a
member's device (the account chain's check, done before these rules run). No Mathlib. -/

namespace Passwords.Emergency

/-- What a holder knows of time. -/
inductive Time where
  /-- the Worker's log time -/
  | worker (t : Int)
  /-- a Roughtime answer: the time is no earlier than `earliest`, no later than `latest` -/
  | boxes (earliest latest : Int)
  deriving DecidableEq

def Time.valid : Time → Prop
  | .worker t => 0 < t
  | .boxes e l => 0 < e ∧ e ≤ l

/-- Whether at least `wait` passed from the request `a` to `now`. The boxes' slack cannot shorten it:
the second answer's earliest bound must pass the first's latest by the whole wait. -/
def waited (a now : Time) (wait : Int) : Prop :=
  match a, now with
  | .worker x, .worker y => wait ≤ y - x
  | .boxes _ l, .boxes e _ => wait ≤ e - l
  | _, _ => False

/-- One holder's state for one grant. `gone` is no grant (never made, or ended). -/
inductive Holder where
  | gone
  | idle
  | asked (at_ : Time)
  | released (at_ now : Time)
  /-- refused; `out` is whether the share had already been released -/
  | refused (out : Bool)

inductive Step (wait : Int) : Holder → Holder → Prop where
  | request (a : Time) : a.valid → Step wait .idle (.asked a)
  | release (a now : Time) : now.valid → waited a now wait → Step wait (.asked a) (.released a now)
  | refuseIdle : Step wait .idle (.refused false)
  | refuseAsked (a : Time) : Step wait (.asked a) (.refused false)
  | refuseOut (a now : Time) : Step wait (.released a now) (.refused true)
  | endGrant (h : Holder) : Step wait h .gone

inductive Reach (wait : Int) : Holder → Prop where
  | start : Reach wait .idle
  | step {h h' : Holder} : Reach wait h → Step wait h h' → Reach wait h'

/-- Only a valid time starts a wait. -/
theorem asked_valid {wait : Int} {h : Holder} (r : Reach wait h) :
    ∀ a, h = .asked a → a.valid := by
  induction r with
  | start => intro a e; cases e
  | step r s ih =>
    intro a e
    cases s with
    | request a' hv => cases e; exact hv
    | release _ _ _ _ => cases e
    | refuseIdle => cases e
    | refuseAsked _ => cases e
    | refuseOut _ _ => cases e
    | endGrant _ => cases e

/-- A share is out only if it was asked for and the wait had passed. -/
theorem released_after_wait {wait : Int} {h : Holder} (r : Reach wait h) :
    ∀ a now, h = .released a now → a.valid ∧ now.valid ∧ waited a now wait := by
  induction r with
  | start => intro a now e; cases e
  | step r s ih =>
    intro a now e
    cases s with
    | request a' hv => cases e
    | release a' now' hn hw => cases e; exact ⟨asked_valid r _ rfl, hn, hw⟩
    | refuseIdle => cases e
    | refuseAsked _ => cases e
    | refuseOut _ _ => cases e
    | endGrant _ => cases e


/-- After a refusal that came before the release, the share never comes out: from `refused false` a
holder only goes to `gone`. -/
theorem refused_never_releases {wait : Int} {h' : Holder} (s : Step wait (.refused false) h') :
    h' = .gone := by
  cases s with
  | endGrant _ => rfl

/-- Reaching a share that is out from a refused state is impossible: nothing steps from a refusal to a release. -/
theorem refusal_blocks_release {wait : Int} (a now : Time) (b : Bool) :
    ¬ Step wait (.refused b) (.released a now) := by
  intro s
  cases s

/-- A share released at some point, and refused after, stays `refused true` or goes `gone`: the member's
refusal cannot call back what is out, and nothing further comes out. -/
theorem refused_after_out {wait : Int} {h' : Holder} (s : Step wait (.refused true) h') : h' = .gone := by
  cases s with
  | endGrant _ => rfl

/-- The key is whole only when both holders have released; so each waited its own wait, by its own time. -/
theorem key_needs_both_waits {w₁ w₂ : Int} {h₁ h₂ : Holder} (r₁ : Reach w₁ h₁) (r₂ : Reach w₂ h₂) :
    ∀ a₁ n₁ a₂ n₂, h₁ = .released a₁ n₁ → h₂ = .released a₂ n₂ →
      waited a₁ n₁ w₁ ∧ waited a₂ n₂ w₂ := by
  intro a₁ n₁ a₂ n₂ e₁ e₂
  exact ⟨(released_after_wait r₁ a₁ n₁ e₁).2.2, (released_after_wait r₂ a₂ n₂ e₂).2.2⟩

/-- A boxes' wait cannot be met by the Worker's kind of time, nor the reverse. -/
theorem kinds_do_not_mix (t e l : Int) (w : Int) : ¬ waited (.worker t) (.boxes e l) w ∧ ¬ waited (.boxes e l) (.worker t) w := by
  simp [waited]

/-- The boxes' window cannot shorten the wait: with the first answer's latest bound `l` and the second's
earliest `e`, the wait has passed only if `e` is past `l` by the whole wait, whatever the windows' widths. -/
theorem boxes_window_cannot_shorten (e₀ l e l₂ : Int) (w : Int) (h : waited (.boxes e₀ l) (.boxes e l₂) w) :
    w ≤ e - l := h

end Passwords.Emergency
