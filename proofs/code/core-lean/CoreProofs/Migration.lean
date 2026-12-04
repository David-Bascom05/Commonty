import CoreProofs.Durable
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

@[step]
theorem ratio.count_true_loop_spec (v : Slice Bool) (n : U64) (i : Usize)
    (hi : i.val ≤ v.length) (hn : n.val ≤ i.val) :
    ratio.count_true_loop v n i ⦃ r => r.val = n.val + (v.val.drop i.val).count true ⦄ := by
  unfold ratio.count_true_loop
  simp only []
  have hmax : v.length ≤ U64.max := by have := v.property; have := Usize.bounds_eq; scalar_tac
  split
  · step as ⟨ b, hb ⟩
    have hd : v.val.drop i.val = b :: v.val.drop (i.val + 1) := by
      rw [hb]; exact List.drop_eq_getElem_cons (by scalar_tac)
    split
    · rename_i hbt
      step as ⟨ n1, hn1 ⟩
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hn1, hi2, List.count_cons]; simp [hbt]; omega
    · rename_i hbf
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi2, List.count_cons]; simp only [hbf]; simp
  · have : v.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem ratio.count_true_spec (v : Slice Bool) :
    ratio.count_true v ⦃ r => r.val = v.val.count true ⦄ := by
  unfold ratio.count_true
  step*
  simp_all

