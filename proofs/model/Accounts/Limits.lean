import Mathlib

/-!
accounts.md "What is proved", item 7: no account stores more than its limit.

Usage counts every piece stored, spares included (`stored`), and a limit is never below what
the account's own boxes give (`limit_ge_contributed`). Boxes do not know whose pieces they
hold, so storing is paid with anonymous upload tokens (as Privacy Pass): the Worker issues a
token only when charging it keeps the account within its limit, and a box takes each token
once. Tokens are modelled as units of storage (one token, one unit, e.g. one piece).

Adversary: events arrive in any order, any number of times: issue requests, redemptions of
any token id (replays and made-up ids included), frees.

* `stored_ge`, `capacity_fits`, `limit_ge_contributed`: the accounting.
* `shared_covers`: a shared organisation's equal, rounded-up shares cover what it stores.
* `never_above_limit`: in every reachable state the units boxes hold for the account, plus
  the tokens issued and not yet spent, stay within its limit; so what it stores never
  exceeds the limit.
-/

namespace Accounts.Limits

def ceilDiv (a b : ℕ) : ℕ := (a + b - 1) / b

/-- `usage::stored`: k + m pieces of ⌈len / k⌉ bytes each. -/
def stored (len k m : ℕ) : ℕ := ceilDiv len k * (k + m)

/-- `usage::limit`. -/
def limit (granted contributed : ℕ) : ℕ := max granted contributed

/-- `usage::capacity`: the most file bytes that fit in whole stripes. -/
def capacity (lim k m : ℕ) : ℕ := lim / (k + m) * k

theorem limit_ge_contributed (g c : ℕ) : c ≤ limit g c := le_max_right g c

theorem le_ceilDiv_mul {a b : ℕ} (hb : 0 < b) : a ≤ ceilDiv a b * b := by
  unfold ceilDiv
  have := Nat.lt_div_mul_add (a := a + b - 1) hb
  omega

theorem stored_ge {len k : ℕ} (m : ℕ) (hk : 0 < k) : len ≤ stored len k m := by
  unfold stored
  calc len ≤ ceilDiv len k * k := le_ceilDiv_mul hk
    _ ≤ ceilDiv len k * (k + m) := Nat.mul_le_mul_left _ (Nat.le_add_right k m)

theorem ceilDiv_mul_self {q k : ℕ} (hk : 0 < k) : ceilDiv (q * k) k = q := by
  unfold ceilDiv
  have : q * k + k - 1 = (k - 1) + q * k := by
    have : 1 ≤ k := hk; rw [Nat.add_sub_assoc this, Nat.add_comm]
  rw [this, Nat.add_mul_div_right _ _ hk, Nat.div_eq_of_lt (by omega), Nat.zero_add]

theorem capacity_fits (lim : ℕ) {k : ℕ} (m : ℕ) (hk : 0 < k) :
    stored (capacity lim k m) k m ≤ lim := by
  unfold stored capacity
  rw [ceilDiv_mul_self hk]
  exact Nat.div_mul_le_self lim (k + m)

/-- A shared organisation charges each of its `n` counting members ⌈add / n⌉: together that
covers what it stores. -/
theorem shared_covers {n : ℕ} (add : ℕ) (hn : 0 < n) : add ≤ n * ceilDiv add n := by
  rw [Nat.mul_comm]; exact le_ceilDiv_mul hn

structure Sys where
  lim : ℕ
  /-- units charged to the account -/
  used : ℕ
  issued : Finset ℕ
  spent : Finset ℕ
  /-- units boxes hold for the account -/
  held : ℕ

inductive Ev where
  /-- the account asks for a token with this id -/
  | issue (id : ℕ)
  /-- someone hands a box a token id -/
  | redeem (id : ℕ)
  /-- the account deletes a unit -/
  | free

open Classical in
noncomputable def step (s : Sys) : Ev → Sys
  | .issue id =>
    if id ∉ s.issued ∧ s.used + 1 ≤ s.lim then
      { s with issued := insert id s.issued, used := s.used + 1 } else s
  | .redeem id =>
    if id ∈ s.issued ∧ id ∉ s.spent then
      { s with spent := insert id s.spent, held := s.held + 1 } else s
  | .free => if 1 ≤ s.held then { s with held := s.held - 1, used := s.used - 1 } else s

noncomputable def run (s : Sys) (evs : List Ev) : Sys := evs.foldl step s

def Inv (s : Sys) : Prop :=
  s.spent ⊆ s.issued ∧ s.held + (s.issued \ s.spent).card ≤ s.used ∧ s.used ≤ s.lim

theorem step_inv {s : Sys} (hi : Inv s) (e : Ev) : Inv (step s e) := by
  obtain ⟨hsub, hsum, hle⟩ := hi
  cases e with
  | issue id =>
    simp only [step]; split
    · rename_i h
      refine ⟨hsub.trans (Finset.subset_insert _ _), ?_, h.2⟩
      have := Finset.card_le_card (Finset.sdiff_subset_sdiff (Finset.subset_insert id s.issued)
        (le_refl s.spent))
      have h2 : (insert id s.issued \ s.spent).card ≤ (s.issued \ s.spent).card + 1 := by
        rw [Finset.insert_sdiff_of_notMem _ (fun hs => h.1 (hsub hs))]
        exact Finset.card_insert_le _ _
      simp only; omega
    · exact ⟨hsub, hsum, hle⟩
  | redeem id =>
    simp only [step]; split
    · rename_i h
      refine ⟨Finset.insert_subset h.1 hsub, ?_, hle⟩
      have hm : id ∈ s.issued \ s.spent := Finset.mem_sdiff.2 h
      have : (s.issued \ insert id s.spent).card + 1 = (s.issued \ s.spent).card := by
        rw [Finset.sdiff_insert, Finset.card_erase_of_mem hm]
        have := Finset.card_pos.2 ⟨id, hm⟩
        omega
      simp only; omega
    · exact ⟨hsub, hsum, hle⟩
  | free =>
    simp only [step]; split
    · rename_i h
      refine ⟨hsub, ?_, ?_⟩ <;> simp only <;> omega
    · exact ⟨hsub, hsum, hle⟩

theorem run_inv {s : Sys} (hi : Inv s) (evs : List Ev) : Inv (run s evs) := by
  induction evs generalizing s with
  | nil => exact hi
  | cons e evs ih => exact ih (step_inv hi e)

/-- Item 7: from an account storing nothing, whatever arrives in whatever order, boxes hold at
most its limit for it, counting the tokens still unspent. -/
theorem never_above_limit (lim : ℕ) (evs : List Ev) :
    let s := run ⟨lim, 0, ∅, ∅, 0⟩ evs
    s.held + (s.issued \ s.spent).card ≤ s.lim ∧ s.lim = lim := by
  have hi := run_inv (s := ⟨lim, 0, ∅, ∅, 0⟩) ⟨by simp, by simp, by simp⟩ evs
  refine ⟨hi.2.1.trans hi.2.2, ?_⟩
  suffices ∀ (s : Sys) evs, (run s evs).lim = s.lim from this _ evs
  intro s evs
  induction evs generalizing s with
  | nil => rfl
  | cons e evs ih =>
    show (run (step s e) evs).lim = s.lim
    rw [ih]
    cases e <;> simp only [step] <;> split <;> rfl

end Accounts.Limits
