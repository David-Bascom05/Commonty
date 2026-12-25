import Mathlib

/-!
Temporary devices (device-backups.md, Signing in on a blank machine; `signin.rs`: `TEMPORARY`,
`may`, `check_remove`, `expire`, and the users Worker's `signin::expire` before every record and
request).

The Commonty USB signs in as a temporary way: added by a way that may grant, never vouched for,
holding only the use power, removing itself at once, and gone by itself a day of log time
(`life`) after it was added. The users Worker drops expired temporary ways before every record
at that record's log time, and a replay does the same, so every step happens at a time `t` on a
state already expired at `t` (`stepAt`). An account is abstracted to its listed ways, the
removed keys, the vouched ways, and when each temporary way goes.

Adversary: any events in any order at any times, by any key.

* `temporary_only_uses`: a temporary way's step that asks for any power but use is refused.
* `temporary_never_vouched`: no temporary way is ever vouched for.
* `leave_at_once`: a temporary way's own removal is taken, and after it the way is gone.
* `expired_gone`: after a step at time `t`, every temporary way still listed goes after `t`;
  one whose time came is listed no more and is kept as removed.
* `removed_stays_out`: a removed key is never listed again.
* `listed_less_than_a_day`: with log times only going forward (`Fresh`, kept by every step
  from an empty account), a temporary way listed after a step at time `t` goes after `t` and
  no later than `t + life`: it is never in for more than a day.
-/

set_option linter.unusedSectionVars false

namespace Accounts.Temporary

/-- a day, in seconds of log time (`TEMPORARY_LIFE`) -/
def life : ℕ := 24 * 3600

inductive Power where
  | use | signIn | contest | dispute | remove | grant | redirect | witness

structure Acct (K : Type) where
  ways : Set K
  removed : Set K
  vouched : Set K
  /-- when each temporary way goes, in log time -/
  goes : K → Option ℕ

variable {K : Type} [DecidableEq K]

def Temp (a : Acct K) (k : K) : Prop := k ∈ a.ways ∧ a.goes k ≠ none

inductive Ev (K : Type) where
  /-- `by_` adds `k`, temporary or not -/
  | add (by_ k : K) (temp : Bool)
  /-- `by_` removes `k` -/
  | remove (by_ k : K)
  /-- `by_` signs a step asking `p` -/
  | act (by_ : K) (p : Power)

/-- `may`'s temporary row, before the rest of the table: a temporary way uses and nothing else -/
def MayTemp (a : Acct K) (by_ : K) (p : Power) : Prop := Temp a by_ → p = .use

def Allowed (a : Acct K) : Ev K → Prop
  | .add by_ k _ => by_ ∈ a.ways ∧ MayTemp a by_ .grant ∧ k ∉ a.ways ∧ k ∉ a.removed
  | .remove by_ k => by_ ∈ a.ways ∧ k ∈ a.ways ∧ ((k = by_ ∧ Temp a k) ∨ (k ≠ by_ ∧ MayTemp a by_ .remove))
  | .act by_ p => by_ ∈ a.ways ∧ MayTemp a by_ p

open Classical in
noncomputable def effect (a : Acct K) (t : ℕ) : Ev K → Acct K
  | .add by_ k temp =>
    { ways := insert k a.ways
      removed := a.removed
      vouched := if temp then a.vouched else if by_ ∈ a.vouched then insert k a.vouched else a.vouched
      goes := fun x => if x = k then (if temp then some (t + life) else none) else a.goes x }
  | .remove _ k =>
    { ways := a.ways \ {k}, removed := insert k a.removed, vouched := a.vouched \ {k}
      goes := fun x => if x = k then none else a.goes x }
  | .act _ _ => a

/-- its time came by `t` -/
def Gone (a : Acct K) (t : ℕ) (x : K) : Prop := ∃ u, a.goes x = some u ∧ u ≤ t

open Classical in
/-- every temporary way whose time came by `t` goes, kept as removed (`signin::expire`) -/
noncomputable def expire (a : Acct K) (t : ℕ) : Acct K :=
  { ways := {x | x ∈ a.ways ∧ ¬ Gone a t x}
    removed := a.removed ∪ {x | x ∈ a.ways ∧ Gone a t x}
    vouched := a.vouched
    goes := fun x => if Gone a t x then none else a.goes x }

