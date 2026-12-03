import CoreProofs.Durable
import CoreProofs.ModelEffective
open Aeneas Aeneas.Std Result

namespace StorageCore

theorem ceil_div_le (x n D : ℕ) (hn : 0 < n) (hx : x ≤ D * n) :
    x / n + (if x % n = 0 then 0 else 1) ≤ D := by
  have hdm := Nat.div_add_mod x n
  have hlt := Nat.mod_lt x hn
  have h2 : (x / n) * n ≤ x := Nat.div_mul_le_self x n
  have hc : n * (x / n) = (x / n) * n := Nat.mul_comm _ _
  by_contra hcon
  have h0' : D + 1 ≤ x / n + (if x % n = 0 then 0 else 1) := by omega
  generalize hq : x / n = q at *
  generalize hr : x % n = r at *
  split_ifs at h0' with h0
  · have h1 : (D + 1) * n ≤ q * n := Nat.mul_le_mul_right n h0'
    rw [Nat.add_mul, Nat.one_mul] at h1
    generalize D * n = Dn at *
    generalize q * n = qn at *
    omega
  · have h1 : D * n ≤ q * n := Nat.mul_le_mul_right n (by omega)
    generalize D * n = Dn at *
    generalize q * n = qn at *
    omega

/-- `effective_ratio` is the model's `effectiveProp` exactly (storage-proofs dbcfff3,
`Storage/EffectiveRatio.lean`): none for an invalid target or no disks, otherwise
`effectiveProp ⟨k, m⟩ D`. -/
theorem ratio.effective_ratio_spec (k m D : U64) :
    ratio.effective_ratio k m D ⦃ r =>
      match r with
      | none => ¬ ValidRatio k.val m.val ∨ D.val = 0
      | some (k', m') => ValidRatio k.val m.val ∧ 0 < D.val ∧
          k'.val = (Storage.effectiveProp ⟨k.val, m.val⟩ D.val).k ∧
          m'.val = (Storage.effectiveProp ⟨k.val, m.val⟩ D.val).m ⦄ := by
  unfold ratio.effective_ratio
  step as ⟨ b, hb ⟩
  split
  · have hv : ValidRatio k.val m.val := hb.mp ‹_›
    have hv' := hv
    unfold ValidRatio at hv'
    split
    · simp_all
    · have hD : 0 < D.val := by scalar_tac
      step as ⟨ n, hn ⟩
      split
      · rw [WP.spec_ok]
        have : (⟨k.val, m.val⟩ : Storage.Ratio).n ≤ D.val := by simp [Storage.Ratio.n]; scalar_tac
        simp [Storage.effectiveProp, this, hv, hD]
      · have hlt : ¬ (⟨k.val, m.val⟩ : Storage.Ratio).n ≤ D.val := by
          simp [Storage.Ratio.n]; scalar_tac
        have hle := Storage.lowData_le ⟨k.val, m.val⟩ D.val hD (by simp; omega)
        step as ⟨ need, hneed ⟩
        step as ⟨ q, hq ⟩
        step as ⟨ r, hr ⟩
        rw [hn] at hq hr
        rw [hneed] at hq hr
        set c := q.val + (if r.val = 0 then 0 else 1) with hcdef
        have hc : Storage.ceilDiv (D.val * k.val) (k.val + m.val) = c := by
          unfold Storage.ceilDiv; rw [hcdef, hq, hr]
        have hL : Storage.lowData ⟨k.val, m.val⟩ D.val = if c = 0 then 1 else c := by
          unfold Storage.lowData; rw [show (⟨k.val, m.val⟩ : Storage.Ratio).n = k.val + m.val from rfl, hc]
        have hEk : (Storage.effectiveProp ⟨k.val, m.val⟩ D.val).k = if c = 0 then 1 else c := by
          unfold Storage.effectiveProp; rw [if_neg hlt]; exact hL
        have hEm : (Storage.effectiveProp ⟨k.val, m.val⟩ D.val).m = D.val - (if c = 0 then 1 else c) := by
          unfold Storage.effectiveProp; rw [if_neg hlt]; simp only []; rw [hL]
        rw [hL] at hle
        have hstep : (if r = 0#u64 then ok 0#u64 else ok 1#u64) ⦃ x => x.val = (if r.val = 0 then 0 else 1) ⦄ := by
          by_cases hr0 : r = 0#u64
          · rw [if_pos hr0, WP.spec_ok]; rw [if_pos (by rw [hr0]; rfl)]; rfl
          · rw [if_neg hr0, WP.spec_ok]
            rw [if_neg (fun h => hr0 (UScalar.eq_of_val_eq (by rw [h]; rfl)))]; rfl
        step with hstep as ⟨ i2, hi2 ⟩
        have hDs : D.val < 510 := by simp [Storage.Ratio.n] at hlt; omega
        have hqb : q.val ≤ D.val * k.val := by rw [hq]; exact Nat.div_le_self _ _
        have hDk : D.val * k.val ≤ 510 * 255 := Nat.mul_le_mul (by omega) (by omega)
        have hi2b : i2.val ≤ 1 := by rw [hi2]; split <;> omega
        step as ⟨ data, hdata ⟩
        have hdv : data.val = c := by rw [hdata, hi2]
        have hfin : (if data = 0#u64 then ok 1#u64 else ok data) ⦃ x => x.val = (if c = 0 then 1 else c) ⦄ := by
          by_cases hd0 : data = 0#u64
          · rw [if_pos hd0, WP.spec_ok]
            have : c = 0 := by rw [← hdv, hd0]; rfl
            rw [if_pos this]; rfl
          · rw [if_neg hd0, WP.spec_ok]
            have : c ≠ 0 := fun h => hd0 (UScalar.eq_of_val_eq (by rw [hdv, h]; rfl))
            rw [if_neg this, hdv]
        step with hfin as ⟨ d1, hd1 ⟩
        step as ⟨ i3, hi3 ⟩
        refine ⟨hv, hD, by rw [hd1, hEk], by rw [hi3, hd1, hEm]⟩
  · have : ¬ ValidRatio k.val m.val := fun h => ‹¬b = true› (hb.mpr h)
    simp [this]

/-- Spare pieces never drop as disks are added, for the extracted function: the model's
`effectiveProp_spare_mono` applied through `effective_ratio_spec`. -/
theorem ratio.effective_ratio_spare_mono (k m D1 D2 : U64) (h : D1.val ≤ D2.val) :
    ratio.effective_ratio k m D1 ⦃ r1 => ratio.effective_ratio k m D2 ⦃ r2 =>
      ∀ a1 b1 a2 b2, r1 = some (a1, b1) → r2 = some (a2, b2) → b1.val ≤ b2.val ⦄ ⦄ := by
  apply WP.spec_mono (ratio.effective_ratio_spec k m D1); intro r1 h1
  apply WP.spec_mono (ratio.effective_ratio_spec k m D2); intro r2 h2
  intro a1 b1 a2 b2 e1 e2
  subst e1; subst e2
  obtain ⟨hv, hD, -, hb1⟩ := h1
  obtain ⟨-, -, -, hb2⟩ := h2
  rw [hb1, hb2]
  unfold ValidRatio at hv
  exact Storage.effectiveProp_spare_mono _ (by simp; omega) hD h

end StorageCore
