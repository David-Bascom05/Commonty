import Storage.Basic

/-!
The effective ratio a stripe is stored at on `D` distinct disks, one piece per disk, for a target
`k + m` (`n = k + m`). `effectiveRatio` is the Rust `storage/core/src/ratio.rs::effective_ratio`
line for line; `effective` is the same as a `Ratio`, and `effectiveRatio_eq` ties them.

* `D ≥ n`: the target.
* `k ≤ D < n`: the `k` data pieces and `D - k` parity.
* `1 ≤ D < k`: `max 1 ⌈D·k/n⌉` data pieces and the rest parity.

* `effective_n`: the stripe has `min n D` pieces (for `D ≥ 1`).
* `effective_spare_mono_below_k`, `effective_spare_mono_from_k`: adding disks never lowers the
  spare count while staying below `k` disks, or from `k` disks on.
* `effective_spare_drops_at_k`: but crossing `D = k` can lower it: 4+4 on 3 disks is 2+1, on 4
  disks 4+0 (finding 9 in the README).
* `effectiveProp`, `effectiveProp_spare_mono`: the proportional rule `⌈D·k/n⌉` for every
  `D < n` (dropping the `k ≤ D < n` branch) never lowers the spare count as disks are added,
  and `effectiveProp_spare_ge`: it never has less spare than the code's rule.
-/

namespace Storage

/-- `storage/core/src/ratio.rs::valid_ratio`. -/
def validRatio (k m : ℕ) : Prop := 1 ≤ k ∧ k ≤ 255 ∧ m ≤ 255 - k

/-- `storage/core/src/ratio.rs::effective_ratio`, on naturals. -/
def effectiveRatio (k m disks : ℕ) : Option (ℕ × ℕ) :=
  if ¬ (1 ≤ k ∧ k ≤ 255 ∧ m ≤ 255 - k) ∨ disks = 0 then none
  else
    let n := k + m
    if disks ≥ n then some (k, m)
    else if disks ≥ k then some (k, disks - k)
    else
      let need := disks * k
      let data := need / n + (if need % n = 0 then 0 else 1)
      let data := if data = 0 then 1 else data
      some (data, disks - data)

/-- `⌈a / n⌉` as the Rust code computes it. -/
def ceilDiv (a n : ℕ) : ℕ := a / n + (if a % n = 0 then 0 else 1)

/-- Data pieces below `k` disks: `max 1 ⌈D·k/n⌉`. -/
def lowData (r : Ratio) (D : ℕ) : ℕ :=
  if ceilDiv (D * r.k) r.n = 0 then 1 else ceilDiv (D * r.k) r.n

def effective (r : Ratio) (D : ℕ) : Ratio :=
  if r.n ≤ D then r
  else if r.k ≤ D then ⟨r.k, D - r.k⟩
  else ⟨lowData r D, D - lowData r D⟩

theorem effectiveRatio_eq (k m D : ℕ) (hv : validRatio k m) (hD : 1 ≤ D) :
    effectiveRatio k m D = some ((effective ⟨k, m⟩ D).k, (effective ⟨k, m⟩ D).m) := by
  unfold validRatio at hv
  have hc : ¬ (¬ (1 ≤ k ∧ k ≤ 255 ∧ m ≤ 255 - k) ∨ D = 0) := by omega
  unfold effectiveRatio
  rw [if_neg hc]
  simp only [ge_iff_le]
  by_cases h1 : k + m ≤ D
  · simp only [h1, ↓reduceIte, effective, Ratio.n]
  · by_cases h2 : k ≤ D
    · simp only [h1, h2, ↓reduceIte, effective, Ratio.n]
    · simp only [h1, h2, ↓reduceIte, effective, Ratio.n, lowData, ceilDiv]
      rfl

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

/-! ### What the effective ratio stores -/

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

/-- The stripe has `min n D` pieces. -/
theorem effective_n (r : Ratio) (D : ℕ) (hD : 1 ≤ D) (hk : 1 ≤ r.k) :
    (effective r D).n = min r.n D := by
  unfold effective
  split_ifs with h1 h2
  · unfold Ratio.n at *; omega
  · simp only [Ratio.n] at *; omega
  · have := lowData_le r D hD hk
    simp only [Ratio.n] at *; omega

theorem effective_of_enough (r : Ratio) (D : ℕ) (h : r.n ≤ D) : effective r D = r := by
  simp [effective, h]

