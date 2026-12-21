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
removed keys, the vouched ways, and each temporary way's time to go.

Adversary: any events in any order at any times, by any key.

* `temporary_only_uses`: a temporary way's step that asks for any power but use is refused.
* `temporary_never_vouched`: no temporary way is ever vouched for.
* `leave_at_once`: a temporary way's own removal is taken, and after it the way is gone.
* `expired_gone`: after a step at time `t`, every temporary way still listed goes after `t`;
  one whose time came is listed no more and is kept as removed.
* `removed_stays_out`: a removed key is never listed again.
* `listed_less_than_a_day`: in a run from an empty account, a temporary way listed after a step
  at time `t` was added less than `life` before `t`.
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
  /-- each temporary way's log time to go -/
  until : K → Option ℕ

variable {K : Type} [DecidableEq K]

def Temp (a : Acct K) (k : K) : Prop := k ∈ a.ways ∧ a.until k ≠ none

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
      until := fun x => if x = k then (if temp then some (t + life) else none) else a.until x }
  | .remove _ k =>
    { ways := a.ways \ {k}, removed := insert k a.removed, vouched := a.vouched \ {k}
      until := fun x => if x = k then none else a.until x }
  | .act _ _ => a

open Classical in
/-- every temporary way whose time came by `t` goes, kept as removed (`signin::expire`) -/
noncomputable def expire (a : Acct K) (t : ℕ) : Acct K :=
  let gone := fun x => ∃ u, a.until x = some u ∧ u ≤ t
  { ways := {x | x ∈ a.ways ∧ ¬ gone x}
    removed := a.removed ∪ {x | x ∈ a.ways ∧ gone x}
    vouched := a.vouched
    until := fun x => if gone x then none else a.until x }

open Classical in
/-- one record at log time `t`: expired first, then taken if allowed -/
noncomputable def stepAt (a : Acct K) (t : ℕ) (e : Ev K) : Acct K :=
  let b := expire a t
  if Allowed b e then effect b t e else b

theorem temporary_only_uses (a : Acct K) (k : K) (p : Power) (h : Temp a k)
    (hp : p ≠ .use) : ¬ Allowed a (.act k p) := fun ⟨_, hm⟩ => hp (hm h)

/-- What every reachable account keeps: a temporary way is listed and never vouched for;
a vouched or listed way is no removed key. -/
def Inv (a : Acct K) : Prop :=
  (∀ k, a.until k ≠ none → k ∈ a.ways ∧ k ∉ a.vouched) ∧ (∀ k ∈ a.ways, k ∉ a.removed)

theorem inv_expire (a : Acct K) (t : ℕ) (h : Inv a) : Inv (expire a t) := by
  classical
  refine ⟨fun k hk => ?_, fun k hk => ?_⟩
  · simp only [expire] at hk ⊢
    split_ifs at hk with hg
    · exact absurd rfl hk
    · exact ⟨⟨(h.1 k hk).1, hg⟩, (h.1 k hk).2⟩
  · simp only [expire, Set.mem_setOf_eq, Set.mem_union, not_or] at hk ⊢
    exact ⟨h.2 k hk.1, fun h' => hk.2 h'.2⟩

theorem inv_effect (a : Acct K) (t : ℕ) (e : Ev K) (h : Inv a) (ha : Allowed a e) :
    Inv (effect a t e) := by
  classical
  cases e with
  | add by_ k temp =>
    obtain ⟨_, _, hk, hkr⟩ := ha
    refine ⟨fun x hx => ?_, fun x hx => ?_⟩
    · simp only [effect] at hx ⊢
      by_cases hxk : x = k
      · subst hxk
        cases temp
        · simp at hx
        · simp
      · rw [if_neg hxk] at hx
        have := h.1 x hx
        refine ⟨Set.mem_insert_of_mem _ this.1, ?_⟩
        cases temp
        · simp only [Bool.false_eq_true, ↓reduceIte]
          split_ifs
          · exact fun hm => (Set.mem_insert_iff.mp hm).elim hxk this.2
          · exact this.2
        · simpa using this.2
    · simp only [effect, Set.mem_insert_iff] at hx ⊢
      rcases hx with rfl | hx
      · exact hkr
      · exact h.2 x hx
  | remove by_ k =>
    refine ⟨fun x hx => ?_, fun x hx => ?_⟩
    · simp only [effect] at hx ⊢
      by_cases hxk : x = k
      · rw [if_pos hxk] at hx; exact absurd rfl hx
      · rw [if_neg hxk] at hx
        have := h.1 x hx
        exact ⟨⟨this.1, hxk⟩, fun hm => this.2 hm.1⟩
    · simp only [effect, Set.mem_diff, Set.mem_singleton_iff, Set.mem_insert_iff] at hx ⊢
      exact fun hm => hm.elim hx.2 (h.2 x hx.1)
  | act _ _ => exact h

