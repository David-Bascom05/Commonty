import CoreProofs.Spot
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

@[step]
theorem spot.gcd_loop_spec (x y : U128) : spot.gcd_loop x y ⦃ r => r.val = Nat.gcd x.val y.val ⦄ := by
  unfold spot.gcd_loop
  split
  · rename_i hy
    have hy' : y.val ≠ 0 := by simpa using hy
    step as ⟨ t, ht ⟩
    step as ⟨ r, hr ⟩
    rw [hr, ht, Nat.gcd_comm, ← Nat.gcd_rec, Nat.gcd_comm]
  · rename_i hy
    have : y.val = 0 := by simpa using hy
    rw [WP.spec_ok, this, Nat.gcd_zero_right]
termination_by y.val
decreasing_by all_goals (simp_all; exact Nat.mod_lt _ (by omega))

/-- `gcd` is the greatest common divisor, or 1 for `gcd(0, 0)` (so dividing by it is safe). -/
@[step]
theorem spot.gcd_spec (a b : U128) :
    spot.gcd a b ⦃ r => r.val = (if Nat.gcd a.val b.val = 0 then 1 else Nat.gcd a.val b.val) ⦄ := by
  unfold spot.gcd
  step as ⟨ x, hx ⟩
  split
  · rename_i h0
    have : x.val = 0 := by rw [h0]; rfl
    rw [WP.spec_ok, if_pos (by rw [← hx, this])]; rfl
  · rename_i h0
    have : x.val ≠ 0 := fun h => h0 (UScalar.eq_of_val_eq (by rw [h]; rfl))
    rw [WP.spec_ok, if_neg (by rw [← hx]; exact this), hx]

/-- The chance of passing `N` checks drawn without replacement, holding `h` of `T` pieces:
`∏ (h - j)/(T - j)`. -/
def distinctProb (h T : ℕ) : ℕ → ℚ
  | 0 => 1
  | n + 1 => distinctProb h T n * (((h - n : ℕ) : ℚ) / ((T - n : ℕ) : ℚ))

theorem distinctProb_zero_of (h T : ℕ) (i : ℕ) (hz : distinctProb h T i = 0) :
    ∀ n, i ≤ n → distinctProb h T n = 0 := by
  intro n hn
  induction n with
  | zero => have : i = 0 := by omega
            subst this; exact hz
  | succ n ih =>
    rcases Nat.lt_or_ge n i with h1 | h1
    · have : i = n + 1 := by omega
      subst this; exact hz
    · simp [distinctProb, ih h1]

