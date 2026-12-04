import Mathlib

/-! Copied unchanged from `proofs/storage/Accounts/Succession.lean`; `AccountsProofs/OrgSuccession`
proves `org::successor` computes this `successor`. -/

/-!
Who takes an organisation over when no owner is active (docs/design/accounts.md,
Organisations): the active admin who has been one longest; with no active admin, the active
member who has been one longest; never a guest; with nobody, the organisation closes. Active
means a heartbeat in the names log within a year (`Log.heartbeat_signed`: only the account's
own key makes one, at most one a day).

A member is a `Cand`: its role's rank (owner 3, admin 2, member 1, guest 0), when it got that
role, and its last heartbeat (`none`: no record, inactive). Ties go to the member listed first.

* `successor_spec`: the computed `successor` (the loop `org::successor` runs) is exactly the
  member `IsSuccessor` describes, and `none` exactly when no admin or member is active.
* `successor_unique`: at most one member is the successor, so the rule is deterministic.
* `successor_not_guest`, `successor_active`, `successor_prefers_admin`: never a guest, never
  an owner, never someone inactive, and never a member while an admin is active.
-/

namespace Accounts.Succession

def activeFor : ℕ := 365 * 24 * 60 * 60

structure Cand where
  rank : ℕ
  since : ℕ
  seen : Option ℕ

def Active (now : ℕ) (c : Cand) : Prop :=
  match c.seen with
  | some t => now < t + activeFor
  | none => False

instance (now : ℕ) (c : Cand) : Decidable (Active now c) := by
  unfold Active; split <;> infer_instance

def Eligible (l : List Cand) (now want i : ℕ) : Prop :=
  ∃ h : i < l.length, l[i].rank = want ∧ Active now l[i]

instance (l : List Cand) (now want i : ℕ) : Decidable (Eligible l now want i) := by
  unfold Eligible; infer_instance

def sinceOf (l : List Cand) (i : ℕ) : ℕ := (l[i]?.map Cand.since).getD 0

/-- `i` comes before `j`: held the role longer, or as long and listed first. -/
def Before (l : List Cand) (i j : ℕ) : Prop :=
  sinceOf l i < sinceOf l j ∨ (sinceOf l i = sinceOf l j ∧ i < j)

def IsOldest (l : List Cand) (now want i : ℕ) : Prop :=
  Eligible l now want i ∧ ∀ j, Eligible l now want j → j ≠ i → Before l i j

def IsSuccessor (l : List Cand) (now i : ℕ) : Prop :=
  IsOldest l now 2 i ∨ ((∀ j, ¬ Eligible l now 2 j) ∧ IsOldest l now 1 i)

/-- `org::oldest_active` over the first `n` members. -/
def oldestUpTo (l : List Cand) (now want : ℕ) : ℕ → Option ℕ
  | 0 => none
  | n + 1 =>
    let b := oldestUpTo l now want n
    if Eligible l now want n then
      match b with
      | none => some n
      | some b => if sinceOf l n < sinceOf l b then some n else some b
    else b

def oldest (l : List Cand) (now want : ℕ) : Option ℕ := oldestUpTo l now want l.length

/-- `org::successor`. -/
def successor (l : List Cand) (now : ℕ) : Option ℕ :=
  match oldest l now 2 with
  | some i => some i
  | none => oldest l now 1

theorem eligible_lt {l : List Cand} {now want i : ℕ} (h : Eligible l now want i) :
    i < l.length := h.1

def OldSpec (l : List Cand) (now want n : ℕ) : Option ℕ → Prop
  | none => ∀ j < n, ¬ Eligible l now want j
  | some b => b < n ∧ Eligible l now want b ∧
      ∀ j < n, Eligible l now want j → j ≠ b → Before l b j

theorem oldestUpTo_spec (l : List Cand) (now want : ℕ) (n : ℕ) :
    OldSpec l now want n (oldestUpTo l now want n) := by
  induction n with
  | zero => simp [oldestUpTo, OldSpec]
  | succ n ih =>
    by_cases hn : Eligible l now want n
    · cases hb : oldestUpTo l now want n with
      | none =>
        rw [hb] at ih
        simp only [oldestUpTo, hn, hb, ↓reduceIte, OldSpec]
        refine ⟨by omega, trivial, fun j hj he hne => ?_⟩
        exact absurd he (ih j (by omega))
      | some b =>
        rw [hb] at ih
        obtain ⟨hbn, hbe, hball⟩ := ih
        by_cases hlt : sinceOf l n < sinceOf l b
        · simp only [oldestUpTo, hn, hb, hlt, ↓reduceIte, OldSpec]
          refine ⟨by omega, trivial, fun j hj he hne => ?_⟩
          have hjn : j < n := by omega
          by_cases hjb : j = b
          · subst hjb; exact Or.inl hlt
          · rcases hball j hjn he hjb with h | ⟨h1, h2⟩
            · exact Or.inl (lt_trans hlt h)
            · exact Or.inl (h1 ▸ hlt)
        · simp only [oldestUpTo, hn, hb, hlt, ↓reduceIte, OldSpec]
          refine ⟨by omega, hbe, fun j hj he hne => ?_⟩
          rcases Nat.lt_or_ge j n with hjn | hjn
          · exact hball j hjn he hne
          · have : j = n := by omega
            subst this
            rcases Nat.lt_or_ge (sinceOf l b) (sinceOf l j) with h | h
            · exact Or.inl h
            · exact Or.inr ⟨by omega, hbn⟩
    · cases hb : oldestUpTo l now want n with
      | none =>
        rw [hb] at ih
        simp only [oldestUpTo, hn, hb, ↓reduceIte, OldSpec]
        intro j hj he
        rcases Nat.lt_or_ge j n with hjn | hjn
        · exact ih j hjn he
        · have : j = n := by omega
          subst this; exact hn he
      | some b =>
        rw [hb] at ih
        obtain ⟨hbn, hbe, hball⟩ := ih
        simp only [oldestUpTo, hn, hb, ↓reduceIte, OldSpec]
        refine ⟨by omega, hbe, fun j hj he hne => ?_⟩
        rcases Nat.lt_or_ge j n with hjn | hjn
        · exact hball j hjn he hne
        · have : j = n := by omega
          subst this; exact absurd he hn