theorem inv_stepAt (a : Acct K) (t : ℕ) (e : Ev K) (h : Inv a) : Inv (stepAt a t e) := by
  classical
  unfold stepAt
  have he := inv_expire a t h
  split_ifs with ha
  · exact inv_effect _ t e he ha
  · exact he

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

theorem expired_gone (a : Acct K) (t : ℕ) (e : Ev K) (k : K) :
    ((stepAt a t e).until k ≠ none → ∃ u, (stepAt a t e).until k = some u ∧ t < u) ∧
      (∀ u, a.until k = some u → u ≤ t → k ∈ a.ways → k ∉ (stepAt a t e).ways ∧ k ∈ (stepAt a t e).removed) := by
  classical
  have hexp : ∀ x, (expire a t).until x ≠ none → ∃ u, (expire a t).until x = some u ∧ t < u := by
    intro x hx
    simp only [expire] at hx ⊢
    split_ifs at hx ⊢ with hg
    · exact absurd rfl hx
    · obtain ⟨u, hu⟩ := Option.ne_none_iff_exists'.mp hx
      exact ⟨u, hu, lt_of_not_ge fun hle => hg ⟨u, hu, hle⟩⟩
  have hgone : ∀ u, a.until k = some u → u ≤ t → k ∈ a.ways →
      k ∉ (expire a t).ways ∧ k ∈ (expire a t).removed ∧ k ∉ (expire a t).removed → False := by
    intro u hu hle hw ⟨_, h1, h2⟩; exact h2 h1
  refine ⟨fun hk => ?_, fun u hu hle hw => ?_⟩
  · unfold stepAt at hk ⊢
    split_ifs at hk ⊢ with ha
    · cases e with
      | add by_ x temp =>
        simp only [effect] at hk ⊢
        by_cases hkx : k = x
        · subst hkx
          rw [if_pos rfl] at hk ⊢
          cases temp
          · exact absurd rfl hk
          · exact ⟨t + life, rfl, by simp [life]⟩
        · rw [if_neg hkx] at hk ⊢; exact hexp k hk
      | remove by_ x =>
        simp only [effect] at hk ⊢
        by_cases hkx : k = x
        · rw [if_pos hkx] at hk; exact absurd rfl hk
        · rw [if_neg hkx] at hk ⊢; exact hexp k hk
      | act _ _ => exact hexp k hk
    · exact hexp k hk
  · have hg : ∃ u, a.until k = some u ∧ u ≤ t := ⟨u, hu, hle⟩
    have h1 : k ∉ (expire a t).ways := by simp [expire, hg]
    have h2 : k ∈ (expire a t).removed := by simp [expire, hw, hg]
    unfold stepAt
    split_ifs with ha
    · cases e with
      | add by_ x temp =>
        have hx : x ∉ (expire a t).removed := ha.2.2.2
        have hkx : k ≠ x := fun h => hx (h ▸ h2)
        simp only [effect, Set.mem_insert_iff]
        exact ⟨fun hm => hm.elim hkx h1, h2⟩
      | remove by_ x =>
        simp only [effect, Set.mem_diff, Set.mem_insert_iff]
        exact ⟨fun hm => h1 hm.1, Or.inr h2⟩
      | act _ _ => exact ⟨h1, h2⟩
    · exact ⟨h1, h2⟩

theorem removed_grows (a : Acct K) (t : ℕ) (e : Ev K) : a.removed ⊆ (stepAt a t e).removed := by
  classical
  have hx : a.removed ⊆ (expire a t).removed := fun x hx => Or.inl hx
  intro x hxa
  unfold stepAt
  split_ifs with ha
  · cases e with
    | add _ _ _ => exact hx hxa
    | remove _ _ => exact Set.mem_insert_of_mem _ (hx hxa)
    | act _ _ => exact hx hxa
  · exact hx hxa

