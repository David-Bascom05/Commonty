import Mathlib

/-! Copied verbatim from storage-proofs dbcfff3, `proofs/storage/Storage/EffectiveRatio.lean`
(and `Ratio` from `Basic.lean`): the model's proportional effective ratio and its proof that
the spare count never drops as disks are added. Copied, not imported, so that building this
project never writes into the storage-proofs worktree. -/

namespace Storage

structure Ratio where
  k : ℕ
  m : ℕ
deriving DecidableEq, Repr

def Ratio.n (r : Ratio) : ℕ := r.k + r.m

/-- `⌈a / n⌉` as the Rust code computes it. -/
def ceilDiv (a n : ℕ) : ℕ := a / n + (if a % n = 0 then 0 else 1)

/-- Data pieces below `k` disks: `max 1 ⌈D·k/n⌉`. -/
def lowData (r : Ratio) (D : ℕ) : ℕ :=
  if ceilDiv (D * r.k) r.n = 0 then 1 else ceilDiv (D * r.k) r.n


/-! ### Ceiling arithmetic -/

theorem ceilDiv_eq (a n : ℕ) (hn : 0 < n) : ceilDiv a n = (a + n - 1) / n := by
  unfold ceilDiv
  have hdm := Nat.div_add_mod a n
  have hlt := Nat.mod_lt a hn
  generalize a / n = q at hdm ⊢
  generalize a % n = r at hdm hlt ⊢
  subst hdm
  split_ifs with hr
  · subst hr
    rw [show n * q + 0 + n - 1 = (n - 1) + n * q by omega, Nat.add_mul_div_left _ _ hn,
      Nat.div_eq_of_lt (by omega)]
    simp
  · rw [show n * q + r + n - 1 = (r - 1) + n * (q + 1) by rw [Nat.mul_add]; omega,
      Nat.add_mul_div_left _ _ hn, Nat.div_eq_of_lt (by omega)]
    omega

/-- `⌈D·k/n⌉ ≤ D` when `k ≤ n`. -/
theorem ceil_le_D (D k n : ℕ) (hn : 0 < n) (hk : k ≤ n) : (D * k + n - 1) / n ≤ D := by
  rw [Nat.div_le_iff_le_mul_add_pred hn]
  have : D * k ≤ D * n := Nat.mul_le_mul_left D hk
  rw [mul_comm D n] at this
  omega

/-- One more disk raises `⌈D·k/n⌉` by at most one when `k ≤ n`. -/
theorem ceil_succ_le (D k n : ℕ) (hn : 0 < n) (hk : k ≤ n) :
    ((D + 1) * k + n - 1) / n ≤ (D * k + n - 1) / n + 1 := by
  have h : ((D + 1) * k + n - 1) ≤ (D * k + n - 1) + n * 1 := by
    rw [Nat.add_mul]; omega
  calc ((D + 1) * k + n - 1) / n ≤ ((D * k + n - 1) + n * 1) / n := Nat.div_le_div_right h
    _ = (D * k + n - 1) / n + 1 := by rw [Nat.add_mul_div_left _ _ hn]

theorem ceil_mono (D k n : ℕ) : (D * k + n - 1) / n ≤ ((D + 1) * k + n - 1) / n := by
  apply Nat.div_le_div_right; rw [Nat.add_mul]; omega

theorem ceil_pos (D k n : ℕ) (hn : 0 < n) (hD : 1 ≤ D) (hk : 1 ≤ k) : 1 ≤ (D * k + n - 1) / n := by
  rw [Nat.le_div_iff_mul_le hn]
  have : 1 ≤ D * k := Nat.one_le_iff_ne_zero.mpr (Nat.mul_ne_zero (by omega) (by omega))
  omega


theorem lowData_eq (r : Ratio) (D : ℕ) (hD : 1 ≤ D) (hk : 1 ≤ r.k) :
    lowData r D = (D * r.k + r.n - 1) / r.n := by
  have hn : 0 < r.n := by unfold Ratio.n; omega
  unfold lowData
  rw [ceilDiv_eq _ _ hn]
  have := ceil_pos D r.k r.n hn hD hk
  split_ifs with h
  · omega
  · rfl

