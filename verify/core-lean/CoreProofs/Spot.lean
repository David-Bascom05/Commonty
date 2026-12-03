import Mathlib
import CoreProofs.Order
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

@[step]
theorem spot.ceil_div_spec (a b : U128) (hb : 0 < b.val) (ha : a.val < U128.max) :
    spot.ceil_div a b ⦃ c => a.val ≤ c.val * b.val ∧ c.val * b.val < a.val + b.val ⦄ := by
  unfold spot.ceil_div
  have hdm := Nat.div_add_mod a.val b.val
  have hlt := Nat.mod_lt a.val hb
  have hc : b.val * (a.val / b.val) = (a.val / b.val) * b.val := Nat.mul_comm _ _
  have hbound : a.val / b.val + 1 ≤ U128.max := by
    have := Nat.div_le_self a.val b.val; omega
  step as ⟨ q, hq ⟩
  step as ⟨ r, hr ⟩
  split
  · step as ⟨ c, hc' ⟩
    have hr0 : a.val % b.val = 0 := by rw [← hr]; scalar_tac
    have e : c.val * b.val = (a.val / b.val) * b.val := by rw [hc', hq]; simp
    rw [e]
    generalize (a.val / b.val) * b.val = X at *
    generalize b.val * (a.val / b.val) = Y at *
    omega
  · step as ⟨ c, hc' ⟩
    have hr0 : a.val % b.val ≠ 0 := by rw [← hr]; scalar_tac
    have e : c.val * b.val = (a.val / b.val) * b.val + b.val := by rw [hc', hq]; simp [Nat.add_mul]
    rw [e]
    generalize (a.val / b.val) * b.val = X at *
    generalize b.val * (a.val / b.val) = Y at *
    omega

theorem bound_mono (C p h t i N : ℕ) (hht : h ≤ t) (hi : i ≤ N) (hb : C * h ^ i ≤ p * t ^ i) :
    C * h ^ N ≤ p * t ^ N := by
  obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le hi
  rw [pow_add, pow_add, ← Nat.mul_assoc, ← Nat.mul_assoc]
  exact Nat.mul_le_mul hb (Nat.pow_le_pow_left hht d)

/-- The loop keeps `p / 2^32` above `(held/total)^i`: rounding is always up. -/
@[step]
theorem spot.pass_chance_loop_spec (held total checks : U64) (p : U128) (i : U64)
    (ht : 0 < total.val) (hht : held.val < total.val) (hi : i.val ≤ checks.val)
    (hp : p.val ≤ 2 ^ 32) (hb : 2 ^ 32 * held.val ^ i.val ≤ p.val * total.val ^ i.val) :
    spot.pass_chance_loop held total checks p i ⦃ r =>
      r.val ≤ 2 ^ 32 ∧ 2 ^ 32 * held.val ^ checks.val ≤ r.val * total.val ^ checks.val ⦄ := by
  unfold spot.pass_chance_loop
  have hmono := bound_mono (2 ^ 32) p.val held.val total.val i.val checks.val hht.le hi hb
  split
  · split
    · step as ⟨ h1, hh1 ⟩
      replace hh1 : h1.val = held.val := by rw [hh1, U64.cast_U128_val_eq]
      step as ⟨ ph, hph ⟩
      step as ⟨ t1, ht1 ⟩
      replace ht1 : t1.val = total.val := by rw [ht1, U64.cast_U128_val_eq]
      step as ⟨ next, hn1, hn2 ⟩
      simp only [hph, hh1, ht1] at hn1 hn2
      have hnp : next.val ≤ p.val := by
        by_contra hc
        have h1 : (p.val + 1) * total.val ≤ next.val * total.val :=
          Nat.mul_le_mul_right _ (by omega)
        have h2 : p.val * held.val < p.val * total.val :=
          Nat.mul_lt_mul_of_pos_left hht (by scalar_tac)
        rw [Nat.add_mul, Nat.one_mul] at h1
        omega
      split
      · simp; exact ⟨hp, hmono⟩
      · step as ⟨ i4, hi4 ⟩
        step

        case hb =>
          rw [hi4]
          calc 2 ^ 32 * held.val ^ (i.val + 1) = 2 ^ 32 * held.val ^ i.val * held.val := by ring
            _ ≤ p.val * total.val ^ i.val * held.val :=
                Nat.mul_le_mul_right _ hb
            _ = p.val * held.val * total.val ^ i.val := by ring
            _ ≤ next.val * total.val * total.val ^ i.val := Nat.mul_le_mul_right _ hn1
            _ = next.val * total.val ^ (i.val + 1) := by ring
        exact ⟨‹_›, ‹_›⟩
    · simp; exact ⟨hp, hmono⟩
  · have : i.val = checks.val := by scalar_tac
    simp; rw [← this]; exact ⟨hp, hb⟩
termination_by checks.val - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem spot.ONE_spec : spot.ONE ⦃ x => x.val = 2 ^ 32 ⦄ := by
  unfold spot.ONE
  step*

/-- The proof model's chance of passing `N` checks holding `h` of `T` pieces,
`(1 - lostFraction)^N`: the right side of `Storage.SpotCheck.pass_probability`
(storage-proofs 2217a8b, `proofs/storage/Storage/SpotCheck.lean`), which proves it equal to
the exact probability `passProb`. -/
noncomputable def modelPass (T N h : ℕ) : ℝ := (1 - ((T - h : ℕ) : ℝ) / T) ^ N

/-- Property 12 at the code level: `pass_chance` is never below the true chance: with
`ONE = 2^32` meaning certainty, `pass_chance / ONE ≥ (1 - p)^N`, the model's probability. -/
theorem spot.pass_chance_spec (held total checks : U64) (ht : 0 < total.val) :
    spot.pass_chance held total checks ⦃ r =>
      r.val ≤ 2 ^ 32 ∧ modelPass total.val checks.val held.val ≤ (r.val : ℝ) / 2 ^ 32 ⦄ := by
  unfold spot.pass_chance
  have hT : (0 : ℝ) < total.val := by exact_mod_cast ht
  split
  · exfalso; scalar_tac
  · split
    · step as ⟨ one, hone ⟩
      refine ⟨by omega, ?_⟩
      have : total.val - held.val = 0 := by scalar_tac
      simp [modelPass, this, hone]; norm_num
    · rename_i hlt
      have hht : held.val < total.val := by scalar_tac
      step as ⟨ one, hone ⟩
      step as ⟨ p, hp ⟩
      have hpv : p.val = 2 ^ 32 := by rw [hp, U64.cast_U128_val_eq, hone]
      step as ⟨ r, hr1, hr2 ⟩
      have hcast : (UScalar.cast .U64 r).val = r.val := by
        rw [UScalar.cast_val_mod_pow_of_inBounds_eq]; scalar_tac
      rw [hcast]
      refine ⟨hr1, ?_⟩
      have hmp : modelPass total.val checks.val held.val = ((held.val : ℝ) / total.val) ^ checks.val := by
        unfold modelPass; congr 1
        rw [Nat.cast_sub hht.le]; field_simp; ring
      rw [hmp, div_pow, div_le_div_iff₀ (by positivity) (by positivity)]
      rw [mul_comm]; exact_mod_cast hr2

@[step]
theorem spot.checks_needed_loop_spec (total target limit held : U64) (p : U128) (n : U64)
    (ht : 0 < total.val) (hht : held.val < total.val) (hn : n.val ≤ limit.val)
    (hp : p.val ≤ 2 ^ 32) (hb : 2 ^ 32 * held.val ^ n.val ≤ p.val * total.val ^ n.val) :
    spot.checks_needed_loop total target limit held p n ⦃ r =>
      ∀ c, r = some c → 2 ^ 32 * held.val ^ c.val ≤ target.val * total.val ^ c.val ⦄ := by
  unfold spot.checks_needed_loop
  step as ⟨ tg, htg ⟩
  replace htg : tg.val = target.val := by rw [htg, U64.cast_U128_val_eq]
  split
  · rw [WP.spec_ok]; intro c hc; simp at hc; subst hc
    have : p.val ≤ target.val := by scalar_tac
    exact le_trans hb (Nat.mul_le_mul_right _ this)
  · split
    · simp
    · step as ⟨ h1, hh1 ⟩
      replace hh1 : h1.val = held.val := by rw [hh1, U64.cast_U128_val_eq]
      step as ⟨ ph, hph ⟩
      step as ⟨ t1, ht1 ⟩
      replace ht1 : t1.val = total.val := by rw [ht1, U64.cast_U128_val_eq]
      step as ⟨ next, hn1, hn2 ⟩
      simp only [hph, hh1, ht1] at hn1 hn2
      have hnp : next.val ≤ p.val := by
        by_contra hc
        have h1 : (p.val + 1) * total.val ≤ next.val * total.val :=
          Nat.mul_le_mul_right _ (by omega)
        have h2 : p.val * held.val ≤ p.val * total.val := Nat.mul_le_mul_left _ hht.le
        rw [Nat.add_mul, Nat.one_mul] at h1
        omega
      split
      · simp
      · step as ⟨ n1, hn1' ⟩
        step
        case hb =>
          rw [hn1']
          calc 2 ^ 32 * held.val ^ (n.val + 1) = 2 ^ 32 * held.val ^ n.val * held.val := by ring
            _ ≤ p.val * total.val ^ n.val * held.val := Nat.mul_le_mul_right _ hb
            _ = p.val * held.val * total.val ^ n.val := by ring
            _ ≤ next.val * total.val * total.val ^ n.val := Nat.mul_le_mul_right _ hn1
            _ = next.val * total.val ^ (n.val + 1) := by ring
        all_goals first | assumption | omega | solve_by_elim
termination_by limit.val - n.val
decreasing_by all_goals scalar_decr_tac

/-- When `checks_needed` answers `n`, a box missing one of its `total` pieces passes `n`
checks with probability at most `target / ONE` (the model's `(1 - 1/T)^n`). -/
theorem spot.checks_needed_sound (total target limit : U64) (ht : 0 < total.val) :
    spot.checks_needed total target limit ⦃ r => ∀ n, r = some n →
      modelPass total.val n.val (total.val - 1) ≤ (target.val : ℝ) / 2 ^ 32 ⦄ := by
  unfold spot.checks_needed
  have hT : (0 : ℝ) < total.val := by exact_mod_cast ht
  split
  · exfalso; scalar_tac
  · step as ⟨ held, hheld ⟩
    step as ⟨ one, hone ⟩
    step as ⟨ p, hp ⟩
    have hpv : p.val = 2 ^ 32 := by rw [hp, U64.cast_U128_val_eq, hone]
    step as ⟨ r, hr ⟩
    rename_i n hn
    have h2 := hr n hn
    have hht : total.val - 1 < total.val := by omega
    have hmp : modelPass total.val n.val (total.val - 1) =
        (((total.val - 1 : ℕ) : ℝ) / total.val) ^ n.val := by
      unfold modelPass; congr 1
      rw [Nat.cast_sub hht.le]; field_simp; ring
    rw [hmp, div_pow, div_le_div_iff₀ (by positivity) (by positivity), mul_comm]
    rw [hheld] at h2
    exact_mod_cast h2

end StorageCore