theorem removed_stays_out (a : Acct K) (es : List (ℕ × Ev K)) (h : Inv a) (k : K)
    (hk : k ∈ a.removed) : k ∉ (run a es).ways := by
  induction es generalizing a with
  | nil => exact fun hw => h.2 k hw hk
  | cons e es ih => exact ih _ (inv_stepAt a e.1 e.2 h) (removed_grows a e.1 e.2 hk)

/-- Times only go forward, and each temporary way listed goes `life` after it was added, at
a time no later than the last step's: so it goes less than a day after the last step. -/
def Fresh (a : Acct K) (now : ℕ) : Prop := ∀ k u, a.until k = some u → u ≤ now + life

theorem fresh_stepAt (a : Acct K) (now t : ℕ) (e : Ev K) (h : Fresh a now) (ht : now ≤ t) :
    Fresh (stepAt a t e) t := by
  classical
  have hexp : Fresh (expire a t) t := by
    intro k u hu
    simp only [expire] at hu
    split_ifs at hu
    · exact absurd hu (by simp)
    · exact le_trans (h k u hu) (by omega)
  intro k u hu
  unfold stepAt at hu
  split_ifs at hu with ha
  · cases e with
    | add by_ x temp =>
      simp only [effect] at hu
      split_ifs at hu with hkx htemp
      · simp at hu; omega
      · exact hexp k u hu
    | remove by_ x =>
      simp only [effect] at hu
      split_ifs at hu
      · exact hexp k u hu
    | act _ _ => exact hexp k u hu
  · exact hexp k u hu

theorem listed_less_than_a_day (es : List (ℕ × Ev K)) (hs : (es.map Prod.fst).Sorted (· ≤ ·))
    (k : K) (t : ℕ) (hlast : (es.map Prod.fst).getLast? = some t)
    (hk : Temp (run ⟨∅, ∅, ∅, fun _ => none⟩ es) k) :
    ∃ u, (run ⟨∅, ∅, ∅, fun _ => none⟩ es).until k = some u ∧ t < u ∧ u ≤ t + life := by
  classical
  -- after each step at time t, what is listed goes after t and no later than t + life
  have key : ∀ (a : Acct K) (now : ℕ) (es : List (ℕ × Ev K)), Fresh a now →
      (∀ x ∈ es.map Prod.fst, now ≤ x) → (es.map Prod.fst).Sorted (· ≤ ·) → ∀ t,
      (es.map Prod.fst).getLast? = some t →
      Fresh (run a es) t ∧ ∀ k, (run a es).until k ≠ none → ∃ u, (run a es).until k = some u ∧ t < u := by
    intro a now es
    induction es generalizing a now with
    | nil => intro _ _ _ t ht; simp at ht
    | cons e es ih =>
      intro hf hge hsort t ht
      have hf' := fresh_stepAt a now e.1 e.2 hf (hge e.1 (by simp))
      rcases es with _ | ⟨e2, es2⟩
      · simp only [List.map_cons, List.map_nil, List.getLast?_singleton, Option.some.injEq] at ht
        subst ht
        exact ⟨hf', fun k hk => (expired_gone a e.1 e.2 k).1 hk⟩
      · have hsort' : ((e2 :: es2).map Prod.fst).Sorted (· ≤ ·) := (List.sorted_cons.mp hsort).2
        have hge' : ∀ x ∈ (e2 :: es2).map Prod.fst, e.1 ≤ x :=
          fun x hx => (List.sorted_cons.mp hsort).1 x hx
        have ht' : ((e2 :: es2).map Prod.fst).getLast? = some t := by
          simpa [List.getLast?_cons_cons] using ht
        exact ih _ e.1 hf' hge' hsort' t ht'
  obtain ⟨hf, hg⟩ := key ⟨∅, ∅, ∅, fun _ => none⟩ 0 es (fun _ _ h => by simp at h)
    (fun _ _ => Nat.zero_le _) hs t hlast
  obtain ⟨u, hu, hlt⟩ := hg k hk.2
  exact ⟨u, hu, hlt, hf k u hu⟩

end Accounts.Temporary