@[step]
theorem spot.pass_chance_distinct_loop_spec (held total checks : U64) (num den : U128) (i : U64)
    (hi : i.val ≤ checks.val) (hden : den.val ≠ 0)
    (hq : (num.val : ℚ) / den.val = distinctProb held.val total.val i.val) :
    spot.pass_chance_distinct_loop held total checks num den i ⦃ r =>
      ∀ n d, r = some (n, d) → d.val ≠ 0 ∧
        (n.val : ℚ) / d.val = distinctProb held.val total.val checks.val ⦄ := by
  unfold spot.pass_chance_distinct_loop
  split
  · have zero_after : distinctProb held.val total.val (i.val + 1) = 0 →
        ok (some (0#u128, 1#u128)) ⦃ r => ∀ n d, r = some (n, d) → d.val ≠ 0 ∧
          (n.val : ℚ) / d.val = distinctProb held.val total.val checks.val ⦄ := by
      intro hz
      rw [WP.spec_ok]; intro n d h; simp at h; obtain ⟨rfl, rfl⟩ := h
      refine ⟨by simp, ?_⟩
      rw [distinctProb_zero_of _ _ _ hz checks.val (by scalar_tac)]; simp
    split
    · apply zero_after
      have : total.val - i.val = 0 := by scalar_tac
      simp [distinctProb, this]
    · split
      · apply zero_after
        have : held.val - i.val = 0 := by scalar_tac
        simp [distinctProb, this]
      · rename_i hti hhi
        have hit : i.val < total.val := by scalar_tac
        have hic : i.val < checks.val := by scalar_tac
        step as ⟨ a, ha ⟩
        step as ⟨ a128, ha128 ⟩
        replace ha128 : a128.val = held.val - i.val := by rw [ha128, U64.cast_U128_val_eq, ha]
        simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
        have hm1 := U128.checked_mul_bv_spec num a128
        split at hm1 <;> rename_i e1 <;> rw [e1] <;> simp only []
        · rename_i x
          step as ⟨ b, hb ⟩
          have hb128 : (UScalar.cast .U128 b).val = total.val - i.val := by rw [U64.cast_U128_val_eq, hb]
          have hm2 := U128.checked_mul_bv_spec den (UScalar.cast .U128 b)
          split at hm2 <;> rename_i e2 <;> rw [e2] <;> simp only []
          · rename_i y
            have hx := hm1.2.1
            have hy := hm2.2.1
            have hy0 : y.val ≠ 0 := by
              rw [hy, hb128]; exact Nat.mul_ne_zero hden (by scalar_tac)
            step as ⟨ g, hg ⟩
            have hg' : g.val = Nat.gcd x.val y.val := by
              rw [hg, if_neg]; exact fun h => hy0 (Nat.eq_zero_of_gcd_eq_zero_right h)
            have hgpos : 0 < g.val := by rw [hg']; exact Nat.gcd_pos_of_pos_right _ (by omega)
            step as ⟨ n1, hn1 ⟩
            step as ⟨ d1, hd1 ⟩
            step as ⟨ i5, hi5 ⟩
            have hgx : g.val ∣ x.val := by rw [hg']; exact Nat.gcd_dvd_left _ _
            have hgy : g.val ∣ y.val := by rw [hg']; exact Nat.gcd_dvd_right _ _
            have hd1ne : d1.val ≠ 0 := by
              rw [hd1]; exact Nat.ne_of_gt (Nat.div_pos (Nat.le_of_dvd (by omega) hgy) hgpos)
            have hq' : (n1.val : ℚ) / d1.val = distinctProb held.val total.val i5.val := by
              rw [hn1, hd1, Nat.cast_div hgx (by exact_mod_cast hgpos.ne'),
                Nat.cast_div hgy (by exact_mod_cast hgpos.ne'), hi5]
              have hg0 : (g.val : ℚ) ≠ 0 := by exact_mod_cast hgpos.ne'
              rw [div_div_div_cancel_right₀ hg0, hx, hy, ha128, hb128]
              simp only [distinctProb, Nat.cast_mul, ← hq]
              have hden' : (den.val : ℚ) ≠ 0 := by exact_mod_cast hden
              have hb0 : ((total.val - i.val : ℕ) : ℚ) ≠ 0 := by
                have : total.val - i.val ≠ 0 := by omega
                exact_mod_cast this
              field_simp
            have hi5' : i5.val = i.val + 1 := by rw [hi5]
            have hi5c : i5.val ≤ checks.val := by omega
            step
            all_goals first | exact hd1ne | exact hq' | exact hi5c | solve_by_elim
          · rw [WP.spec_ok]; intro n d h; simp at h
        · rw [WP.spec_ok]; intro n d h; simp at h
  · rw [WP.spec_ok]; intro n d h; simp at h; obtain ⟨rfl, rfl⟩ := h
    have : i.val = checks.val := by scalar_tac
    exact ⟨hden, by rw [hq, this]⟩
termination_by checks.val - i.val
decreasing_by all_goals (simp_wf; omega)

/-- `pass_chance_distinct`: when it answers (no u128 overflow), the fraction is exactly the
chance of passing `checks` checks drawn without replacement, `∏ (held - j)/(total - j)`. -/
theorem spot.pass_chance_distinct_spec (held total checks : U64) :
    spot.pass_chance_distinct held total checks ⦃ r => ∀ n d, r = some (n, d) →
      d.val ≠ 0 ∧ (n.val : ℚ) / d.val = distinctProb held.val total.val checks.val ⦄ := by
  unfold spot.pass_chance_distinct
  step*
  simp [distinctProb]

end StorageCore