theorem lowData_le (r : Ratio) (D : ℕ) (hD : 1 ≤ D) (hk : 1 ≤ r.k) : lowData r D ≤ D := by
  rw [lowData_eq r D hD hk]
  exact ceil_le_D D r.k r.n (by unfold Ratio.n; omega) (by unfold Ratio.n; omega)


/-- Below `k` disks, one more disk never lowers the spare count. -/
theorem lowSpare_succ (r : Ratio) (D : ℕ) (hD : 1 ≤ D) (hk : 1 ≤ r.k) :
    D - lowData r D ≤ (D + 1) - lowData r (D + 1) := by
  rw [lowData_eq r D hD hk, lowData_eq r (D + 1) (by omega) hk]
  have := ceil_succ_le D r.k r.n (by unfold Ratio.n; omega) (by unfold Ratio.n; omega)
  omega


/-- The rule with the `k ≤ D < n` branch dropped: `max 1 ⌈D·k/n⌉` data pieces for every
`D < n`. -/
def effectiveProp (r : Ratio) (D : ℕ) : Ratio :=
  if r.n ≤ D then r else ⟨lowData r D, D - lowData r D⟩

theorem effectiveProp_n (r : Ratio) (D : ℕ) (hD : 1 ≤ D) (hk : 1 ≤ r.k) :
    (effectiveProp r D).n = min r.n D := by
  unfold effectiveProp
  split_ifs with h1
  · unfold Ratio.n at *; omega
  · have := lowData_le r D hD hk
    simp only [Ratio.n] at *; omega

theorem effectiveProp_spare_succ (r : Ratio) (D : ℕ) (hD : 1 ≤ D) (hk : 1 ≤ r.k) :
    (effectiveProp r D).m ≤ (effectiveProp r (D + 1)).m := by
  have hn : 0 < r.n := by unfold Ratio.n; omega
  unfold effectiveProp
  by_cases h1 : r.n ≤ D
  · simp only [h1, show r.n ≤ D + 1 by omega, if_true]; exact le_rfl
  by_cases h2 : r.n ≤ D + 1
  · -- D = n - 1: spare `n - 1 - ⌈(n-1)k/n⌉ ≤ m` since `⌈(n-1)k/n⌉ ≥ k - 1`
    simp only [h1, h2, if_true, if_false]
    rw [lowData_eq r D hD hk]
    have hD' : D = r.n - 1 := by omega
    have : r.k - 1 ≤ (D * r.k + r.n - 1) / r.n := by
      rw [Nat.le_div_iff_mul_le hn, hD']
      obtain ⟨k, m⟩ := r
      simp only [Ratio.n] at *
      obtain ⟨a, rfl⟩ : ∃ a, k = a + 1 := ⟨k - 1, by omega⟩
      rw [show a + 1 - 1 = a by omega, show a + 1 + m - 1 = a + m by omega]
      have : a * (a + 1 + m) ≤ (a + m) * (a + 1) := by nlinarith
      omega
    have hn' : r.n = r.k + r.m := rfl
    omega
  · simp only [h1, h2, if_false]
    exact lowSpare_succ r D hD hk

/-- The proportional rule never lowers the spare count as disks are added. -/
theorem effectiveProp_spare_mono (r : Ratio) (hk : 1 ≤ r.k) {D₁ D₂ : ℕ} (h1 : 1 ≤ D₁)
    (h : D₁ ≤ D₂) : (effectiveProp r D₁).m ≤ (effectiveProp r D₂).m := by
  obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le h
  induction d with
  | zero => exact le_rfl
  | succ d ih => exact (ih (by omega)).trans (effectiveProp_spare_succ r (D₁ + d) (by omega) hk)


/-- Copied from `EffectiveRatio.lean`: the safety-first rule the code uses, as many spare
pieces as fit below `n` disks. -/
def effectiveSafe (r : Ratio) (D : ℕ) : Ratio :=
  if r.n ≤ D then r else ⟨D - min r.m (D - 1), min r.m (D - 1)⟩

/-- The safety-first rule never lowers the spare count as disks are added. -/
theorem effectiveSafe_spare_mono (r : Ratio) {D₁ D₂ : ℕ} (h : D₁ ≤ D₂) :
    (effectiveSafe r D₁).m ≤ (effectiveSafe r D₂).m := by
  unfold effectiveSafe
  split_ifs with h1 h2 h2 <;> (try simp only [Ratio.n] at *) <;> omega

end Storage
