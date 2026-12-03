import CoreProofs.Hash
import CoreProofs.MergeL
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

/-- Version ids are ordered by device, then counter. -/
def idkey (v : index.VersionId) : List ℕ := [v.device.val, v.seq.val]

theorem idkey_inj : ∀ a b : index.VersionId, idkey a = idkey b → a = b := by
  rintro ⟨d1, s1⟩ ⟨d2, s2⟩ h
  simp only [idkey, List.cons.injEq, and_true] at h
  obtain ⟨h1, h2⟩ := h
  have := UScalar.eq_of_val_eq h1
  have := UScalar.eq_of_val_eq h2
  subst_vars; rfl

@[step]
theorem order.compare_u64_spec (a b : U64) :
    order.compare_u64 a b ⦃ o => o = cmpL [a.val] [b.val] ⦄ := by
  unfold order.compare_u64
  split
  · have : a.val < b.val := by scalar_tac
    simp [cmpL, this]
  · split
    · have : b.val < a.val := by scalar_tac
      have : ¬ a.val < b.val := by scalar_tac
      simp [cmpL, *]
    · have : a.val = b.val := by scalar_tac
      simp [cmpL, this]

@[step]
theorem index.compare_id_spec (a b : index.VersionId) :
    index.compare_id a b ⦃ o =>
      (o = .lt ↔ idkey a < idkey b) ∧ (o = .eq ↔ a = b) ∧ (o = .gt ↔ idkey b < idkey a) ⦄ := by
  have hspec := cmpL_spec (idkey a) (idkey b)
  have hinj : idkey a = idkey b ↔ a = b := ⟨idkey_inj a b, fun h => h ▸ rfl⟩
  unfold index.compare_id
  step as ⟨ o, ho ⟩
  have hc : cmpL (idkey a) (idkey b) =
      if a.device.val < b.device.val then .lt
      else if b.device.val < a.device.val then .gt else cmpL [a.seq.val] [b.seq.val] := by
    simp [idkey, cmpL]
  split
  · simp only [cmpL] at ho
    rw [← hinj, ← hspec.1, ← hspec.2.2, hc]
    split_ifs at ho <;> simp_all
  · step as ⟨ o2, ho2 ⟩
    simp only [cmpL] at ho
    rw [← hinj, ← hspec.1, ← hspec.2.1, ← hspec.2.2, hc]
    split_ifs at ho <;> simp_all
  · simp only [cmpL] at ho
    rw [← hinj, ← hspec.1, ← hspec.2.2, hc]
    split_ifs at ho <;> simp_all

theorem drop_cons_of_lt {β : Type} (l : List β) (i : ℕ) (h : i < l.length) :
    l.drop i = l[i] :: l.drop (i + 1) := List.drop_eq_getElem_cons h

