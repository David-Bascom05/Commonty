import CoreProofs.Ratio
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

def cdiv (a n : ℕ) : ℕ := a / n + (if a % n = 0 then 0 else 1)

theorem cdiv_mul_ge (a n : ℕ) (hn : 0 < n) : a ≤ n * cdiv a n := by
  unfold cdiv
  have := Nat.div_add_mod a n
  have := Nat.mod_lt a hn
  split_ifs with h
  · rw [Nat.add_zero]; omega
  · rw [Nat.mul_add, Nat.mul_one]; omega

theorem cdiv_lt (a n : ℕ) (hn : 0 < n) : n * cdiv a n < a + n := by
  unfold cdiv
  have := Nat.div_add_mod a n
  have := Nat.mod_lt a hn
  split_ifs with h
  · rw [Nat.add_zero]; omega
  · rw [Nat.mul_add, Nat.mul_one]; omega

/-- `piece_len`: none for `k` outside `1..255` or a size past `u64`; otherwise
`max 64 (64 * ⌈⌈len/k⌉/64⌉)`, the smallest multiple of 64 (at least 64) holding a k-th of
the bundle. -/
theorem ratio.piece_len_spec (len k : U64) :
    ratio.piece_len len k ⦃ r =>
      match r with
      | none => k.val = 0 ∨ 255 < k.val ∨ U64.max < 64 * cdiv (cdiv len.val k.val) 64
      | some p => 1 ≤ k.val ∧ k.val ≤ 255 ∧
          p.val = (if cdiv (cdiv len.val k.val) 64 = 0 then 64 else 64 * cdiv (cdiv len.val k.val) 64) ⦄ := by
  unfold ratio.piece_len
  split
  · rw [WP.spec_ok]; left; scalar_tac
  · split
    · rw [WP.spec_ok]; right; left; simp [ratio.MAX_PIECES] at *; scalar_tac
    · have hk1 : 1 ≤ k.val := by scalar_tac
      have hk2 : k.val ≤ 255 := by simp [ratio.MAX_PIECES] at *; scalar_tac
      step as ⟨ q, hq ⟩
      step as ⟨ r, hr ⟩
      have h1 : (if r = 0#u64 then ok 0#u64 else ok 1#u64) ⦃ x => x.val = (if len.val % k.val = 0 then 0 else 1) ⦄ := by
        by_cases h : r = 0#u64
        · rw [if_pos h, WP.spec_ok]; rw [if_pos (by rw [← hr, h]; rfl)]; rfl
        · rw [if_neg h, WP.spec_ok]; rw [if_neg (fun e => h (UScalar.eq_of_val_eq (by rw [hr, e]; rfl)))]; rfl
      step with h1 as ⟨ i2, hi2 ⟩
      have hqb : q.val ≤ len.val := by rw [hq]; exact Nat.div_le_self _ _
      have hper : q.val + i2.val ≤ U64.max := by
        have : len.val ≤ U64.max := by scalar_tac
        by_cases h : len.val % k.val = 0
        · rw [hi2, if_pos h]; omega
        · rw [hi2, if_neg h]
          have hl0 : 0 < len.val := by
            by_contra h0; apply h; have : len.val = 0 := by omega
            rw [this]; simp
          have hk1' : 1 < k.val := by
            by_contra h0; apply h; have : k.val = 1 := by omega
            rw [this]; exact Nat.mod_one _
          have : q.val < len.val := by
            rw [hq]; exact Nat.div_lt_self hl0 hk1'
          omega
      step as ⟨ per, hper' ⟩
      have hpc : per.val = cdiv len.val k.val := by rw [hper', hq, hi2]; rfl
      step as ⟨ p128, hp128 ⟩
      replace hp128 : p128.val = per.val := by rw [hp128, U64.cast_U128_val_eq]
      step as ⟨ a, ha ⟩
      step as ⟨ b, hb ⟩
      have h2 : (if b = 0#u64 then ok 0#u128 else ok 1#u128) ⦃ x => x.val = (if per.val % 64 = 0 then 0 else 1) ⦄ := by
        by_cases h : b = 0#u64
        · rw [if_pos h, WP.spec_ok]; rw [if_pos (by rw [← hb, h]; rfl)]; rfl
        · rw [if_neg h, WP.spec_ok]; rw [if_neg (fun e => h (UScalar.eq_of_val_eq (by rw [hb, e]; rfl)))]; rfl
      step with h2 as ⟨ c, hc ⟩
      have hab : a.val + c.val ≤ U128.max := by
        have : per.val ≤ U64.max := by scalar_tac
        have : a.val ≤ per.val := by rw [ha, hp128]; exact Nat.div_le_self _ _
        have : c.val ≤ 1 := by rw [hc]; split <;> omega
        scalar_tac
      step as ⟨ d, hd ⟩
      have hd64 : d.val * 64 ≤ U128.max := by
        have : per.val ≤ U64.max := by scalar_tac
        have : a.val ≤ per.val / 64 := by rw [ha, hp128]
        have : c.val ≤ 1 := by rw [hc]; split <;> omega
        scalar_tac
      have hdc : d.val = cdiv per.val 64 := by rw [hd, ha, hc, hp128]; rfl
      step as ⟨ rd, hrd ⟩
      rw [hdc, hpc, Nat.mul_comm] at hrd
      split
      · rename_i h0
        rw [WP.spec_ok]
        have : 64 * cdiv (cdiv len.val k.val) 64 = 0 := by rw [← hrd, h0]; rfl
        have : cdiv (cdiv len.val k.val) 64 = 0 := by omega
        refine ⟨hk1, hk2, by rw [if_pos this]; rfl⟩
      · rename_i h0
        have hne : cdiv (cdiv len.val k.val) 64 ≠ 0 := by
          intro h; apply h0; apply UScalar.eq_of_val_eq; rw [hrd, h]; rfl
        step as ⟨ mx, hmx ⟩
        have hmxv : mx.val = U64.max := by
          rw [hmx, U64.cast_U128_val_eq]; simp [core.num.U64.MAX]; simp [U64.rMax, U64.max, U64.numBits]
        split
        · rw [WP.spec_ok]; right; right; rw [← hrd, ← hmxv]; scalar_tac
        · step as ⟨ p, hp ⟩
          refine ⟨hk1, hk2, ?_⟩
          have hrm : rd.val ≤ mx.val := by scalar_tac
          rw [hmxv] at hrm
          simp only [U64.max_eq] at hrm
          rw [hp, UScalar.cast_val_mod_pow_of_inBounds_eq, hrd] <;> (try simp [hne]) <;> omega

/-- What `piece_len` is for: `k` pieces of the returned length hold the bundle, the length is a
positive multiple of 64, and it is the smallest such (less than 64 bytes of padding per piece
beyond the bundle's share). -/
theorem ratio.piece_len_enough (len k : U64) :
    ratio.piece_len len k ⦃ r => ∀ p, r = some p →
      len.val ≤ k.val * p.val ∧ p.val % 64 = 0 ∧ 64 ≤ p.val ∧
      (p.val = 64 ∨ p.val < cdiv len.val k.val + 64) ⦄ := by
  apply WP.spec_mono (ratio.piece_len_spec len k)
  intro r hr p hp
  subst hp
  obtain ⟨hk1, -, hpv⟩ := hr
  have hk : 0 < k.val := by omega
  have e1 := cdiv_mul_ge len.val k.val hk
  have e2 := cdiv_mul_ge (cdiv len.val k.val) 64 (by norm_num)
  have e3 := cdiv_lt (cdiv len.val k.val) 64 (by norm_num)
  rw [hpv]
  split_ifs with h
  · rw [h] at e2; refine ⟨?_, by norm_num, le_rfl, Or.inl rfl⟩
    have : cdiv len.val k.val = 0 := by omega
    rw [this] at e1; omega
  · refine ⟨?_, by simp, by omega, Or.inr (by omega)⟩
    calc len.val ≤ k.val * cdiv len.val k.val := e1
      _ ≤ k.val * (64 * cdiv (cdiv len.val k.val) 64) := Nat.mul_le_mul_left _ e2

end StorageCore