@[step]
theorem ratio.filled_loop_spec (n : U64) (value : Bool) (v : alloc.vec.Vec Bool) (i : U64)
    (hi : i.val ≤ n.val) (hv : v.val = List.replicate i.val value) (hn : n.val ≤ 1024) :
    ratio.filled_loop n value v i ⦃ r => r.val = List.replicate n.val value ⦄ := by
  unfold ratio.filled_loop
  split
  · have := Usize.bounds_eq
    have : v.val.length < Usize.max := by rw [hv]; simp; scalar_tac
    step as ⟨ v1, hv1 ⟩
    step as ⟨ i1, hi1 ⟩
    step <;> first | assumption | (rw [hv1, hv, hi1, List.replicate_succ'])
  · have : i.val = n.val := by scalar_tac
    simp_all
termination_by n.val - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem ratio.filled_spec (n : U64) (value : Bool) (hn : n.val ≤ 1024) :
    ratio.filled n value ⦃ r => r.val = List.replicate n.val value ⦄ := by
  unfold ratio.filled
  step*
  simp

@[step]
theorem ratio.Migration.clone_spec (m : ratio.Migration) :
    ratio.Migration.Insts.CoreCloneClone.clone m ⦃ m' => m' = m ⦄ := by
  unfold ratio.Migration.Insts.CoreCloneClone.clone
  have hc : ∀ v : alloc.vec.Vec Bool, alloc.vec.CloneVec.clone core.clone.CloneBool v ⦃ w => w = v ⦄ := by
    intro v
    unfold alloc.vec.CloneVec.clone
    apply WP.spec_bind (Slice.clone_spec (fun x _ => rfl))
    intro s hs; simp [← hs]
  simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
  step with hc m.old_have as ⟨ a, ha ⟩
  step with hc m.new_have as ⟨ b, hb ⟩
  simp [ha, hb]

/-- How many more pieces may be lost before the file is unreadable: at least `f` beyond
`k` survive in the old set or in the new one. -/
def Margin (m : ratio.Migration) (f : ℕ) : Prop :=
  m.old_k.val + f ≤ m.old_have.val.count true ∨ m.new_k.val + f ≤ m.new_have.val.count true

/-- The shape `start` sets up and every step keeps: one flag per piece. -/
def Shape (m : ratio.Migration) : Prop :=
  m.old_have.length = m.old_k.val + m.old_m.val ∧ m.new_have.length = m.new_k.val + m.new_m.val

@[step]
theorem ratio.new_complete_spec (m : ratio.Migration) :
    ratio.new_complete m ⦃ b => b = true ↔ m.new_have.val.count true = m.new_have.length ⦄ := by
  unfold ratio.new_complete
  step as ⟨ c, hc ⟩
  have hcast : (UScalar.cast .U64 m.new_have.len).val = m.new_have.length := by
    have := m.new_have.property; have := Usize.bounds_eq
    rw [UScalar.cast_val_mod_pow_of_inBounds_eq] <;> simp <;> scalar_tac
  simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
  rw [WP.spec_ok]
  simp only [Vec.deref_val] at hc
  constructor
  · intro h; have := congrArg UScalar.val (of_decide_eq_true h); rw [hc, hcast] at this; exact this
  · intro h; apply decide_eq_true; apply UScalar.eq_of_val_eq; rw [hc, hcast]; exact h

/-- `readable` is the margin-0 check: k pieces of the old set or of the new one. -/
theorem ratio.readable_spec (m : ratio.Migration) :
    ratio.readable m ⦃ b => b = true ↔ Margin m 0 ⦄ := by
  unfold ratio.readable Margin
  step as ⟨ c, hc ⟩
  simp only [Vec.deref_val] at hc
  split
  · rw [WP.spec_ok]; simp only [true_iff]; left; scalar_tac
  · step as ⟨ c1, hc1 ⟩
    simp only [Vec.deref_val] at hc1
    constructor
    · intro h; right; simp at h; scalar_tac
    · intro h; rcases h with h | h
      · exfalso; scalar_tac
      · simp; scalar_tac

/-- `start` sets up the old set complete and the new one empty: the file has the old ratio's
full margin `old_m`. -/
theorem ratio.start_spec (ok_ om nk nm : U64) :
    ratio.start ok_ om nk nm ⦃ r =>
      match r with
      | none => ¬ (ValidRatio ok_.val om.val ∧ ValidRatio nk.val nm.val)
      | some m => m.old_k = ok_ ∧ m.old_m = om ∧ m.new_k = nk ∧ m.new_m = nm ∧
          m.old_have.val = List.replicate (ok_.val + om.val) true ∧
          m.new_have.val = List.replicate (nk.val + nm.val) false ∧
          Shape m ∧ Margin m om.val ⦄ := by
  unfold ratio.start
  step as ⟨ b, hb ⟩
  split
  · have h1 : ValidRatio ok_.val om.val := hb.mp ‹_›
    step as ⟨ b1, hb1 ⟩
    split
    · have h2 : ValidRatio nk.val nm.val := hb1.mp ‹_›
      unfold ValidRatio at h1 h2
      step as ⟨ n, hn ⟩
      step as ⟨ v, hv ⟩
      step as ⟨ n1, hn1 ⟩
      step as ⟨ v1, hv1 ⟩
      refine ⟨by rw [hv, hn], by rw [hv1, hn1], ?_, ?_⟩
      · simp only [Shape, alloc.vec.Vec.length, hv, hv1, hn, hn1, List.length_replicate]
        simp
      · left; simp only [hv, hn, List.count_replicate_self]; omega
    · rw [WP.spec_ok]
      exact fun ⟨_, h⟩ => ‹¬b1 = true› (hb1.mpr h)
  · rw [WP.spec_ok]
    exact fun ⟨h, _⟩ => ‹¬b = true› (hb.mpr h)

theorem count_set_true_ge (l : List Bool) (i : ℕ) :
    l.count true ≤ (l.set i true).count true := by
  by_cases h : i < l.length
  · rw [List.count_set h]
    have : l[i] = true → 0 < l.count true := fun he =>
      List.count_pos_iff.mpr (by rw [← he]; exact List.getElem_mem h)
    split <;> simp_all <;> omega
  · rw [List.set_eq_of_length_le (by omega)]

theorem count_set_false_ge (l : List Bool) (i : ℕ) :
    l.count true ≤ (l.set i false).count true + 1 := by
  by_cases h : i < l.length
  · rw [List.count_set h]
    have : l[i] = true → 0 < l.count true := fun he =>
      List.count_pos_iff.mpr (by rw [← he]; exact List.getElem_mem h)
    split <;> simp_all <;> omega
  · rw [List.set_eq_of_length_le (by omega)]; omega

/-- One of the two sets is complete: the invariant of the proof model's migration
(`Storage.Migration.Inv.oneComplete`). -/
def OneComplete (m : ratio.Migration) : Prop :=
  m.old_have.val.count true = m.old_have.length ∨ m.new_have.val.count true = m.new_have.length

theorem margin_of_oneComplete (m : ratio.Migration) (hs : Shape m) (hc : OneComplete m) :
    Margin m (min m.old_m.val m.new_m.val) := by
  obtain ⟨h1, h2⟩ := hs
  simp only [OneComplete, Margin, alloc.vec.Vec.length] at *
  have := Nat.min_le_left m.old_m.val m.new_m.val
  have := Nat.min_le_right m.old_m.val m.new_m.val
  rcases hc with h | h
  · left; omega
  · right; omega

/-- Property 4 at the code level, a step: whatever step the caller applies (even a wrong one),
the shape stays, one set stays complete, and the margin of losses the file can take does not
shrink, for any margin up to `new_m`. -/
theorem ratio.apply_safe (m : ratio.Migration) (step : ratio.Step) (f : ℕ)
    (hs : Shape m) (hf : f ≤ m.new_m.val) (hm : Margin m f) (hc : OneComplete m) :
    ratio.apply m step ⦃ m' =>
      m'.old_k = m.old_k ∧ m'.old_m = m.old_m ∧ m'.new_k = m.new_k ∧ m'.new_m = m.new_m ∧
      Shape m' ∧ Margin m' f ∧ OneComplete m' ⦄ := by
  unfold ratio.apply
  step as ⟨ out, hout ⟩
  subst hout
  obtain ⟨hs1, hs2⟩ := hs
  cases step with
  | WriteNew i =>
    simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
    split
    · step as ⟨ x, back, hx, hback ⟩
      subst hback
      generalize UScalar.cast UScalarTy.Usize i = j
      have hv : (out.new_have.set j true).val = out.new_have.val.set j.val true := by simp
      have hge := count_set_true_ge out.new_have.val j.val
      have hle := List.count_le_length (a := true) (l := out.new_have.val.set j.val true)
      have hle0 := List.count_le_length (a := true) (l := out.new_have.val)
      simp only [Shape, Margin, OneComplete, alloc.vec.Vec.length, hv, List.length_set] at *
      refine ⟨⟨hs1, hs2⟩, by omega, by omega⟩
    · rw [WP.spec_ok]; exact ⟨rfl, rfl, rfl, rfl, ⟨hs1, hs2⟩, hm, hc⟩
  | DropOld i =>
    simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
    step as ⟨ b, hb ⟩
    split
    · have hcomp : out.new_have.val.count true = out.new_have.length := hb.mp ‹_›
      split
      · step as ⟨ x, back, hx, hback ⟩
        subst hback
        generalize UScalar.cast UScalarTy.Usize i = j
        have hv : (out.old_have.set j false).val = out.old_have.val.set j.val false := by simp
        simp only [Shape, Margin, OneComplete, alloc.vec.Vec.length, hv, List.length_set] at *
        refine ⟨⟨hs1, hs2⟩, by right; omega, by right; exact hcomp⟩
      · rw [WP.spec_ok]; exact ⟨rfl, rfl, rfl, rfl, ⟨hs1, hs2⟩, hm, hc⟩
    · rw [WP.spec_ok]; exact ⟨rfl, rfl, rfl, rfl, ⟨hs1, hs2⟩, hm, hc⟩
  | Done => rw [WP.spec_ok]; exact ⟨rfl, rfl, rfl, rfl, ⟨hs1, hs2⟩, hm, hc⟩

/-- Losing a written new piece (a failure) costs at most one unit of margin. -/
theorem ratio.lose_new_spec (m : ratio.Migration) (i : U64) (f : ℕ)
    (hs : Shape m) (hm : Margin m (f + 1)) :
    ratio.lose_new m i ⦃ m' =>
      m'.old_k = m.old_k ∧ m'.old_m = m.old_m ∧ m'.new_k = m.new_k ∧ m'.new_m = m.new_m ∧
      m'.old_have = m.old_have ∧ Shape m' ∧ Margin m' f ⦄ := by
  unfold ratio.lose_new
  step as ⟨ out, hout ⟩
  subst hout
  obtain ⟨hs1, hs2⟩ := hs
  simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
  split
  · step as ⟨ x, back, hx, hback ⟩
    subst hback
    generalize UScalar.cast UScalarTy.Usize i = j
    have hv : (out.new_have.set j false).val = out.new_have.val.set j.val false := by simp
    have hge := count_set_false_ge out.new_have.val j.val
    simp only [Shape, Margin, alloc.vec.Vec.length, hv, List.length_set] at *
    refine ⟨⟨hs1, hs2⟩, by omega⟩
  · rw [WP.spec_ok]
    refine ⟨rfl, rfl, rfl, rfl, rfl, ⟨hs1, hs2⟩, ?_⟩
    unfold Margin at *; omega

/-- Property 4 for the extracted migration: from `start`, after any sequence of `apply` steps
(right or wrong) and up to `min old_m new_m` lost new pieces, the file is still readable. -/
theorem migration_readable (m : ratio.Migration) (f : ℕ) (hm : Margin m f) :
    ratio.readable m ⦃ b => b = true ⦄ := by
  apply WP.spec_mono (ratio.readable_spec m)
  intro b hb; apply hb.mpr; unfold Margin at *; omega

@[step]
theorem ratio.first_with_loop_spec (v : Slice Bool) (value : Bool) (i : Usize)
    (hi : i.val ≤ v.length) (hpre : ∀ k (hk : k < v.length), k < i.val → v.val[k] ≠ value) :
    ratio.first_with_loop v value i ⦃ r =>
      r.val ≤ v.length ∧ (∀ k (hk : k < v.length), k < r.val → v.val[k] ≠ value) ∧
      (∀ hr : r.val < v.length, v.val[r.val] = value) ⦄ := by
  unfold ratio.first_with_loop
  simp only []
  split
  · step as ⟨ b, hb ⟩
    split
    · rename_i hbv
      rw [WP.spec_ok]
      refine ⟨by scalar_tac, hpre, fun _ => by rw [← hb]; exact hbv⟩
    · rename_i hbv
      step as ⟨ i2, hi2 ⟩
      step
      exact ⟨‹_›, ‹_›, ‹_›⟩
  · rw [WP.spec_ok]
    refine ⟨le_refl _, fun k hk _ => hpre k hk (by scalar_tac), fun h => absurd h (by simp)⟩
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `next_step` writes a missing new piece first; drops an old piece only once every new piece
is written; and says done only when the new set is complete and no old piece is left. -/
theorem ratio.next_step_spec (m : ratio.Migration) :
    ratio.next_step m ⦃ s =>
      match s with
      | .WriteNew i => ∃ h : i.val < m.new_have.length, m.new_have.val[i.val] = false
      | .DropOld j => (∀ x ∈ m.new_have.val, x = true) ∧
          ∃ h : j.val < m.old_have.length, m.old_have.val[j.val] = true
      | .Done => (∀ x ∈ m.new_have.val, x = true) ∧ (∀ x ∈ m.old_have.val, x = false) ⦄ := by
  unfold ratio.next_step
  have hmax := m.new_have.property; have hmax2 := m.old_have.property; have := Usize.bounds_eq
  step as ⟨ i, hi1, hi2, hi3 ⟩
  simp only [Vec.deref_val, Slice.length] at hi1 hi2 hi3
  split
  · rename_i hlt
    have hlt' : i.val < m.new_have.val.length := by scalar_tac
    simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
    rw [WP.spec_ok]
    have hc : (UScalar.cast UScalarTy.U64 i).val = i.val := by
      rw [UScalar.cast_val_mod_pow_of_inBounds_eq] <;> scalar_tac
    simp only [hc]
    exact ⟨hlt', by simpa using hi3 hlt'⟩
  · rename_i hge
    have hall : ∀ x ∈ m.new_have.val, x = true := by
      intro x hx
      obtain ⟨k, hk, rfl⟩ := List.getElem_of_mem hx
      have := hi2 k (by simpa using hk) (by scalar_tac)
      simpa using this
    step as ⟨ j, hj1, hj2, hj3 ⟩
    simp only [Vec.deref_val, Slice.length] at hj1 hj2 hj3
    split
    · have hlt' : j.val < m.old_have.val.length := by scalar_tac
      simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      rw [WP.spec_ok]
      have hc : (UScalar.cast UScalarTy.U64 j).val = j.val := by
        rw [UScalar.cast_val_mod_pow_of_inBounds_eq] <;> scalar_tac
      simp only [hc]
      exact ⟨hall, hlt', by simpa using hj3 hlt'⟩
    · rw [WP.spec_ok]
      refine ⟨hall, fun x hx => ?_⟩
      obtain ⟨k, hk, rfl⟩ := List.getElem_of_mem hx
      have := hj2 k (by simpa using hk) (by scalar_tac)
      simpa using this

end StorageCore
