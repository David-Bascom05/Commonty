import CoreProofs.Order
open Aeneas Aeneas.Std Result

namespace StorageCore

theorem u64_max_val : (core.num.U64.MAX).val = U64.max := by
  simp [core.num.U64.MAX]; simp [U64.rMax, U64.max, U64.numBits]

/-- `times` is multiplication saturating at `u64::MAX`. -/
@[step]
theorem throttle.times_spec (a b : U64) :
    throttle.times a b ⦃ r => r.val = min (a.val * b.val) U64.max ⦄ := by
  unfold throttle.times
  simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
  have h := U64.checked_mul_bv_spec a b
  split at h <;> rename_i heq <;> rw [heq] <;> simp only [WP.spec_ok]
  · rw [h.2.1]; omega
  · rw [u64_max_val]; omega

/-- `add_capped` is addition saturating at `u64::MAX`, then capped. -/
@[step]
theorem throttle.add_capped_spec (a b cap : U64) :
    throttle.add_capped a b cap ⦃ r => r.val = min (min (a.val + b.val) U64.max) cap.val ⦄ := by
  unfold throttle.add_capped
  simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
  have h := U64.checked_add_bv_spec a b
  split at h <;> rename_i heq <;> rw [heq] <;> simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
  · have hx := h.2.1
    split <;> rw [WP.spec_ok] <;> scalar_tac
  · have := u64_max_val
    split <;> rw [WP.spec_ok] <;> scalar_tac

/-- `refill`: never above `burst`, never more than `rate` per elapsed second added, and the
clock moves to `max now last`. -/
@[step]
theorem throttle.refill_spec (b : throttle.Bucket) (now rate burst : U64) :
    throttle.refill b now rate burst ⦃ r =>
      r.tokens.val ≤ burst.val ∧ r.tokens.val ≤ b.tokens.val + rate.val * (now.val - b.last.val) ∧
      r.last.val = max now.val b.last.val ∧
      r.tokens.val = min (min (b.tokens.val + min ((now.val - b.last.val) * rate.val) U64.max)
        U64.max) burst.val ⦄ := by
  unfold throttle.refill
  split
  · rename_i hle
    have h0 : now.val - b.last.val = 0 := by scalar_tac
    have := b.tokens.hBounds
    split
    · try rw [WP.spec_ok]; try simp only [h0]; refine ⟨le_refl _, ?_, ?_, ?_⟩ <;> (try simp) <;> scalar_tac
    · try rw [WP.spec_ok]; try simp only [h0]
      refine ⟨?_, ?_, ?_, ?_⟩ <;> (try simp) <;> scalar_tac
  · step as ⟨ e, he ⟩
    step as ⟨ t, ht ⟩
    step as ⟨ a, ha ⟩
    try rw [WP.spec_ok]; simp only []
    rw [ha, ht, he]
    have : (now.val - b.last.val) * rate.val = rate.val * (now.val - b.last.val) := Nat.mul_comm _ _
    refine ⟨?_, ?_, ?_, ?_⟩ <;> simp <;> omega

/-- `take` (rate > 0), one step of the budget: the bytes granted plus what is left never
exceed what was there plus `rate` per elapsed second, and the bucket never holds more than
`burst`. -/
theorem throttle.take_budget (b : throttle.Bucket) (now rate burst want : U64)
    (hrate : 0 < rate.val) :
    throttle.take b now rate burst want ⦃ g b' =>
      b'.tokens.val ≤ burst.val ∧ b'.last.val = max now.val b.last.val ∧
      (if g then want.val else 0) + b'.tokens.val ≤
        b.tokens.val + rate.val * (now.val - b.last.val) ∧
      (g = true → want.val ≤ burst.val) ⦄ := by
  unfold throttle.take
  split
  · exfalso; scalar_tac
  · step as ⟨ r, h1, h2, h3, h4 ⟩
    split
    · step as ⟨ t, ht ⟩
      try rw [WP.spec_ok]
      refine ⟨by scalar_tac, h3, ?_, fun _ => by scalar_tac⟩
      simp only [ite_true]; scalar_tac
    · rw [WP.spec_ok]
      exact ⟨h1, h3, by simp; omega, fun h => by simp at h⟩

