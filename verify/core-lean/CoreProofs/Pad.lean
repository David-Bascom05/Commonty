import CoreProofs.Throttle
open Aeneas Aeneas.Std Result

/-! storage/core/src/pad.rs: the Padmé length a sealed chunk is padded to (Nikitin et al.,
PURBs, PETS 2019). -/

namespace StorageCore

/-- How many bits it takes to write `n`: 0 for 0. -/
def bitsN : ℕ → ℕ
  | 0 => 0
  | n + 1 => bitsN ((n + 1) / 2) + 1
decreasing_by omega

theorem bitsN_pos {n : ℕ} (h : 0 < n) : bitsN n = bitsN (n / 2) + 1 := by
  obtain ⟨m, rfl⟩ : ∃ m, n = m + 1 := ⟨n - 1, by omega⟩
  simp [bitsN]

theorem bitsN_le : ∀ k n, n < 2 ^ k → bitsN n ≤ k
  | 0, n, h => by
    have : n = 0 := by simpa using h
    subst this; simp [bitsN]
  | k + 1, n, h => by
    rcases Nat.eq_zero_or_pos n with rfl | hn
    · simp [bitsN]
    · rw [bitsN_pos hn]
      have := bitsN_le k (n / 2) (by rw [pow_succ] at h; omega)
      omega

theorem bitsN_self_le : ∀ n, bitsN n ≤ n
  | 0 => by simp [bitsN]
  | n + 1 => by
    rw [bitsN_pos (by omega)]
    have := bitsN_self_le ((n + 1) / 2)
    omega

@[step]
theorem pad.bit_len_loop_spec (n v : U64) (h : n.val + bitsN v.val ≤ U64.max) :
    pad.bit_len_loop n v ⦃ r => r.val = n.val + bitsN v.val ⦄ := by
  unfold pad.bit_len_loop
  split
  · rename_i hv
    have hpos : 0 < v.val := by scalar_tac
    have hb := bitsN_pos hpos
    step as ⟨ v1, hv1 ⟩
    step as ⟨ n1, hn1 ⟩
    step as ⟨ r, hr ⟩
    rw [hr, hn1, hv1, hb]; ring
  · rename_i hv
    have : v.val = 0 := by scalar_tac
    rw [WP.spec_ok, this]; simp [bitsN]
termination_by v.val
decreasing_by all_goals (simp_all; scalar_tac)

theorem bitsN_u64 (x : U64) : bitsN x.val ≤ 64 :=
  bitsN_le 64 x.val (by have := x.hBounds; simpa using this)