/-- One disk: one whole encrypted copy. -/
theorem effective_one_disk (r : Ratio) (hk : 1 ≤ r.k) : effective r 1 = ⟨1, 0⟩ := by
  have hn : r.n = r.k + r.m := rfl
  unfold effective
  by_cases h1 : r.n ≤ 1
  · rw [if_pos h1]
    obtain ⟨k, m⟩ := r
    simp only at hk hn ⊢; simp only [Ratio.mk.injEq]; omega
  · rw [if_neg h1]
    by_cases h2 : r.k ≤ 1
    · rw [if_pos h2]; simp only [Ratio.mk.injEq]; omega
    · rw [if_neg h2]
      have a := lowData_le r 1 le_rfl hk
      have b := lowData_eq r 1 le_rfl hk
      have c := ceil_pos 1 r.k r.n (by omega) le_rfl hk
      have : lowData r 1 = 1 := by omega
      rw [this]

/-- The 4+4 example from the code review: 2 disks give 1+1. -/
theorem effective_4_4_on_2 : effective ⟨4, 4⟩ 2 = ⟨1, 1⟩ := by decide

/-! ### Spare count as disks are added -/

/-- Below `k` disks, one more disk never lowers the spare count. -/
theorem lowSpare_succ (r : Ratio) (D : ℕ) (hD : 1 ≤ D) (hk : 1 ≤ r.k) :
    D - lowData r D ≤ (D + 1) - lowData r (D + 1) := by
  rw [lowData_eq r D hD hk, lowData_eq r (D + 1) (by omega) hk]
  have := ceil_succ_le D r.k r.n (by unfold Ratio.n; omega) (by unfold Ratio.n; omega)
  omega

theorem effective_spare_succ_below_k (r : Ratio) (D : ℕ) (hD : 1 ≤ D) (hk : 1 ≤ r.k)
    (hDk : D + 1 < r.k) : (effective r D).m ≤ (effective r (D + 1)).m := by
  have hn1 : ¬ r.n ≤ D := by unfold Ratio.n; omega
  have hn2 : ¬ r.n ≤ D + 1 := by unfold Ratio.n; omega
  simp only [effective, hn1, hn2, if_false, show ¬ r.k ≤ D by omega, show ¬ r.k ≤ D + 1 by omega]
  exact lowSpare_succ r D hD hk

/-- Below `k` disks, adding disks never lowers the spare count. -/
theorem effective_spare_mono_below_k (r : Ratio) (hk : 1 ≤ r.k) {D₁ D₂ : ℕ} (h1 : 1 ≤ D₁)
    (h : D₁ ≤ D₂) (h2 : D₂ < r.k) : (effective r D₁).m ≤ (effective r D₂).m := by
  obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le h
  induction d with
  | zero => exact le_rfl
  | succ d ih =>
      exact (ih (by omega) (by omega)).trans
        (effective_spare_succ_below_k r (D₁ + d) (by omega) hk (by omega))

/-- From `k` disks on, adding disks never lowers the spare count. -/
theorem effective_spare_mono_from_k (r : Ratio) {D₁ D₂ : ℕ} (h1 : r.k ≤ D₁) (h : D₁ ≤ D₂) :
    (effective r D₁).m ≤ (effective r D₂).m := by
  unfold effective
  split_ifs <;> simp only [Ratio.n] at * <;> omega

/-- Crossing `k` disks can lower it: 4+4 on 3 disks is 2+1 (survives a disk loss), on 4 disks
4+0 (survives none). -/
theorem effective_spare_drops_at_k :
    effective ⟨4, 4⟩ 3 = ⟨2, 1⟩ ∧ effective ⟨4, 4⟩ 4 = ⟨4, 0⟩ := by
  constructor <;> decide

/-! ### The proportional rule -/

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

/-- And it never has less spare than the code's rule (it differs only for `k ≤ D < n`, where it
keeps `⌈D·k/n⌉ ≤ k` data pieces instead of `k`), with no more storage overhead than the
target: `D / k' ≤ n / k`. -/
theorem effectiveProp_spare_ge (r : Ratio) (D : ℕ) (hD : 1 ≤ D) (hk : 1 ≤ r.k) :
    (effective r D).m ≤ (effectiveProp r D).m := by
  unfold effective effectiveProp
  split_ifs with h1 h2
  · exact le_rfl
  · have hn : 0 < r.n := by unfold Ratio.n; omega
    rw [lowData_eq r D hD hk]
    have : (D * r.k + r.n - 1) / r.n ≤ r.k := by
      rw [Nat.div_le_iff_le_mul_add_pred hn]
      have : D * r.k ≤ r.n * r.k := Nat.mul_le_mul_right _ (by omega)
      omega
    simp only; omega
  · exact le_rfl

/-! ### The safety-first rule (what the code does) -/