theorem oldest_some {l : List Cand} {now want i : ℕ} (h : oldest l now want = some i) :
    IsOldest l now want i := by
  have := oldestUpTo_spec l now want l.length
  unfold oldest at h
  rw [h] at this
  obtain ⟨-, he, hall⟩ := this
  exact ⟨he, fun j hj hne => hall j (eligible_lt hj) hj hne⟩

theorem oldest_none {l : List Cand} {now want : ℕ} (h : oldest l now want = none) :
    ∀ j, ¬ Eligible l now want j := by
  have := oldestUpTo_spec l now want l.length
  unfold oldest at h
  rw [h] at this
  exact fun j hj => this j (eligible_lt hj) hj

theorem before_asymm {l : List Cand} {i j : ℕ} (h1 : Before l i j) (h2 : Before l j i) : False := by
  unfold Before at h1 h2; omega

theorem oldest_unique {l : List Cand} {now want i j : ℕ} (hi : IsOldest l now want i)
    (hj : IsOldest l now want j) : i = j := by
  by_contra hne
  exact before_asymm (hi.2 j hj.1 (Ne.symm hne)) (hj.2 i hi.1 hne)

/-- At most one member is the successor. -/
theorem successor_unique {l : List Cand} {now i j : ℕ} (hi : IsSuccessor l now i)
    (hj : IsSuccessor l now j) : i = j := by
  rcases hi with hi | ⟨hna, hi⟩ <;> rcases hj with hj | ⟨hna', hj⟩
  · exact oldest_unique hi hj
  · exact absurd hi.1 (hna' i)
  · exact absurd hj.1 (hna j)
  · exact oldest_unique hi hj

/-- The computed successor is exactly the one the rule names; `none` exactly when no admin or
member is active. -/
theorem successor_spec (l : List Cand) (now : ℕ) :
    match successor l now with
    | some i => IsSuccessor l now i
    | none => ∀ j, ¬ Eligible l now 2 j ∧ ¬ Eligible l now 1 j := by
  unfold successor
  cases ha : oldest l now 2 with
  | some i => exact Or.inl (oldest_some ha)
  | none =>
    dsimp only
    cases hm : oldest l now 1 with
    | some i => exact Or.inr ⟨oldest_none ha, oldest_some hm⟩
    | none => exact fun j => ⟨oldest_none ha j, oldest_none hm j⟩

theorem successor_eq_iff (l : List Cand) (now i : ℕ) :
    successor l now = some i ↔ IsSuccessor l now i := by
  have h := successor_spec l now
  constructor
  · intro he; rw [he] at h; exact h
  · intro hi
    revert h
    cases hs : successor l now with
    | some j => intro h; rw [successor_unique h hi]
    | none =>
      intro h
      rcases hi with hi | ⟨-, hi⟩
      · exact absurd hi.1 (h i).1
      · exact absurd hi.1 (h i).2

/-- Never a guest, nor an owner: the successor is an admin or a member. -/
theorem successor_not_guest {l : List Cand} {now i : ℕ} (h : IsSuccessor l now i) :
    ∃ hi : i < l.length, l[i].rank = 2 ∨ l[i].rank = 1 := by
  rcases h with ⟨⟨hi, hr, -⟩, -⟩ | ⟨-, ⟨hi, hr, -⟩, -⟩
  · exact ⟨hi, Or.inl hr⟩
  · exact ⟨hi, Or.inr hr⟩

/-- Never someone inactive. -/
theorem successor_active {l : List Cand} {now i : ℕ} (h : IsSuccessor l now i) :
    ∃ hi : i < l.length, Active now l[i] := by
  rcases h with ⟨⟨hi, -, ha⟩, -⟩ | ⟨-, ⟨hi, -, ha⟩, -⟩
  · exact ⟨hi, ha⟩
  · exact ⟨hi, ha⟩

/-- While an admin is active, the successor is an admin. -/
theorem successor_prefers_admin {l : List Cand} {now i j : ℕ} (hj : Eligible l now 2 j)
    (h : IsSuccessor l now i) : ∃ hi : i < l.length, l[i].rank = 2 := by
  rcases h with ⟨⟨hi, hr, -⟩, -⟩ | ⟨hna, -⟩
  · exact ⟨hi, hr⟩
  · exact absurd hj (hna j)

end Accounts.Succession