/-- `take` never starves a request within the burst: it is granted at the latest `want`
seconds after the bucket was last touched. -/
theorem throttle.take_eventually (b : throttle.Bucket) (rate burst want : U64)
    (hrate : 0 < rate.val) (hwb : want.val ≤ burst.val) (T : U64)
    (hT : T.val = b.last.val + want.val) :
    throttle.take b T rate burst want ⦃ g _ => g = true ⦄ := by
  unfold throttle.take
  split
  · simp
  · step as ⟨ r, h1, h2, h3, h4 ⟩
    have hel : T.val - b.last.val = want.val := by omega
    rw [hel] at h4
    have hge : want.val ≤ r.tokens.val := by
      rw [h4]
      have : want.val ≤ want.val * rate.val := Nat.le_mul_of_pos_right _ hrate
      have hbb : burst.val ≤ U64.max := by scalar_tac
      simp only [U64.max_eq] at *
      omega
    split
    · step*
    · exfalso; scalar_tac

/-- Over any run of `take`s, the bytes let through (an oversized request counting as one full
bucket) never exceed the tokens at the start plus `rate` per second of the window. Step `i`
takes the bucket from `x i` tokens and clock `t i` to `x (i+1)`, `t (i+1)`, counting `c i`;
`take_budget` is exactly `hstep` (with `t (i+1) = max now (t i)`). -/
theorem budget_window (rate : ℕ) (c x t : ℕ → ℕ) :
    ∀ n, (∀ i < n, c i + x (i + 1) ≤ x i + rate * (t (i + 1) - t i)) →
      (∀ i < n, t i ≤ t (i + 1)) →
      (Finset.range n).sum c + x n ≤ x 0 + rate * (t n - t 0)
  | 0, _, _ => by simp
  | n + 1, hstep, hmono => by
    have ih := budget_window rate c x t n (fun i hi => hstep i (by omega)) (fun i hi => hmono i (by omega))
    have h1 := hstep n (by omega)
    have h2 := hmono n (by omega)
    have hmon : t 0 ≤ t n := by
      clear ih h1 hstep
      induction n with
      | zero => exact le_refl _
      | succ k ihk => exact le_trans (ihk (fun i hi => hmono i (by omega)) (hmono k (by omega))) (hmono k (by omega))
    rw [Finset.sum_range_succ]
    have : rate * (t (n + 1) - t 0) = rate * (t (n + 1) - t n) + rate * (t n - t 0) := by
      rw [← Nat.mul_add]; congr 1; omega
    rw [this]
    generalize rate * (t (n + 1) - t n) = E at *
    generalize rate * (t n - t 0) = L at *
    generalize (Finset.range n).sum c = S at *
    omega

/-- The exact budget: over any run of `take`s at nondecreasing times starting from a bucket
holding at most `burst`, the bytes granted are at most `burst + rate * seconds`. Step `i` takes
the bucket from `x i` tokens and clock `t i` to `x (i+1)`, `t (i+1)` and grants `c i`;
`take_budget` gives `hstep` (with `t (i+1) = max now (t i)`). -/
theorem throttle_window_exact (rate burst : ℕ) (c x t : ℕ → ℕ) (n : ℕ)
    (hstep : ∀ i < n, c i + x (i + 1) ≤ x i + rate * (t (i + 1) - t i))
    (hmono : ∀ i < n, t i ≤ t (i + 1)) (h0 : x 0 ≤ burst) :
    (Finset.range n).sum c ≤ burst + rate * (t n - t 0) := by
  have := budget_window rate c x t n hstep hmono
  omega

end StorageCore
