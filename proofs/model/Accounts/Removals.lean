import Mathlib

/-!
Removing a vouched way, and the "Is this you?" hold (accounts.md, Losing things;
`accounts-core`'s `signin.rs`: `check_remove`, `completes`, `barred`, `check_add`,
`check_dispute`, `check_cancel`; the users Worker's `held.rs`).

One account: its root (the recovery key's), its listed ways, the vouched ones, the removals
asked (the way asked of, who asked, when, how long it waits, whether disputed) and the asks put
on hold from email. A removal is asked first. It completes by the root at once when someone
else asked, or by the one that asked once its wait is over, unless another vouched way disputed
it or that one is itself asked of. A way some removal is asked of adds nothing and asks nothing.
A held ask is completed by the root alone; while held, the way it would remove takes no step and
the way that asked adds, asks and completes nothing. The root completes at once only an ask a
vouched way made.
The root cancels any ask. A way removed takes the asks of it and the asks it made with it. The hold names an ask and changes nothing else. Contests, rotations and
sequence numbers are `Vouched`'s and `SignIn`'s and left out here.

* `gone_only_by_completion`: a way leaves the list only by a completion, by the root of someone
  else's ask, or by the one that asked, after its wait, not disputed, not barred, and the root
  alone for a held ask.
* `one_device_silences_none`: a way's ask removes nobody and leaves every way speaking.
* `device_completion_waits`: a completion by anyone but the root comes after the full wait, by
  the way that asked, and never of a disputed ask.
* `target_cannot_escape`: a way some removal is asked of adds no way, asks no removal and
  completes none.
* `held_decided_by_root`: a held ask is completed by the root alone.
* `hold_keeps_target_silent`: while its removal is held, the way it would remove takes no step.
* `hold_only_delays`: a hold changes neither the ways, nor the asks, nor the root; and any other
  step taken with holds is taken without them, so a hold never enables anything.
* `hold_never_unsuspends`: after a hold, every way asked of is still asked of.
* `held_asker_frozen`: while its ask is held, the way that asked adds, asks and completes nothing.
* `root_never_hurries`: before the wait is over the root completes only an ask a vouched way made.
* `target_disputes_nothing_of_its_own`: the way asked of disputes nothing of its own.
* `disputed_decided_by_root`, `dispute_removes_nothing`: a dispute removes nothing, and a
  disputed ask is completed by the root alone. So ways a target added before the ask, disputing
  or setting the address, at worst leave the ask to the recovery key; they never remove a way.
-/

set_option linter.unusedSectionVars false

namespace Accounts.Removals

open Classical

variable {K : Type}

structure Ask (K : Type) where
  key : K
  by_ : K
  since : ℕ
  wait : ℕ
  /-- asked by the root or an unvouched way: a vouched way's step cancels it -/
  contestable : Bool
  disputed : Bool

structure St (K : Type) where
  root : K
  ways : List K
  vouched : List K
  pending : List (Ask K)
  held : List (K × K × ℕ)

def day : ℕ := 86400
def week : ℕ := 604800

def Speaks (s : St K) (b : K) : Prop := b = s.root ∨ b ∈ s.ways
def Held (s : St K) (q : Ask K) : Prop := (q.key, q.by_, q.since) ∈ s.held
def AskedOf (s : St K) (b : K) : Prop := ∃ q ∈ s.pending, q.key = b
def HeldTarget (s : St K) (b : K) : Prop := ∃ q ∈ s.pending, q.key = b ∧ Held s q
def HeldAsker (s : St K) (b : K) : Prop := ∃ q ∈ s.pending, q.by_ = b ∧ Held s q
def Barred (s : St K) (b : K) : Prop := AskedOf s b ∨ ∃ q ∈ s.pending, q.by_ = b ∧ q.disputed = true
def Completes (s : St K) (p : Ask K) (b : K) (a : ℕ) : Prop :=
  (b = s.root ∧ p.by_ ≠ s.root ∧ p.contestable = false) ∨
    (b = p.by_ ∧ p.disputed = false ∧ p.since + p.wait ≤ a ∧ ¬ Barred s b)

inductive Ev (K : Type) where
  | add (by_ k : K)
  | ask (by_ k : K) (at_ : ℕ)
  | complete (by_ k : K) (at_ : ℕ)
  | dispute (by_ k : K)
  | cancel (by_ k : K)
  /-- the email link's button: the ask of `k` by `by_` at `since` -/
  | hold (k by_ : K) (since : ℕ)

/-- who signs a step; a hold is no one's -/
def Ev.actor : Ev K → Option K
  | .add b _ => some b
  | .ask b _ _ => some b
  | .complete b _ _ => some b
  | .dispute b _ => some b
  | .cancel b _ => some b
  | .hold _ _ _ => none

inductive Step : St K → Ev K → St K → Prop
  | add {s : St K} {b k : K} :
      Speaks s b → ¬ AskedOf s b → ¬ HeldTarget s b → ¬ HeldAsker s b → k ∉ s.ways →
      Step s (.add b k) { s with ways := k :: s.ways }
  | ask {s : St K} {b k : K} {a : ℕ} :
      Speaks s b → k ∈ s.vouched → k ∈ s.ways → k ≠ b → ¬ AskedOf s k → ¬ Barred s b →
      ¬ HeldTarget s b → ¬ HeldAsker s b →
      Step s (.ask b k a)
        { s with pending := ⟨k, b, a, if b ∈ s.vouched then day else week,
                              decide (b ∉ s.vouched), false⟩ :: s.pending }
  | complete {s : St K} {b k : K} {a : ℕ} {p : Ask K} :
      p ∈ s.pending → p.key = k → Completes s p b a → ¬ HeldTarget s b → (b ≠ s.root → ¬ HeldAsker s b) →
      (∀ q ∈ s.pending, q.key = k → Held s q → b = s.root) →
      Step s (.complete b k a)
        { s with ways := s.ways.filter (· ≠ k),
                 pending := s.pending.filter (fun q => q.key ≠ k ∧ q.by_ ≠ k) }
  | dispute {s : St K} {b k : K} {p : Ask K} :
      b ∈ s.vouched → b ∈ s.ways → ¬ HeldTarget s b → p ∈ s.pending → p.key = k →
      p.by_ ≠ b → p.by_ ≠ s.root → k ≠ b →
      Step s (.dispute b k)
        { s with pending := s.pending.map (fun q => if q.key = k then { q with disputed := true } else q) }
  | cancel {s : St K} {k : K} :
      Step s (.cancel s.root k) { s with pending := s.pending.filter (·.key ≠ k) }
  | hold {s : St K} {p : Ask K} :
      p ∈ s.pending → p.by_ ≠ s.root →
      Step s (.hold p.key p.by_ p.since) { s with held := (p.key, p.by_, p.since) :: s.held }

theorem gone_only_by_completion {s s' : St K} {e : Ev K} {x : K} (h : Step s e s')
    (hx : x ∈ s.ways) (hx' : x ∉ s'.ways) :
    ∃ b a, e = .complete b x a ∧ ∃ p ∈ s.pending, p.key = x ∧ Completes s p b a ∧
      (∀ q ∈ s.pending, q.key = x → Held s q → b = s.root) := by
  cases h with
  | add => exact absurd (List.mem_cons_of_mem _ hx) hx'
  | ask => exact absurd hx hx'
  | @complete b k a p hp hk hc _ _ hh =>
    have hxk : x = k := by
      by_contra hne
      exact hx' (List.mem_filter.mpr ⟨hx, by simpa using hne⟩)
    subst hxk
    exact ⟨b, a, rfl, p, hp, hk, hc, hh⟩
  | dispute => exact absurd hx hx'
  | cancel => exact absurd hx hx'
  | hold => exact absurd hx hx'

theorem one_device_silences_none {s s' : St K} {d k : K} {a : ℕ} (h : Step s (.ask d k a) s') :
    s'.ways = s.ways ∧ s'.root = s.root ∧ ∀ y, Speaks s y → Speaks s' y := by
  cases h
  exact ⟨rfl, rfl, fun _ hy => hy⟩

theorem device_completion_waits {s : St K} {p : Ask K} {b : K} {a : ℕ}
    (hc : Completes s p b a) (hb : b ≠ s.root) :
    b = p.by_ ∧ p.disputed = false ∧ p.since + p.wait ≤ a := by
  rcases hc with ⟨hr, _, _⟩ | ⟨h1, h2, h3, _⟩
  · exact absurd hr hb
  · exact ⟨h1, h2, h3⟩

/-- An ask by a vouched way waits a full day before its asker may complete it. -/
theorem vouched_ask_waits_a_day {s s' : St K} {d k : K} {a : ℕ} (h : Step s (.ask d k a) s')
    (hd : d ∈ s.vouched) : ∃ p ∈ s'.pending, p.key = k ∧ p.by_ = d ∧ p.since = a ∧ p.wait = day := by
  cases h
  exact ⟨_, List.mem_cons_self .., rfl, rfl, rfl, by simp [hd]⟩

theorem target_cannot_escape {s s' : St K} {t : K} {e : Ev K} (hasked : AskedOf s t)
    (ht : t ≠ s.root) (h : Step s e s') :
    (∀ k, e ≠ .add t k) ∧ (∀ k a, e ≠ .ask t k a) ∧ (∀ k a, e ≠ .complete t k a) := by
  refine ⟨?_, ?_, ?_⟩
  · rintro k rfl
    cases h with
    | add _ hna => exact hna hasked
  · rintro k a rfl
    cases h with
    | ask _ _ _ _ _ hb => exact hb (Or.inl hasked)
  · rintro k a rfl
    cases h with
    | complete _ _ hc =>
      rcases hc with ⟨hr, _, _⟩ | ⟨_, _, _, hb⟩
      · exact ht hr
      · exact hb (Or.inl hasked)

theorem held_decided_by_root {s s' : St K} {p : Ask K} {b : K} {a : ℕ}
    (hp : p ∈ s.pending) (hh : Held s p) (h : Step s (.complete b p.key a) s') : b = s.root := by
  cases h with
  | complete _ _ _ _ _ hall => exact hall p hp rfl hh

theorem hold_keeps_target_silent {s s' : St K} {t : K} {e : Ev K} (hheld : HeldTarget s t)
    (h : Step s e s') (ha : e.actor = some t) (hr : t ≠ s.root) : False := by
  cases h with
  | add _ _ hnh => simp [Ev.actor] at ha; exact hnh (ha ▸ hheld)
  | ask _ _ _ _ _ _ hnh => simp [Ev.actor] at ha; exact hnh (ha ▸ hheld)
  | complete _ _ _ hnh => simp [Ev.actor] at ha; exact hnh (ha ▸ hheld)
  | dispute _ _ hnh => simp [Ev.actor] at ha; exact hnh (ha ▸ hheld)
  | cancel => simp [Ev.actor] at ha; exact hr ha.symm
  | hold => simp [Ev.actor] at ha

/-- the same account with nothing on hold -/
def unheld (s : St K) : St K := { s with held := [] }

theorem hold_only_delays {s s' : St K} {e : Ev K} (h : Step s e s') :
    (∀ k b n, e = .hold k b n → s'.ways = s.ways ∧ s'.pending = s.pending ∧ s'.root = s.root ∧
      s'.vouched = s.vouched) ∧
    ((∀ k b n, e ≠ .hold k b n) → Step (unheld s) e (unheld s')) := by
  refine ⟨?_, ?_⟩
  · intro k b n he
    cases h <;> first | (exact ⟨rfl, rfl, rfl, rfl⟩) | (simp at he)
  · intro hne
    have nh : ∀ b, ¬ HeldTarget (unheld s) b := by
      rintro b ⟨q, _, _, hq⟩; simp [Held, unheld] at hq
    have na : ∀ b, ¬ HeldAsker (unheld s) b := by
      rintro b ⟨q, _, _, hq⟩; simp [Held, unheld] at hq
    cases h with
    | add hs ha _ _ hk => exact Step.add hs ha (nh _) (na _) hk
    | ask hs hv hw hkb hk hb _ _ => exact Step.ask hs hv hw hkb hk hb (nh _) (na _)
    | complete hp hk hc _ _ _ =>
      refine Step.complete (s := unheld s) hp hk hc (nh _) (fun _ => na _) ?_
      intro q _ _ hq; simp [Held, unheld] at hq
    | dispute hv hw _ hp hk hb hr hkb => exact Step.dispute hv hw (nh _) hp hk hb hr hkb
    | cancel => exact Step.cancel
    | hold => exact absurd rfl (hne _ _ _)

theorem hold_never_unsuspends {s s' : St K} {k b : K} {n : ℕ} (h : Step s (.hold k b n) s')
    {t : K} (ht : AskedOf s t) : AskedOf s' t := by
  cases h
  exact ht

/-- The root completes at once only an ask a vouched way made: never one it or an unvouched
way made, so the old key cannot add a way, have it ask, and skip the week. -/
theorem root_never_hurries {s : St K} {p : Ask K} {a : ℕ} (hc : Completes s p s.root a)
    (hn : ¬ (p.since + p.wait ≤ a)) : p.contestable = false ∧ p.by_ ≠ s.root := by
  rcases hc with ⟨-, h1, h2⟩ | ⟨-, -, h3, -⟩
  · exact ⟨h2, h1⟩
  · exact absurd h3 hn

/-- While an ask is held, the way that asked adds nothing, asks nothing and completes nothing. -/
theorem held_asker_frozen {s s' : St K} {b : K} {e : Ev K} (hheld : HeldAsker s b)
    (hr : b ≠ s.root) (h : Step s e s') :
    (∀ k, e ≠ .add b k) ∧ (∀ k a, e ≠ .ask b k a) ∧ (∀ k a, e ≠ .complete b k a) := by
  refine ⟨?_, ?_, ?_⟩
  · rintro k rfl; cases h with | add _ _ _ hna => exact hna hheld
  · rintro k a rfl; cases h with | ask _ _ _ _ _ _ _ hna => exact hna hheld
  · rintro k a rfl; cases h with | complete _ _ _ _ hna => exact hna hr hheld

/-- The worst a dispute or a hold does is leave the ask to the root: a disputed ask is completed
by the root alone, and so is a held one (`held_decided_by_root`); neither ever removes a way. -/
theorem disputed_decided_by_root {s : St K} {p : Ask K} {b : K} {a : ℕ}
    (hc : Completes s p b a) (hd : p.disputed = true) : b = s.root := by
  rcases hc with ⟨hr, -, -⟩ | ⟨-, h, -, -⟩
  · exact hr
  · rw [hd] at h; cases h

theorem dispute_removes_nothing {s s' : St K} {b k : K} (h : Step s (.dispute b k) s') :
    s'.ways = s.ways ∧ s'.root = s.root := by
  cases h; exact ⟨rfl, rfl⟩

/-- The one asked of disputes nothing of its own. -/
theorem target_disputes_nothing_of_its_own {s s' : St K} {b : K} (h : Step s (.dispute b b) s') :
    False := by
  cases h with | dispute _ _ _ _ _ _ _ hkb => exact hkb rfl

end Accounts.Removals
