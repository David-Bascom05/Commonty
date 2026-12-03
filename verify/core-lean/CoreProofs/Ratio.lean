import CoreProofs.Durable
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

/-- The proof model's effective ratio, copied from storage-proofs 2217a8b
(`Storage.effective` in `proofs/storage/Storage/PlacementDistinct.lean`) on `ℕ`:
with `s = min n D` disks used, `k' = min k s` and `m' = s - k'`. -/
def modelEffective (k m D : ℕ) : ℕ × ℕ :=
  (min k (min (k + m) D), min (k + m) D - min k (min (k + m) D))

/-- `effective_ratio` refuses exactly invalid targets and zero disks. With at least `k`
disks it is the model's `effective`. With fewer it keeps the fewest data pieces whose overhead
stays within the target's: `ceil(D * k / n)` (at least 1) data pieces, the rest parity. -/
theorem ratio.effective_ratio_spec (k m D : U64) :
    ratio.effective_ratio k m D ⦃ r =>
      match r with
      | none => ¬ ValidRatio k.val m.val ∨ D.val = 0
      | some (k', m') => ValidRatio k.val m.val ∧ 0 < D.val ∧
          (k.val ≤ D.val → (k'.val, m'.val) = modelEffective k.val m.val D.val) ∧
          (D.val < k.val → k'.val = max 1 (D.val * k.val / (k.val + m.val) +
              (if D.val * k.val % (k.val + m.val) = 0 then 0 else 1)) ∧
            m'.val = D.val - k'.val) ⦄ := by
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
      · apply (WP.spec_ok _).mpr
        simp only [modelEffective]
        refine ⟨hv, hD, fun _ => ?_, fun h => ?_⟩
        · simp only [Prod.mk.injEq]; constructor <;> scalar_tac
        · scalar_tac
      · split
        · step as ⟨ i, hi ⟩
          simp only [modelEffective]
          refine ⟨hv, hD, fun _ => ?_, fun h => ?_⟩
          · simp only [Prod.mk.injEq]; constructor <;> scalar_tac
          · scalar_tac
        · have hDk : D.val < k.val := by scalar_tac
          step as ⟨ need, hneed ⟩
          step as ⟨ q, hq ⟩
          step as ⟨ r, hr ⟩
          rw [hn] at hq hr
          have hpos : 0 < k.val + m.val := by omega
          have hle := ceil_div_le (D.val * k.val) (k.val + m.val) D.val hpos
            (by rw [Nat.mul_comm D.val (k.val + m.val), Nat.mul_comm (k.val + m.val)]
                exact Nat.mul_le_mul_left D.val (show k.val ≤ k.val + m.val by omega))
          rw [hneed] at hq hr
          have hqle : q.val ≤ D.val := by rw [hq]; split_ifs at hle <;> omega
          by_cases hr0 : r = 0#u64
          · have hr0' : D.val * k.val % (k.val + m.val) = 0 := by rw [← hr]; simp [hr0]
            simp only [hr0, ↓reduceIte, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
            step as ⟨ data, hdata ⟩
            have hdv : data.val = q.val := by simp at hdata; exact hdata
            by_cases hd0 : data = 0#u64
            · simp only [hd0, ↓reduceIte, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
              have : q.val = 0 := by rw [← hdv, hd0]; rfl
              step as ⟨ i3, hi3 ⟩
              refine ⟨hv, hD, fun h => absurd h (by omega), fun _ => ?_⟩
              simp only [hr0', ↓reduceIte, ← hq, this]; simp_all
            · simp only [hd0, ↓reduceIte, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
              have : q.val ≠ 0 := by intro h; exact hd0 (UScalar.eq_of_val_eq (by rw [hdv, h]; rfl))
              step as ⟨ i3, hi3 ⟩
              refine ⟨hv, hD, fun h => absurd h (by omega), fun _ => ?_⟩
              simp only [hr0', ↓reduceIte, ← hq]
              constructor
              · rw [hdv]; omega
              · simp_all
          · have hr0' : D.val * k.val % (k.val + m.val) ≠ 0 := by
              intro h; apply hr0; apply UScalar.eq_of_val_eq; rw [hr, h]; rfl
            simp only [hr0, ↓reduceIte, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
            have hq1 : q.val + 1 ≤ D.val := by rw [hq]; simp only [hr0', ↓reduceIte] at hle; omega
            step as ⟨ data, hdata ⟩
            have hdv : data.val = q.val + 1 := by simp_all
            have hd0 : data ≠ 0#u64 := by intro h; rw [h] at hdv; simp at hdv
            simp only [hd0, ↓reduceIte, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
            step as ⟨ i3, hi3 ⟩
            refine ⟨hv, hD, fun h => absurd h (by omega), fun _ => ?_⟩
            simp only [hr0', ↓reduceIte, ← hq]
            constructor
            · rw [hdv]; omega
            · simp_all
  · have : ¬ ValidRatio k.val m.val := fun h => ‹¬b = true› (hb.mpr h)
    simp [this]

/-- Where code and model part: below `k` disks. Target 4+4 on 2 disks: the code stores 1+1
(overhead 2, within the target's 2), the model 2+0 (no spare). -/
theorem ratio.effective_ratio_below_k_differs :
    ratio.effective_ratio 4#u64 4#u64 2#u64 ⦃ r =>
      ∃ k' m' : U64, r = some (k', m') ∧ k'.val = 1 ∧ m'.val = 1 ⦄ ∧
    modelEffective 4 4 2 = (2, 0) := by
  refine ⟨?_, by decide⟩
  apply WP.spec_mono (ratio.effective_ratio_spec 4#u64 4#u64 2#u64)
  intro r hr
  match r, hr with
  | none, h => simp [ValidRatio] at h
  | some (a, b), ⟨_, _, _, h⟩ =>
    obtain ⟨ha, hb⟩ := h (by simp)
    refine ⟨a, b, rfl, ?_, ?_⟩
    · rw [ha]; decide
    · rw [hb, ha]; decide

end StorageCore