/-- `bit_len` is the number of bits of `x`. -/
@[step]
theorem pad.bit_len_spec (x : U64) : pad.bit_len x ⦃ r => r.val = bitsN x.val ⦄ := by
  unfold pad.bit_len
  have := bitsN_u64 x
  have hmax : 64 ≤ U64.max := by simp [U64.max, U64.numBits]
  apply WP.spec_mono (pad.bit_len_loop_spec 0#u64 x (by simp; omega))
  intro r hr; simp [hr]

@[step]
theorem pad.pow2_loop_spec (n p i : U64) (hp : p.val = 2 ^ i.val) (hi : i.val ≤ min n.val 63) :
    pad.pow2_loop n p i ⦃ r => r.val = 2 ^ min n.val 63 ⦄ := by
  unfold pad.pow2_loop
  split
  · split
    · have h62 : i.val ≤ 62 := by scalar_tac
      have : p.val * 2 ≤ U64.max := by
        rw [hp]
        have : 2 ^ i.val ≤ 2 ^ 62 := Nat.pow_le_pow_right (by norm_num) h62
        have : U64.max = 2 ^ 64 - 1 := by simp [U64.max, U64.numBits]
        omega
      step as ⟨ p1, hp1 ⟩
      step as ⟨ i1, hi1 ⟩
      have hp1' : p1.val = 2 ^ i1.val := by rw [hp1, hi1, hp, pow_succ]
      have hi1' : i1.val ≤ min n.val 63 := by scalar_tac
      exact pad.pow2_loop_spec n p1 i1 hp1' hi1'
    · rw [WP.spec_ok]
      have : i.val = min n.val 63 := by scalar_tac
      rw [hp, this]
  · rw [WP.spec_ok]
    have : i.val = min n.val 63 := by scalar_tac
    rw [hp, this]
termination_by 64 - i.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- `pow2 n` is `2 ^ n`, for `n` below 64. -/
@[step]
theorem pad.pow2_spec (n : U64) : pad.pow2 n ⦃ r => r.val = 2 ^ min n.val 63 ⦄ := by
  unfold pad.pow2
  exact pad.pow2_loop_spec n 1#u64 0#u64 (by simp) (by simp)

/-- The Padmé length: `n` rounded up to a multiple of `2 ^ (E - S)`, `E` the top bit's
position and `S` the bits of `E`; small lengths, and a rounding that would not fit, stay. -/
def padmeN (n : ℕ) : ℕ :=
  if n < 2 then n
  else
    let st := 2 ^ (bitsN n - 1 - bitsN (bitsN n - 1))
    if n % st = 0 then n
    else if n + (st - n % st) ≤ U64.max then n + (st - n % st) else n

/-- `padme` computes the Padmé length, with no overflow and no panic. -/
@[step]
theorem pad.padme_spec (len : U64) : pad.padme len ⦃ p => p.val = padmeN len.val ⦄ := by
  unfold pad.padme
  split
  · rw [WP.spec_ok]; unfold padmeN; simp; scalar_tac
  · rename_i h2
    have hl2 : 2 ≤ len.val := by scalar_tac
    have hb64 := bitsN_u64 len
    have hb2 : 2 ≤ bitsN len.val := by
      rw [bitsN_pos (by omega)]
      have : 1 ≤ bitsN (len.val / 2) := by rw [bitsN_pos (by omega)]; omega
      omega
    step as ⟨ i, hi ⟩
    step as ⟨ e, he ⟩
    step as ⟨ s, hs ⟩
    have hse : s.val ≤ e.val := by rw [hs]; exact bitsN_self_le _
    step as ⟨ i1, hi1 ⟩
    step as ⟨ st, hst ⟩
    have hmin : min i1.val 63 = bitsN len.val - 1 - bitsN (bitsN len.val - 1) := by
      rw [hi1, hs, he, hi]; omega
    rw [hmin] at hst
    have hpos : 0 < st.val := by rw [hst]; exact Nat.two_pow_pos _
    step as ⟨ r, hr ⟩
    have hrlt : r.val < st.val := by rw [hr]; exact Nat.mod_lt _ hpos
    split
    · rename_i hr0
      rw [WP.spec_ok]
      unfold padmeN
      have : ¬ len.val < 2 := by omega
      simp only [this, ite_false]
      rw [← hst, ← hr]
      simp [show r.val = 0 by scalar_tac]
    · rename_i hr0
      step as ⟨ i2, hi2 ⟩
      simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      have h := U64.checked_add_bv_spec len i2
      have hne : ¬ len.val % st.val = 0 := by rw [← hr]; intro h0; exact hr0 (by scalar_tac)
      split at h <;> rename_i heq <;> rw [heq] <;> simp only [WP.spec_ok]
      · rw [h.2.1]
        unfold padmeN
        have : ¬ len.val < 2 := by omega
        simp only [this, ite_false]
        rw [← hst]
        simp only [hne, ite_false]
        rw [hi2, hr]
        have : len.val + (st.val - len.val % st.val) ≤ U64.max := by
          have := h.1; rw [hi2, hr] at this; omega
        simp [this]
      · unfold padmeN
        have : ¬ len.val < 2 := by omega
        simp only [this, ite_false]
        rw [← hst]
        simp only [hne, ite_false]
        have : ¬ len.val + (st.val - len.val % st.val) ≤ U64.max := by
          have := h; rw [hi2, hr] at this; omega
        simp [this]

theorem padmeN_ge (n : ℕ) : n ≤ padmeN n := by
  unfold padmeN
  split
  · exact le_rfl
  · simp only []
    split
    · exact le_rfl
    · split <;> omega

/-- A Padmé length that rounded up is a multiple of the step `2 ^ (E - S)`, and less than a
step above the length: a box learns only the length's top bits. -/
theorem padmeN_step (n : ℕ) (h2 : 2 ≤ n) :
    padmeN n < n + 2 ^ (bitsN n - 1 - bitsN (bitsN n - 1)) ∧
      (padmeN n ≠ n → 2 ^ (bitsN n - 1 - bitsN (bitsN n - 1)) ∣ padmeN n) := by
  unfold padmeN
  have : ¬ n < 2 := by omega
  simp only [this, ite_false]
  have hpos : 0 < 2 ^ (bitsN n - 1 - bitsN (bitsN n - 1)) := Nat.two_pow_pos _
  generalize 2 ^ (bitsN n - 1 - bitsN (bitsN n - 1)) = st at *
  have hlt := Nat.mod_lt n hpos
  have hdm := Nat.div_add_mod n st
  split
  · exact ⟨by omega, fun h => absurd rfl h⟩
  · split
    · refine ⟨by omega, fun _ => ⟨n / st + 1, ?_⟩⟩
      rw [Nat.mul_add, Nat.mul_one]
      omega
    · exact ⟨by omega, fun h => absurd rfl h⟩

end StorageCore