/-- Below `n` disks, one piece per disk and as many spare as fit: `min m (D-1)` parity, the
rest data. `storage/core/src/ratio.rs::effective_ratio` (`verify` proves the code equals it). -/
def effectiveSafe (r : Ratio) (D : ℕ) : Ratio :=
  if r.n ≤ D then r else ⟨D - min r.m (D - 1), min r.m (D - 1)⟩

theorem effectiveSafe_n (r : Ratio) (D : ℕ) (hD : 1 ≤ D) :
    (effectiveSafe r D).n = min r.n D := by
  unfold effectiveSafe Ratio.n
  split_ifs with h <;> (try simp only [Ratio.n] at *) <;> omega

/-- At least one data piece, so the stripe is always readable. -/
theorem effectiveSafe_data_pos (r : Ratio) (D : ℕ) (hD : 1 ≤ D) (hk : 1 ≤ r.k) :
    1 ≤ (effectiveSafe r D).k := by
  unfold effectiveSafe
  split_ifs with h
  · exact hk
  · show 1 ≤ D - min r.m (D - 1); omega

/-- Never more data pieces than the target, so never a wider stripe than asked for. -/
theorem effectiveSafe_data_le (r : Ratio) (D : ℕ) (hk : 1 ≤ r.k) :
    (effectiveSafe r D).k ≤ r.k := by
  unfold effectiveSafe
  split_ifs with h
  · exact le_rfl
  · simp only [Ratio.n] at h; show D - min r.m (D - 1) ≤ r.k; omega

/-- The safety-first rule never lowers the spare count as disks are added. -/
theorem effectiveSafe_spare_mono (r : Ratio) {D₁ D₂ : ℕ} (h : D₁ ≤ D₂) :
    (effectiveSafe r D₁).m ≤ (effectiveSafe r D₂).m := by
  unfold effectiveSafe
  split_ifs with h1 h2 h2 <;> (try simp only [Ratio.n] at *) <;> omega

/-- It has the most spare any one-piece-per-disk rule can have: a stripe of `min n D` pieces
with at least one data piece and at most `m` spare has at most `min m (D-1)` spare. -/
theorem effectiveSafe_spare_max (r : Ratio) (D : ℕ) (q : Ratio) (hn : q.n = min r.n D)
    (hq : 1 ≤ q.k) (hm : q.m ≤ r.m) : q.m ≤ (effectiveSafe r D).m := by
  unfold effectiveSafe
  split_ifs with h <;> (try simp only [Ratio.n] at *) <;> omega

/-- In particular never less spare than the proportional rule, or the old one. -/
theorem effectiveSafe_spare_ge_prop (r : Ratio) (D : ℕ) (hD : 1 ≤ D) (hk : 1 ≤ r.k) :
    (effectiveProp r D).m ≤ (effectiveSafe r D).m := by
  have h1 := effectiveProp_n r D hD hk
  apply effectiveSafe_spare_max r D _ h1
  · unfold effectiveProp; split_ifs
    · exact hk
    · unfold lowData; split_ifs <;> simp only <;> omega
  · unfold effectiveProp; split_ifs with h
    · exact le_rfl
    · show D - lowData r D ≤ r.m
      rw [lowData_eq r D hD hk]
      have hn : 0 < r.n := by unfold Ratio.n; omega
      have hnm : r.n = r.k + r.m := rfl
      set c := (D * r.k + r.n - 1) / r.n with hc
      -- spare = D - ⌈Dk/n⌉ ≤ m, as ⌈Dk/n⌉ ≤ k and D < n
      have hceil : D * r.k ≤ r.n * c := by
        have := Nat.div_add_mod (D * r.k + r.n - 1) r.n
        have := Nat.mod_lt (D * r.k + r.n - 1) hn
        rw [hc]; omega
      have hck : c ≤ r.k := by
        rw [hc, Nat.div_le_iff_le_mul_add_pred hn]
        have : D * r.k ≤ r.n * r.k := Nat.mul_le_mul_right _ (by omega)
        omega
      by_contra hcon
      have h3 : (c + r.m + 1) * r.k ≤ D * r.k := Nat.mul_le_mul_right _ (by omega)
      have h4 : r.m * c ≤ r.m * r.k := Nat.mul_le_mul_left _ hck
      rw [hnm] at hceil
      have h5 : (1 : ℤ) ≤ r.k := by exact_mod_cast hk
      have h3' : ((c : ℤ) + r.m + 1) * r.k ≤ D * r.k := by exact_mod_cast h3
      have h4' : (r.m : ℤ) * c ≤ r.m * r.k := by exact_mod_cast h4
      have hceil' : (D : ℤ) * r.k ≤ (r.k + r.m) * c := by exact_mod_cast hceil
      nlinarith

end Storage
