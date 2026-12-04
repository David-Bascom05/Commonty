import AccountsProofs.LogDerives
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

/-!
`guess.rs`, password guesses (the model is `proofs/model/Accounts/Guess.lean`).

* `guess.may_guess_spec`: the model's `MayGuess`.
* `guess.lock_for_spec`: exactly the model's `lockFor`: 0 for the free guesses, then an hour
  doubling per guess, at most a week; never overflows.
* `guess.guessed_spec`: the model's `guessed` (the saturating additions never saturate below
  `u64::MAX`, which the statement keeps).
-/

namespace AccountsCore

def lockSecs : ℕ := 60 * 60
def maxLock : ℕ := 7 * 24 * 60 * 60

/-- The model's `lockFor`. -/
def lockFor (spent : ℕ) : ℕ := if spent < 5 then 0 else min (lockSecs * 2 ^ (spent - 5)) maxLock

@[step]
theorem guess.may_guess_spec (g : guess.Guesses) (t : U64) :
    guess.may_guess g t ⦃ b => b = true ↔ g.locked_until.val ≤ t.val ⦄ := by
  unfold guess.may_guess; simp

@[step]
theorem guess.LOCK_SECS_spec : guess.LOCK_SECS ⦃ r => r.val = lockSecs ⦄ := by
  unfold guess.LOCK_SECS lockSecs
  step*

@[step]
theorem guess.MAX_LOCK_SECS_spec : guess.MAX_LOCK_SECS ⦃ r => r.val = maxLock ⦄ := by
  unfold guess.MAX_LOCK_SECS maxLock
  step*

theorem guess.lock_for_loop_spec (spent t i : U64) (h5 : 5 ≤ i.val) (hi : i.val ≤ spent.val)
    (ht : t.val = lockSecs * 2 ^ (i.val - 5)) (hbound : t.val ≤ 2 * maxLock) :
    guess.lock_for_loop spent t i ⦃ r =>
      min r.val maxLock = min (lockSecs * 2 ^ (spent.val - 5)) maxLock ∧ r.val ≤ 2 * maxLock ⦄ := by
  unfold guess.lock_for_loop
  have hb' : ¬ 2 * maxLock < t.val := by omega
  have h5' : ¬ i.val < 5 := by omega
  have hi' : ¬ spent.val < i.val := by omega
  clear hbound h5 hi
  split
  · step with guess.MAX_LOCK_SECS_spec as ⟨ mx, hmx ⟩
    split
    · apply WP.spec_bind (U64.mul_spec (x := t) (y := 2#u64) (by
        have : t.val < maxLock := by rw [← hmx]; scalar_tac
        unfold maxLock at this; simp; scalar_tac))
      intro t1 ht1
      step as ⟨ i2, hi2 ⟩
      exact guess.lock_for_loop_spec spent t1 i2 (by scalar_tac) (by scalar_tac)
        (by rw [ht1, ht, hi2]
            have : i.val + 1 - 5 = (i.val - 5) + 1 := by omega
            rw [this, pow_succ]; simp; ring)
        (by scalar_tac)
    · rw [WP.spec_ok]
      have hge : maxLock ≤ t.val := by scalar_tac
      refine ⟨?_, by omega⟩
      rw [min_eq_right hge, min_eq_right]
      rw [ht] at hge
      calc maxLock ≤ lockSecs * 2 ^ (i.val - 5) := hge
        _ ≤ lockSecs * 2 ^ (spent.val - 5) :=
          Nat.mul_le_mul_left _ (Nat.pow_le_pow_right (by norm_num) (by omega))
  · rw [WP.spec_ok]
    have : i.val = spent.val := by scalar_tac
    rw [← this, ← ht]
    exact ⟨rfl, by omega⟩
termination_by spent.val - i.val
decreasing_by all_goals scalar_decr_tac

/-- `lock_for`: the model's `lockFor` exactly. -/
@[step]
theorem guess.lock_for_spec (spent : U64) :
    guess.lock_for spent ⦃ r => r.val = lockFor spent.val ⦄ := by
  unfold guess.lock_for lockFor
  simp only [guess.FREE_GUESSES]
  split
  · rw [WP.spec_ok, if_pos (by scalar_tac)]; simp
  · step as ⟨ t, ht ⟩
    step with guess.lock_for_loop_spec spent t 5#u64 (by simp) (by scalar_tac)
      (by simp [ht]) (by simp [ht, lockSecs, maxLock]) as ⟨ t1, ht1, ht1m ⟩
    step as ⟨ m, hm ⟩
    have hn5 : ¬ spent.val < 5 := by scalar_tac
    split
    · rw [WP.spec_ok, hm, ← ht1, min_eq_right (by scalar_tac)]
    · rw [WP.spec_ok, ← ht1, min_eq_left (by scalar_tac)]

theorem sat_add_val (x y : U64) (h : x.val + y.val ≤ U64.max) :
    (core.num.U64.saturating_add x y).val = x.val + y.val := by
  simp only [core.num.U64.saturating_add, UScalar.saturating_add]
  have : min (UScalar.max UScalarTy.U64) (x.val + y.val) = x.val + y.val := by
    apply min_eq_right; have := h; scalar_tac
  rw [this]
  show (BitVec.ofNat _ (x.val + y.val)).toNat = _
  rw [BitVec.toNat_ofNat]
  apply Nat.mod_eq_of_lt
  have := h; scalar_tac

theorem lockFor_le (n : ℕ) : lockFor n ≤ maxLock := by
  unfold lockFor; split
  · exact Nat.zero_le _
  · exact min_le_right _ _

/-- `guessed`: one more guess spent; past the free ones, locked from now for `lockFor`, the
model's `guessed` (no addition saturates: below `u64::MAX`). -/
theorem guess.guessed_spec (g : guess.Guesses) (t : U64) (hs : g.spent.val < U64.max)
    (ht : t.val + maxLock ≤ U64.max) :
    guess.guessed g t ⦃ r => r.account = g.account ∧ r.spent.val = g.spent.val + 1 ∧
      r.locked_until.val = (if lockFor (g.spent.val + 1) = 0 then g.locked_until.val
        else t.val + lockFor (g.spent.val + 1)) ⦄ := by
  unfold guess.guessed
  have hsp0 := sat_add_val g.spent 1#u64 (by simp; omega)
  have hsp : (core.num.U64.saturating_add g.spent 1#u64).val = g.spent.val + 1 := by
    rw [hsp0]; simp
  simp only [lift, bind_ok]
  step as ⟨ wait, hwait ⟩
  rw [hsp] at hwait
  split
  · rename_i h0
    have : wait.val = 0 := by rw [h0]; rfl
    rw [WP.spec_ok]
    refine ⟨?_, ?_, ?_⟩
    · first | rfl | trivial
    · simpa using hsp
    · rw [if_pos (by omega)]
  · rename_i h0
    have hw0 : wait.val ≠ 0 := fun e => h0 (by scalar_tac)
    simp only [lift, bind_ok, WP.spec_ok]
    have hle := lockFor_le (g.spent.val + 1)
    have hsat := sat_add_val t wait (by omega)
    refine ⟨?_, ?_, ?_⟩
    · first | rfl | trivial
    · simpa using hsp
    · rw [if_neg (by omega), hsat, hwait]

end AccountsCore