@[step]
theorem index.merge_ids_loop0_spec (a b : Slice index.VersionId)
    (out : alloc.vec.Vec index.VersionId) (i j : Usize)
    (hi : i.val ≤ a.length) (hj : j.val ≤ b.length) (hout : out.length ≤ i.val + j.val)
    (hcap : a.length + b.length ≤ Usize.max) :
    index.merge_ids_loop0 a b out i j ⦃ out' i' j' =>
      out'.val ++ mergeL idkey (a.val.drop i'.val) (b.val.drop j'.val) =
        out.val ++ mergeL idkey (a.val.drop i.val) (b.val.drop j.val) ∧
      i'.val ≤ a.length ∧ j'.val ≤ b.length ∧ out'.length ≤ i'.val + j'.val ∧
      (i'.val = a.length ∨ j'.val = b.length) ⦄ := by
  unfold index.merge_ids_loop0
  simp only []
  split
  · split
    · step as ⟨ x, hx ⟩
      step as ⟨ y, hy ⟩
      have hda := drop_cons_of_lt a.val i.val (by scalar_tac)
      have hdb := drop_cons_of_lt b.val j.val (by scalar_tac)
      rw [← hx] at hda; rw [← hy] at hdb
      step as ⟨ o, hlt, heq, hgt ⟩
      rw [hda, hdb, mergeL_cons_cons]
      split
      · step as ⟨ out1, hout1 ⟩
        step as ⟨ i3, hi3 ⟩
        step as ⟨ o', i', j', h1, h2, h3, h4, h5 ⟩
        · simp [alloc.vec.Vec.length, hout1] at *; scalar_tac
        · refine ⟨?_, h2, h3, h4, h5⟩
          rw [h1, hout1, hi3, if_pos (hlt.mp rfl), hdb]; simp
      · step as ⟨ out1, hout1 ⟩
        step as ⟨ i3, hi3 ⟩
        step as ⟨ j1, hj1 ⟩
        step as ⟨ o', i', j', h1, h2, h3, h4, h5 ⟩
        · simp [alloc.vec.Vec.length, hout1] at *; scalar_tac
        · refine ⟨?_, h2, h3, h4, h5⟩
          have hxy : x = y := heq.mp rfl
          subst hxy
          rw [h1, hout1, hi3, hj1, if_neg (lt_irrefl _), if_neg (lt_irrefl _)]; simp
      · step as ⟨ out1, hout1 ⟩
        step as ⟨ j1, hj1 ⟩
        step as ⟨ o', i', j', h1, h2, h3, h4, h5 ⟩
        · simp [alloc.vec.Vec.length, hout1] at *; scalar_tac
        · refine ⟨?_, h2, h3, h4, h5⟩
          have hyx := hgt.mp rfl
          rw [h1, hout1, hj1, if_neg (not_lt.mpr hyx.le), if_pos hyx, hda]; simp
    · simp; scalar_tac
  · simp; scalar_tac
termination_by (a.length - i.val) + (b.length - j.val)
decreasing_by all_goals scalar_decr_tac

@[step]
theorem index.merge_ids_loop1_spec (a : Slice index.VersionId)
    (out : alloc.vec.Vec index.VersionId) (i : Usize)
    (hi : i.val ≤ a.length) (hcap : out.length + (a.length - i.val) ≤ Usize.max) :
    index.merge_ids_loop1 a out i ⦃ r => r.val = out.val ++ a.val.drop i.val ⦄ := by
  unfold index.merge_ids_loop1
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have hda := drop_cons_of_lt a.val i.val (by scalar_tac)
    rw [← hx] at hda
    step as ⟨ out1, hout1 ⟩
    step as ⟨ i2, hi2 ⟩
    step as ⟨ r, hr ⟩
    · simp [alloc.vec.Vec.length, hout1] at *; scalar_tac
    · rw [hr, hout1, hda, hi2]; simp
  · have : a.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by a.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem index.merge_ids_loop2_spec (b : Slice index.VersionId)
    (out : alloc.vec.Vec index.VersionId) (j : Usize)
    (hj : j.val ≤ b.length) (hcap : out.length + (b.length - j.val) ≤ Usize.max) :
    index.merge_ids_loop2 b out j ⦃ r => r.val = out.val ++ b.val.drop j.val ⦄ := by
  unfold index.merge_ids_loop2
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have hdb := drop_cons_of_lt b.val j.val (by scalar_tac)
    rw [← hx] at hdb
    step as ⟨ out1, hout1 ⟩
    step as ⟨ j1, hj1 ⟩
    step as ⟨ r, hr ⟩
    · simp [alloc.vec.Vec.length, hout1] at *; scalar_tac
    · rw [hr, hout1, hdb, hj1]; simp
  · have : b.val.drop j.val = [] := by simp; scalar_tac
    simp [this]
termination_by b.length - j.val
decreasing_by all_goals scalar_decr_tac

/-- The extracted `merge_ids` is the sorted union `mergeL` (when the result fits in memory). -/
@[step]
theorem index.merge_ids_spec (a b : Slice index.VersionId)
    (hcap : a.length + b.length ≤ Usize.max) :
    index.merge_ids a b ⦃ r => r.val = mergeL idkey a.val b.val ⦄ := by
  unfold index.merge_ids
  step as ⟨ out, i, j, h1, h2, h3, h4, h5 ⟩
  step as ⟨ out1, hout1 ⟩
  step as ⟨ r, hr ⟩
  rw [hr, hout1]
  simp only [List.drop_zero, alloc.vec.Vec.new, alloc.vec.Vec.from_val, List.nil_append] at h1
  rw [← h1]
  rcases h5 with h5 | h5
  · have : a.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
  · have : b.val.drop j.val = [] := by simp; scalar_tac
    simp [this]

/-- Merging id lists commutes (Property 7, the code level, for the forgotten ids). -/
theorem index.merge_ids_comm (a b : Slice index.VersionId)
    (ha : SortedBy idkey a.val) (hb : SortedBy idkey b.val)
    (hcap : a.length + b.length ≤ Usize.max) :
    index.merge_ids a b ⦃ r1 => index.merge_ids b a ⦃ r2 => r1 = r2 ⦄ ⦄ := by
  apply WP.spec_mono (index.merge_ids_spec a b hcap); intro r1 hr1
  apply WP.spec_mono (index.merge_ids_spec b a (by omega)); intro r2 hr2
  apply alloc.vec.Vec.ext
  rw [hr1, hr2, mergeL_comm idkey_inj _ _ ha hb]

/-- Merging an id list with itself changes nothing. -/
theorem index.merge_ids_idem (a : Slice index.VersionId) (ha : SortedBy idkey a.val)
    (hcap : a.length + a.length ≤ Usize.max) :
    index.merge_ids a a ⦃ r => r.val = a.val ⦄ := by
  apply WP.spec_mono (index.merge_ids_spec a a hcap); intro r hr
  rw [hr, mergeL_idem idkey_inj _ ha]

/-- Merging id lists is associative. -/
theorem index.merge_ids_assoc (a b c : Slice index.VersionId)
    (ha : SortedBy idkey a.val) (hb : SortedBy idkey b.val) (hc : SortedBy idkey c.val)
    (hcap : a.length + b.length + c.length ≤ Usize.max) :
    index.merge_ids a b ⦃ ab => index.merge_ids b c ⦃ bc =>
      index.merge_ids (alloc.vec.Vec.deref ab) c ⦃ l =>
        index.merge_ids a (alloc.vec.Vec.deref bc) ⦃ r => l = r ⦄ ⦄ ⦄ ⦄ := by
  apply WP.spec_mono (index.merge_ids_spec a b (by omega)); intro ab hab
  apply WP.spec_mono (index.merge_ids_spec b c (by omega)); intro bc hbc
  have lab := length_mergeL_le idkey a.val b.val
  have lbc := length_mergeL_le idkey b.val c.val
  apply WP.spec_mono (index.merge_ids_spec _ c (by simp only [Slice.length, Vec.deref_val, hab]; simp only [Slice.length] at hcap; omega)); intro l hl
  apply WP.spec_mono (index.merge_ids_spec a _ (by simp only [Slice.length, Vec.deref_val, hbc]; simp only [Slice.length] at hcap; omega)); intro r hr
  apply alloc.vec.Vec.ext
  rw [hl, hr, Vec.deref_val, Vec.deref_val, hab, hbc, mergeL_assoc idkey_inj _ _ _ ha hb hc]

end StorageCore