open Classical in
/-- one record at log time `t`: expired first, then taken if allowed -/
noncomputable def stepAt (a : Acct K) (t : ℕ) (e : Ev K) : Acct K :=
  if Allowed (expire a t) e then effect (expire a t) t e else expire a t

theorem temporary_only_uses (a : Acct K) (k : K) (p : Power) (h : Temp a k)
    (hp : p ≠ .use) : ¬ Allowed a (.act k p) := fun ⟨_, hm⟩ => hp (hm h)

/-- What every reachable account keeps: a temporary way is listed and never vouched for; a
vouched way is listed; a listed way is no removed key. -/
def Inv (a : Acct K) : Prop :=
  (∀ k, a.goes k ≠ none → k ∈ a.ways ∧ k ∉ a.vouched) ∧ (∀ k ∈ a.vouched, k ∈ a.ways) ∧
    (∀ k ∈ a.ways, k ∉ a.removed)

open Classical in
theorem goes_expire (a : Acct K) (t : ℕ) (x : K) :
    (expire a t).goes x = if Gone a t x then none else a.goes x := rfl

theorem inv_expire (a : Acct K) (t : ℕ) (h : Inv a) : Inv (expire a t) := by
  classical
  refine ⟨fun k hk => ?_, fun k hk => ?_, fun k hk => ?_⟩
  · rw [goes_expire] at hk
    by_cases hg : Gone a t k
    · rw [if_pos hg] at hk; exact absurd rfl hk
    · rw [if_neg hg] at hk
      exact ⟨⟨(h.1 k hk).1, hg⟩, (h.1 k hk).2⟩
  · have hv : k ∈ a.vouched := hk
    refine ⟨h.2.1 k hv, fun hg => ?_⟩
    obtain ⟨u, hu, -⟩ := hg
    exact (h.1 k (by rw [hu]; exact Option.some_ne_none u)).2 hv
  · obtain ⟨hw, hg⟩ := hk
    rintro (hr | ⟨-, hg'⟩)
    · exact h.2.2 k hw hr
    · exact hg hg'

theorem inv_effect (a : Acct K) (t : ℕ) (e : Ev K) (h : Inv a) (ha : Allowed a e) :
    Inv (effect a t e) := by
  classical
  cases e with
  | add by_ k temp =>
    obtain ⟨_, _, hk, hkr⟩ := ha
    have hkv : k ∉ a.vouched := fun hv => hk (h.2.1 k hv)
    refine ⟨fun x hx => ?_, fun x hx => ?_, fun x hx => ?_⟩
    · simp only [effect] at hx ⊢
      by_cases hxk : x = k
      · subst hxk
        refine ⟨Set.mem_insert _ _, ?_⟩
        cases temp
        · simp at hx
        · simpa using hkv
      · rw [if_neg hxk] at hx
        have := h.1 x hx
        refine ⟨Set.mem_insert_of_mem _ this.1, ?_⟩
        cases temp
        · simp only [Bool.false_eq_true, ↓reduceIte]
          by_cases hb : by_ ∈ a.vouched
          · rw [if_pos hb]; exact fun hm => (Set.mem_insert_iff.mp hm).elim hxk this.2
          · rw [if_neg hb]; exact this.2
        · simpa using this.2
    · simp only [effect] at hx ⊢
      cases temp
      · simp only [Bool.false_eq_true, ↓reduceIte] at hx
        by_cases hb : by_ ∈ a.vouched
        · rw [if_pos hb] at hx
          rcases Set.mem_insert_iff.mp hx with rfl | hx
          · exact Set.mem_insert _ _
          · exact Set.mem_insert_of_mem _ (h.2.1 x hx)
        · rw [if_neg hb] at hx; exact Set.mem_insert_of_mem _ (h.2.1 x hx)
      · simp only [↓reduceIte] at hx; exact Set.mem_insert_of_mem _ (h.2.1 x hx)
    · simp only [effect, Set.mem_insert_iff] at hx ⊢
      rcases hx with rfl | hx
      · exact hkr
      · exact h.2.2 x hx
  | remove by_ k =>
    refine ⟨fun x hx => ?_, fun x hx => ?_, fun x hx => ?_⟩
    · simp only [effect] at hx ⊢
      by_cases hxk : x = k
      · rw [if_pos hxk] at hx; exact absurd rfl hx
      · rw [if_neg hxk] at hx
        have := h.1 x hx
        exact ⟨⟨this.1, hxk⟩, fun hm => this.2 hm.1⟩
    · simp only [effect, Set.mem_diff, Set.mem_singleton_iff] at hx ⊢
      exact ⟨h.2.1 x hx.1, hx.2⟩
    · simp only [effect, Set.mem_diff, Set.mem_singleton_iff, Set.mem_insert_iff] at hx ⊢
      exact fun hm => hm.elim hx.2 (h.2.2 x hx.1)
  | act _ _ => exact h

theorem inv_stepAt (a : Acct K) (t : ℕ) (e : Ev K) (h : Inv a) : Inv (stepAt a t e) := by
  classical
  unfold stepAt
  have he := inv_expire a t h
  by_cases ha : Allowed (expire a t) e
  · rw [if_pos ha]; exact inv_effect _ t e he ha
  · rw [if_neg ha]; exact he

noncomputable def run (a : Acct K) : List (ℕ × Ev K) → Acct K
  | [] => a
  | (t, e) :: es => run (stepAt a t e) es

theorem inv_run (a : Acct K) (es : List (ℕ × Ev K)) (h : Inv a) : Inv (run a es) := by
  induction es generalizing a with
  | nil => exact h
  | cons e es ih => exact ih _ (inv_stepAt a e.1 e.2 h)

theorem temporary_never_vouched (a : Acct K) (es : List (ℕ × Ev K)) (h : Inv a) (k : K)
    (hk : Temp (run a es) k) : k ∉ (run a es).vouched :=
  ((inv_run a es h).1 k hk.2).2

theorem leave_at_once (a : Acct K) (k : K) (t : ℕ) (hk : Temp a k) :
    Allowed a (.remove k k) ∧ k ∉ (effect a t (.remove k k)).ways ∧
      k ∈ (effect a t (.remove k k)).removed := by
  refine ⟨⟨hk.1, hk.1, Or.inl ⟨rfl, hk⟩⟩, ?_, ?_⟩
  · simp [effect]
  · simp [effect]

/-- after expiring at `t`, what is left goes after `t` -/
theorem expire_after (a : Acct K) (t : ℕ) (x : K) (hx : (expire a t).goes x ≠ none) :
    ∃ u, (expire a t).goes x = some u ∧ t < u := by
  classical
  rw [goes_expire] at hx ⊢
  by_cases hg : Gone a t x
  · rw [if_pos hg] at hx; exact absurd rfl hx
  · rw [if_neg hg] at hx ⊢
    obtain ⟨u, hu⟩ := Option.ne_none_iff_exists'.mp hx
    exact ⟨u, hu, lt_of_not_ge fun hle => hg ⟨u, hu, hle⟩⟩

theorem expired_gone (a : Acct K) (t : ℕ) (e : Ev K) (k : K) :
    ((stepAt a t e).goes k ≠ none → ∃ u, (stepAt a t e).goes k = some u ∧ t < u) ∧
      (∀ u, a.goes k = some u → u ≤ t → k ∈ a.ways →
        k ∉ (stepAt a t e).ways ∧ k ∈ (stepAt a t e).removed) := by
  classical
  refine ⟨fun hk => ?_, fun u hu hle hw => ?_⟩
  · unfold stepAt at hk ⊢
    by_cases ha : Allowed (expire a t) e
    · rw [if_pos ha] at hk ⊢
      cases e with
      | add by_ x temp =>
        simp only [effect] at hk ⊢
        by_cases hkx : k = x
        · rw [if_pos hkx] at hk ⊢
          cases temp
          · exact absurd rfl hk
          · exact ⟨t + life, rfl, by simp [life]⟩
        · rw [if_neg hkx] at hk ⊢; exact expire_after a t k hk
      | remove by_ x =>
        simp only [effect] at hk ⊢
        by_cases hkx : k = x
        · rw [if_pos hkx] at hk; exact absurd rfl hk
        · rw [if_neg hkx] at hk ⊢; exact expire_after a t k hk
      | act _ _ => exact expire_after a t k hk
    · rw [if_neg ha] at hk ⊢; exact expire_after a t k hk
  · have hg : Gone a t k := ⟨u, hu, hle⟩
    have h1 : k ∉ (expire a t).ways := fun hm => hm.2 hg
    have h2 : k ∈ (expire a t).removed := Or.inr ⟨hw, hg⟩
    unfold stepAt
    by_cases ha : Allowed (expire a t) e
    · rw [if_pos ha]
      cases e with
      | add by_ x temp =>
        have hkx : k ≠ x := fun h => ha.2.2.2 (h ▸ h2)
        simp only [effect, Set.mem_insert_iff]
        exact ⟨fun hm => hm.elim hkx h1, h2⟩
      | remove by_ x =>
        simp only [effect, Set.mem_diff, Set.mem_insert_iff]
        exact ⟨fun hm => h1 hm.1, Or.inr h2⟩
      | act _ _ => exact ⟨h1, h2⟩
    · rw [if_neg ha]; exact ⟨h1, h2⟩

theorem removed_grows (a : Acct K) (t : ℕ) (e : Ev K) : a.removed ⊆ (stepAt a t e).removed := by
  classical
  have hx : a.removed ⊆ (expire a t).removed := fun x hx => Or.inl hx
  intro x hxa
  unfold stepAt
  by_cases ha : Allowed (expire a t) e
  · rw [if_pos ha]
    cases e with
    | add _ _ _ => exact hx hxa
    | remove _ _ => exact Set.mem_insert_of_mem _ (hx hxa)
    | act _ _ => exact hx hxa
  · rw [if_neg ha]; exact hx hxa

theorem removed_stays_out (a : Acct K) (es : List (ℕ × Ev K)) (h : Inv a) (k : K)
    (hk : k ∈ a.removed) : k ∉ (run a es).ways := by
  induction es generalizing a with
  | nil => exact fun hw => h.2.2 k hw hk
  | cons e es ih => exact ih _ (inv_stepAt a e.1 e.2 h) (removed_grows a e.1 e.2 hk)

/-- Every temporary way listed goes no later than `life` after `now`, the last step's time. -/
def Fresh (a : Acct K) (now : ℕ) : Prop := ∀ k u, a.goes k = some u → u ≤ now + life

theorem fresh_expire (a : Acct K) (now t : ℕ) (h : Fresh a now) (ht : now ≤ t) :
    Fresh (expire a t) t := by
  classical
  intro k u hu
  rw [goes_expire] at hu
  by_cases hg : Gone a t k
  · rw [if_pos hg] at hu; exact absurd hu (by simp)
  · rw [if_neg hg] at hu; exact le_trans (h k u hu) (by omega)

/-- Log time only goes forward: a step at `t ≥ now` keeps it. -/
theorem fresh_stepAt (a : Acct K) (now t : ℕ) (e : Ev K) (h : Fresh a now) (ht : now ≤ t) :
    Fresh (stepAt a t e) t := by
  classical
  have hexp := fresh_expire a now t h ht
  intro k u hu
  unfold stepAt at hu
  by_cases ha : Allowed (expire a t) e
  · rw [if_pos ha] at hu
    cases e with
    | add by_ x temp =>
      simp only [effect] at hu
      by_cases hkx : k = x
      · rw [if_pos hkx] at hu
        cases temp
        · simp at hu
        · simp only [↓reduceIte, Option.some.injEq] at hu; omega
      · rw [if_neg hkx] at hu; exact hexp k u hu
    | remove by_ x =>
      simp only [effect] at hu
      by_cases hkx : k = x
      · rw [if_pos hkx] at hu; simp at hu
      · rw [if_neg hkx] at hu; exact hexp k u hu
    | act _ _ => exact hexp k u hu
  · rw [if_neg ha] at hu; exact hexp k u hu

/-- An empty account is fresh. -/
theorem fresh_empty : Fresh (⟨∅, ∅, ∅, fun _ => none⟩ : Acct K) 0 := fun _ _ h => by simp at h

theorem listed_less_than_a_day (a : Acct K) (now t : ℕ) (e : Ev K) (h : Fresh a now)
    (ht : now ≤ t) (k : K) (hk : Temp (stepAt a t e) k) :
    ∃ u, (stepAt a t e).goes k = some u ∧ t < u ∧ u ≤ t + life := by
  obtain ⟨u, hu, hlt⟩ := (expired_gone a t e k).1 hk.2
  exact ⟨u, hu, hlt, fresh_stepAt a now t e h ht k u hu⟩

end Accounts.Temporary
