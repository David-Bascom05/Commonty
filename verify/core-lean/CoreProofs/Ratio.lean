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

/-- `effective_ratio` is the model's `effectiveSafe` exactly (`proofs/storage`,
`Storage/EffectiveRatio.lean`): none for an invalid target or no disks, otherwise
`effectiveSafe ⟨k, m⟩ D`. -/
theorem ratio.effective_ratio_spec (k m D : U64) :
    ratio.effective_ratio k m D ⦃ r =>
      match r with
      | none => ¬ ValidRatio k.val m.val ∨ D.val = 0
      | some (k', m') => ValidRatio k.val m.val ∧ 0 < D.val ∧
          k'.val = (Storage.effectiveSafe ⟨k.val, m.val⟩ D.val).k ∧
          m'.val = (Storage.effectiveSafe ⟨k.val, m.val⟩ D.val).m ⦄ := by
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
        simp [Storage.effectiveSafe, this, hv, hD]
      · have hlt : ¬ (⟨k.val, m.val⟩ : Storage.Ratio).n ≤ D.val := by
          simp [Storage.Ratio.n]; scalar_tac
        step as ⟨ i, hi ⟩
        have hsp : (if m < i then ok m else ok i) ⦃ x => x.val = min m.val (D.val - 1) ⦄ := by
          by_cases hmi : m < i
          · rw [if_pos hmi, WP.spec_ok]
            have : m.val < i.val := hmi
            omega
          · rw [if_neg hmi, WP.spec_ok]
            have : ¬ m.val < i.val := hmi
            omega
        step with hsp as ⟨ spare, hspare ⟩
        step as ⟨ i1, hi1 ⟩
        have hE : Storage.effectiveSafe ⟨k.val, m.val⟩ D.val =
            ⟨D.val - min m.val (D.val - 1), min m.val (D.val - 1)⟩ := by
          unfold Storage.effectiveSafe; rw [if_neg hlt]
        refine ⟨hv, hD, ?_, ?_⟩ <;> rw [hE] <;> simp only <;> omega
  · have : ¬ ValidRatio k.val m.val := fun h => ‹¬b = true› (hb.mpr h)
    simp [this]

/-- Spare pieces never drop as disks are added, for the extracted function: the model's
`effectiveSafe_spare_mono` applied through `effective_ratio_spec`. -/
theorem ratio.effective_ratio_spare_mono (k m D1 D2 : U64) (h : D1.val ≤ D2.val) :
    ratio.effective_ratio k m D1 ⦃ r1 => ratio.effective_ratio k m D2 ⦃ r2 =>
      ∀ a1 b1 a2 b2, r1 = some (a1, b1) → r2 = some (a2, b2) → b1.val ≤ b2.val ⦄ ⦄ := by
  apply WP.spec_mono (ratio.effective_ratio_spec k m D1); intro r1 h1
  apply WP.spec_mono (ratio.effective_ratio_spec k m D2); intro r2 h2
  intro a1 b1 a2 b2 e1 e2
  subst e1; subst e2
  obtain ⟨-, -, -, hb1⟩ := h1
  obtain ⟨-, -, -, hb2⟩ := h2
  rw [hb1, hb2]
  exact Storage.effectiveSafe_spare_mono _ h

end StorageCore
