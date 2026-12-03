import CoreProofs.Order
open Aeneas Aeneas.Std Result

namespace StorageCore

@[step]
theorem throttle.times_spec (a b : U64) :
    throttle.times a b ⦃ r => r.val = min (a.val * b.val) U64.max ⦄ := by
  unfold throttle.times core.num.U64.saturating_mul
  split
  · rename_i h; simp only [WP.spec_ok, UScalar.ofNatCore_val_eq]; omega
  · rename_i h; simp only [WP.spec_ok]
    have : (core.num.U64.MAX).val = U64.max := by
      simp [core.num.U64.MAX]; simp [U64.rMax, U64.max, U64.numBits]
    rw [this]; omega

theorem sat_add_val (a b : U64) :
    (core.num.U64.saturating_add a b).val = min (a.val + b.val) U64.max := by
  have ha := a.hBounds; have hb := b.hBounds
  simp only [core.num.U64.saturating_add, UScalar.saturating_add]
  rw [UScalar.val]
  simp only [BitVec.toNat_ofNat]
  simp [UScalar.max, U64.max_eq] at *
  omega

@[step]
theorem throttle.add_capped_spec (a b cap : U64) :
    throttle.add_capped a b cap ⦃ r => r.val = min (min (a.val + b.val) U64.max) cap.val ⦄ := by
  unfold throttle.add_capped
  simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
  have := sat_add_val a b
  split <;> simp only [WP.spec_ok] <;> scalar_tac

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

/-- Property of `take` (rate > 0), one step of the budget: the bytes it counts against the
budget (the request, or one full bucket for a request bigger than the bucket) plus what is
left never exceed what was there plus `rate` per elapsed second. -/
theorem throttle.take_budget (b : throttle.Bucket) (now rate burst want : U64)
    (hrate : 0 < rate.val) :
    throttle.take b now rate burst want ⦃ g b' =>
      b'.tokens.val ≤ burst.val ∧ b'.last.val = max now.val b.last.val ∧
      (if g then min want.val burst.val else 0) + b'.tokens.val ≤
        b.tokens.val + rate.val * (now.val - b.last.val) ⦄ := by
  unfold throttle.take
  split
  · exfalso; scalar_tac
  · step as ⟨ r, h1, h2, h3, h4 ⟩
    split
    · step as ⟨ t, ht ⟩
      try rw [WP.spec_ok]; try simp only [ite_true]
      refine ⟨by scalar_tac, h3, ?_⟩
      have := Nat.min_le_left want.val burst.val
      scalar_tac
    · split
      · split
        · rename_i _ _ heq
          try rw [WP.spec_ok]; try simp only [ite_true]
          have : r.tokens.val = burst.val := by rw [heq]
          refine ⟨by simp, h3, ?_⟩
          have := Nat.min_le_right want.val burst.val
          simp; omega
        · try rw [WP.spec_ok]; exact ⟨h1, h3, by simp; omega⟩
      · try rw [WP.spec_ok]; exact ⟨h1, h3, by simp; omega⟩

/-- `take` never starves: any request is granted by the time `max want burst` seconds have
passed since the bucket was last touched (a request within the burst once the bucket holds it,
a bigger one once the bucket is full). -/
theorem throttle.take_eventually (b : throttle.Bucket) (rate burst want : U64)
    (hrate : 0 < rate.val) (T : U64) (hT : T.val = b.last.val + max want.val burst.val) :
    throttle.take b T rate burst want ⦃ g _ => g = true ⦄ := by
  unfold throttle.take
  split
  · simp
  · step as ⟨ r, h1, h2, h3, h4 ⟩
    have hel : T.val - b.last.val = max want.val burst.val := by omega
    rw [hel] at h4
    have hge : min (max want.val burst.val) burst.val ≤ r.tokens.val := by
      rw [h4]
      have : max want.val burst.val ≤ max want.val burst.val * rate.val := Nat.le_mul_of_pos_right _ hrate
      have hbb : burst.val ≤ U64.max := by scalar_tac
      have hwb : want.val ≤ U64.max := by scalar_tac
      simp only [U64.max_eq] at *
      omega
    split
    · step*
    · rename_i hlt
      have hwb : burst.val < want.val := by
        by_contra h
        have : max want.val burst.val = burst.val := by omega
        rw [this, Nat.min_self] at hge; scalar_tac
      split
      · split
        · simp
        · rename_i hne
          exfalso; apply hne; apply UScalar.eq_of_val_eq
          have : max want.val burst.val = want.val := by omega
          rw [this] at hge; omega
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

end StorageCore
