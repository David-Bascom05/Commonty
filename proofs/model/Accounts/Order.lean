import Mathlib

/-!
The order of an access record (accounts.md, The access record): the users Worker orders each
record, and signs each change's place (`Stored::attest` in `worker/src/orgs.rs`: the record,
the index, the change's hash and the one before). Devices (`client/src/access.rs`) and boxes
(`git/box/src/access.rs`) take a history only change by change with that signature, what they
kept winning at its own indexes, and fail closed on two signed changes at one index.

`signed i c`: the Worker signed change `c` at index `i`. `OneWord`: it never signs two at one
index (an honest Worker). Then any two histories anyone takes agree wherever both reach, so
one is a prefix of the other (`comparable`): no device or box can be led into another history,
and a holder's kept history is the start of whatever it takes next (`takes_keep`). A Worker
that signs two is caught by its own two signatures (`two_words`).
-/

namespace Accounts.Order

variable {C : Type}

/-- every change of the history carries the Worker's word on its place -/
def Attested (signed : ℕ → C → Prop) (h : List C) : Prop :=
  ∀ i (hi : i < h.length), signed i h[i]

/-- the Worker never signs two changes at one index -/
def OneWord (signed : ℕ → C → Prop) : Prop :=
  ∀ i c d, signed i c → signed i d → c = d

/-- what a holder takes after keeping `kept`: a signed history that starts with it -/
def Takes (signed : ℕ → C → Prop) (kept new : List C) : Prop :=
  kept <+: new ∧ Attested signed new

theorem prefix_of_shorter {signed : ℕ → C → Prop} (hw : OneWord signed) {x y : List C}
    (ax : Attested signed x) (ay : Attested signed y) (hxy : x.length ≤ y.length) : x <+: y := by
  rw [List.prefix_iff_eq_take]
  apply List.ext_getElem
  · simp [List.length_take, Nat.min_eq_left hxy]
  · intro i h1 h2
    rw [List.getElem_take]
    exact hw i _ _ (ax i h1) (ay i (by omega))

/-- Two signed histories, whoever holds them, never disagree: one is a prefix of the other. -/
theorem comparable {signed : ℕ → C → Prop} (hw : OneWord signed) {h1 h2 : List C}
    (a1 : Attested signed h1) (a2 : Attested signed h2) : h1 <+: h2 ∨ h2 <+: h1 := by
  rcases le_total h1.length h2.length with h | h
  · exact Or.inl (prefix_of_shorter hw a1 a2 h)
  · exact Or.inr (prefix_of_shorter hw a2 a1 h)

/-- What a holder kept stays: every index it kept holds the same change after it takes more. -/
theorem takes_keep {signed : ℕ → C → Prop} {kept new : List C} (h : Takes signed kept new)
    (i : ℕ) (hi : i < kept.length) : ∃ hn : i < new.length, new[i] = kept[i] := by
  obtain ⟨⟨t, rfl⟩, -⟩ := h
  exact ⟨by simp; omega, by simp [List.getElem_append_left hi]⟩

/-- Two holders' takings agree wherever both reach, whatever each kept before. -/
theorem takings_agree {signed : ℕ → C → Prop} (hw : OneWord signed) {k1 k2 n1 n2 : List C}
    (t1 : Takes signed k1 n1) (t2 : Takes signed k2 n2) : n1 <+: n2 ∨ n2 <+: n1 :=
  comparable hw t1.2 t2.2

/-- Two signed changes at one index are the Worker's own two histories. -/
theorem two_words {signed : ℕ → C → Prop} {i : ℕ} {c d : C} (hc : signed i c) (hd : signed i d)
    (hne : c ≠ d) : ¬ OneWord signed :=
  fun hw => hne (hw i c d hc hd)

end Accounts.Order
