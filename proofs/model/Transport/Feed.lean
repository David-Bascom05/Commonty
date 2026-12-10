set_option autoImplicit false
set_option relaxedAutoImplicit false
/-!
The live change feed's two rules (docs/design/feed.md; `core/feed`'s hub):
a box sends a signal of a space only to a device that follows it there and
that its records let read it at that moment (`Gate::may_read`, asked before
every signal), and a device the records drop hears nothing more.

The box's records are `reads`, the (device, space) pairs its newest account
chains and access records allow; a refresh replaces them whole, a revoke
takes a device out. A follow is taken only for a pair the records allow; a
change of a space goes to the followers of it the records still allow.

Proved here: every signal sent went to a device that followed that space
and that the records let read it when it was sent; and after a device is
revoked, no event short of the records naming it again sends it anything.
-/
namespace Transport.Feed

abbrev Dev := Nat
abbrev Space := Nat

structure St where
  /-- what the box's records let read, now -/
  reads : List (Dev × Space)
  /-- follows taken -/
  subs : List (Dev × Space)
  /-- signals sent, newest first -/
  sent : List (Dev × Space)

inductive Ev where
  /-- the records replaced whole (a newer chain, an access record) -/
  | refresh (r : List (Dev × Space))
  /-- a device taken out of its account -/
  | revoke (d : Dev)
  /-- a device asks to follow a space -/
  | follow (d : Dev) (s : Space)
  /-- a change stored in a space (here, or told by another box) -/
  | change (s : Space)
  /-- the two-second look at every follower -/
  | sweep

/-- the followers of `s` the records allow now: who a change of `s` reaches -/
def deliver (st : St) (s : Space) : List (Dev × Space) :=
  st.subs.filter (fun x => decide (x.2 = s) && decide (x ∈ st.reads))

def step (st : St) : Ev → St
  | .refresh r => { st with reads := r }
  | .revoke d => { st with reads := st.reads.filter (fun x => decide (x.1 ≠ d)),
                           subs := st.subs.filter (fun x => decide (x.1 ≠ d)) }
  | .follow d s => if (d, s) ∈ st.reads then { st with subs := (d, s) :: st.subs } else st
  | .change s => { st with sent := deliver st s ++ st.sent }
  | .sweep => { st with subs := st.subs.filter (fun x => decide (x ∈ st.reads)) }

def run (st : St) : List Ev → St
  | [] => st
  | e :: es => run (step st e) es

/-- A signal sent by a step went to a pair that followed and that the
records allowed at that moment. -/
theorem sent_allowed (st : St) (e : Ev) (x : Dev × Space) (h : x ∈ (step st e).sent) :
    x ∈ st.sent ∨ (x ∈ st.subs ∧ x ∈ st.reads) := by
  cases e with
  | refresh r => exact Or.inl h
  | revoke d => exact Or.inl h
  | follow d s =>
    by_cases hc : (d, s) ∈ st.reads
    · simp only [step, hc, ite_true] at h; exact Or.inl h
    · simp only [step, hc, ite_false] at h; exact Or.inl h
  | change s =>
    simp only [step, deliver, List.mem_append, List.mem_filter, Bool.and_eq_true,
      decide_eq_true_eq] at h
    rcases h with ⟨hs, _, hr⟩ | h
    · exact Or.inr ⟨hs, hr⟩
    · exact Or.inl h
  | sweep => exact Or.inl h

/-- A device learns signals only for spaces it can read: of the spaces it
follows, and only while the records allow it. -/
theorem only_readable (st : St) (e : Ev) (d : Dev) (s : Space)
    (h : (d, s) ∈ (step st e).sent) (fresh : (d, s) ∉ st.sent) :
    (d, s) ∈ st.reads ∧ (d, s) ∈ st.subs := by
  rcases sent_allowed st e (d, s) h with h | ⟨hs, hr⟩
  · exact absurd h fresh
  · exact ⟨hr, hs⟩

/-- an event that names `d` in the records again -/
def grants (d : Dev) : Ev → Prop
  | .refresh r => ∃ s, (d, s) ∈ r
  | _ => False

theorem revoked_stays (st : St) (e : Ev) (d : Dev)
    (h : ∀ s, (d, s) ∉ st.reads) (g : ¬ grants d e) : ∀ s, (d, s) ∉ (step st e).reads := by
  intro s hs
  cases e with
  | refresh r => exact g ⟨s, hs⟩
  | revoke d' =>
    simp only [step, List.mem_filter] at hs
    exact h s hs.1
  | follow d' s' =>
    by_cases hc : (d', s') ∈ st.reads
    · simp only [step, hc, ite_true] at hs; exact h s hs
    · simp only [step, hc, ite_false] at hs; exact h s hs
  | change s' => exact h s hs
  | sweep => exact h s hs

theorem revoke_drops (st : St) (d : Dev) : ∀ s, (d, s) ∉ (step st (.revoke d)).reads := by
  intro s hs
  simp only [step, List.mem_filter, decide_eq_true_eq] at hs
  exact hs.2 rfl

/-- Revocation stops signals: once the records drop a device, every later
run of events that does not name it again sends it nothing new. -/
theorem revoked_hears_nothing (d : Dev) :
    ∀ (es : List Ev) (st : St), (∀ s, (d, s) ∉ st.reads) → (∀ e ∈ es, ¬ grants d e) →
      ∀ s, (d, s) ∈ (run st es).sent → (d, s) ∈ st.sent := by
  intro es
  induction es with
  | nil => intro st _ _ s h; exact h
  | cons e es ih =>
    intro st hr hg s h
    have he : ¬ grants d e := hg e (List.mem_cons_self ..)
    have hrest : ∀ e' ∈ es, ¬ grants d e' := fun e' m => hg e' (List.mem_cons_of_mem _ m)
    have h1 := ih (step st e) (revoked_stays st e d hr he) hrest s h
    rcases sent_allowed st e (d, s) h1 with h2 | ⟨_, h3⟩
    · exact h2
    · exact absurd h3 (hr s)

/-- The same from the revoke itself. -/
theorem after_revoke (st : St) (d : Dev) (es : List Ev) (hg : ∀ e ∈ es, ¬ grants d e) (s : Space)
    (h : (d, s) ∈ (run st (.revoke d :: es)).sent) : (d, s) ∈ st.sent := by
  have := revoked_hears_nothing d es (step st (.revoke d)) (revoke_drops st d) hg s h
  exact this

end Transport.Feed
