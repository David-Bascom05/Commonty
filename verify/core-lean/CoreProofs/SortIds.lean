import CoreProofs.MergeIds
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

abbrev VId := index.VersionId

/-- Runs of the bottom-up merge sort: each sorted, together holding exactly the members of `S`,
with total length at most `cap`. -/
def Good (R : List (alloc.vec.Vec VId)) (S : List VId) (cap : ℕ) : Prop :=
  (∀ r ∈ R, SortedBy idkey r.val) ∧ (∀ x, (∃ r ∈ R, x ∈ r.val) ↔ x ∈ S) ∧
  (R.map (·.length)).sum ≤ cap

theorem vec_one_val (vi : VId) :
    (alloc.slice.Slice.into_vec (Std.Array.to_slice (Array.make 1#usize [vi] : Std.Array VId 1#usize))).val
      = [vi] := by
  simp [alloc.slice.Slice.into_vec, Std.Array.to_slice, Array.make, alloc.vec.Vec.val]

@[step]
theorem index.sort_ids_loop0_spec (v : Slice VId) (runs : alloc.vec.Vec (alloc.vec.Vec VId))
    (i : Usize) (hi : i.val ≤ v.length) (hg : Good runs.val (v.val.take i.val) i.val)
    (hl : runs.length = i.val) :
    index.sort_ids_loop0 v runs i ⦃ r => Good r.val v.val v.length ∧ r.length = v.length ⦄ := by
  unfold index.sort_ids_loop0
  simp only []
  split
  · have hil : i.val < v.val.length := by scalar_tac
    step as ⟨ vi, hvi ⟩
    simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
    have htake : v.val.take (i.val + 1) = v.val.take i.val ++ [vi] := by
      rw [hvi]; exact List.take_succ_eq_append_getElem hil
    step as ⟨ r1, hr1 ⟩
    step as ⟨ i2, hi2 ⟩
    step
    · obtain ⟨h1, h2, h3⟩ := hg
      rw [hr1, hi2, htake]
      refine ⟨fun r hr => ?_, fun x => ?_, ?_⟩
      · rcases List.mem_append.mp hr with hr | hr
        · exact h1 r hr
        · simp at hr; subst hr; rw [vec_one_val]; simp [SortedBy]
      · simp only [List.mem_append, List.mem_singleton]
        constructor
        · rintro ⟨r, hr | rfl, hx⟩
          · exact Or.inl ((h2 x).mp ⟨r, hr, hx⟩)
          · right; simpa [vec_one_val] using hx
        · rintro (hx | rfl)
          · obtain ⟨r, hr, hxr⟩ := (h2 x).mpr hx; exact ⟨r, Or.inl hr, hxr⟩
          · exact ⟨_, Or.inr rfl, by simp [vec_one_val]⟩
      · simp [vec_one_val, alloc.vec.Vec.length] at h3 ⊢; omega
    · simp [alloc.vec.Vec.length, hr1] at *; scalar_tac
    · exact ⟨‹_›, ‹_›⟩
  · have : i.val = v.length := by scalar_tac
    rw [WP.spec_ok]
    have : v.val.take i.val = v.val := by simp; scalar_tac
    rw [this] at hg
    exact ⟨by simpa [show i.val = v.length by scalar_tac] using hg, by scalar_tac⟩
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

def flat (R : List (alloc.vec.Vec VId)) : List VId := (R.map (·.val)).flatten
def lens (R : List (alloc.vec.Vec VId)) : ℕ := (R.map (·.length)).sum

theorem lens_take_succ (R : List (alloc.vec.Vec VId)) (j : ℕ) (h : j < R.length) :
    lens (R.take (j + 1)) = lens (R.take j) + R[j].length := by
  rw [List.take_succ_eq_append_getElem h]; unfold lens; rw [List.map_append, List.sum_append]; simp

theorem flat_take_succ (R : List (alloc.vec.Vec VId)) (j : ℕ) (h : j < R.length) :
    flat (R.take (j + 1)) = flat (R.take j) ++ R[j].val := by
  rw [List.take_succ_eq_append_getElem h]; unfold flat; rw [List.map_append, List.flatten_append]; simp

theorem lens_take_le (R : List (alloc.vec.Vec VId)) (j : ℕ) : lens (R.take j) ≤ lens R := by
  have : lens R = lens (R.take j) + lens (R.drop j) := by
    conv => lhs; rw [← List.take_append_drop j R]
    unfold lens; rw [List.map_append, List.sum_append]
  omega

@[step]
theorem index.sort_ids_loop1_loop0_spec (runs next : alloc.vec.Vec (alloc.vec.Vec VId)) (j : Usize)
    (hsorted : ∀ r ∈ runs.val, SortedBy idkey r.val) (hcap : lens runs.val ≤ Usize.max)
    (hj : j.val ≤ runs.length) (hev : j.val = 2 * next.length) (hrl' : runs.length < Usize.max)
    (hg : Good next.val (flat (runs.val.take j.val)) (lens (runs.val.take j.val))) :
    index.sort_ids_loop1_loop0 runs next j ⦃ n' j' =>
      j'.val ≤ runs.length ∧ runs.length ≤ j'.val + 1 ∧ j'.val = 2 * n'.length ∧
      Good n'.val (flat (runs.val.take j'.val)) (lens (runs.val.take j'.val)) ⦄ := by
  unfold index.sort_ids_loop1_loop0
  have hrl := runs.property
  step as ⟨ i, hi ⟩
  split
  · have hjl : j.val < runs.val.length := by scalar_tac
    have hil : i.val < runs.val.length := by scalar_tac
    step as ⟨ a, ha ⟩
    step as ⟨ b, hb ⟩
    have hsa := hsorted a (by rw [ha]; exact List.getElem_mem _)
    have hsb := hsorted b (by rw [hb]; exact List.getElem_mem _)
    have h2 : lens (runs.val.take (j.val + 2)) = lens (runs.val.take j.val) + a.length + b.length := by
      rw [show j.val + 2 = (j.val + 1) + 1 by omega, lens_take_succ _ _ (by omega),
        lens_take_succ _ _ hjl, ← ha]
      have : runs.val[j.val + 1] = b := by rw [hb]; congr 1; scalar_tac
      rw [this]
    have hab : a.length + b.length ≤ Usize.max := by
      have := lens_take_le runs.val (j.val + 2); omega
    step as ⟨ m, hm ⟩
    · simpa [Slice.length] using hab
    simp only [Vec.deref_val] at hm
    have hnl : next.length < Usize.max := by scalar_tac
    step as ⟨ n1, hn1 ⟩
    step as ⟨ j1, hj1 ⟩
    have hf2 : flat (runs.val.take (j.val + 2)) = flat (runs.val.take j.val) ++ a.val ++ b.val := by
      rw [show j.val + 2 = (j.val + 1) + 1 by omega, flat_take_succ _ _ (by omega),
        flat_take_succ _ _ hjl, ← ha]
      have : runs.val[j.val + 1] = b := by rw [hb]; congr 1; scalar_tac
      rw [this]
    have hgood : Good n1.val (flat (runs.val.take j1.val)) (lens (runs.val.take j1.val)) := by
      obtain ⟨g1, g2, g3⟩ := hg
      rw [hj1, hf2, h2, hn1]
      refine ⟨fun r hr => ?_, fun x => ?_, ?_⟩
      · rcases List.mem_append.mp hr with hr | hr
        · exact g1 r hr
        · simp at hr; subst hr; rw [hm]; exact mergeL_sorted idkey_inj _ _ hsa hsb
      · simp only [List.mem_append, List.mem_singleton]
        constructor
        · rintro ⟨r, hr | rfl, hx⟩
          · exact Or.inl (Or.inl ((g2 x).mp ⟨r, hr, hx⟩))
          · rw [hm, mem_mergeL idkey_inj] at hx; tauto
        · rintro ((hx | hx) | hx)
          · obtain ⟨r, hr, hxr⟩ := (g2 x).mpr hx; exact ⟨r, Or.inl hr, hxr⟩
          · exact ⟨m, Or.inr rfl, by rw [hm, mem_mergeL idkey_inj]; left; exact hx⟩
          · exact ⟨m, Or.inr rfl, by rw [hm, mem_mergeL idkey_inj]; right; exact hx⟩
      · have := length_mergeL_le idkey a.val b.val
        simp [lens, alloc.vec.Vec.length, hm] at g3 ⊢
        omega
    have hev' : j1.val = 2 * n1.length := by
      simp only [alloc.vec.Vec.length, hn1, List.length_append, List.length_singleton] at *; omega
    have hj1l : j1.val ≤ runs.length := by scalar_tac
    step
    all_goals first | exact hgood | exact hev' | exact hj1l | exact ⟨‹_›, ‹_›, ‹_›, ‹_›⟩ | scalar_tac
  · rw [WP.spec_ok]
    exact ⟨hj, by scalar_tac, hev, hg⟩
termination_by runs.length - j.val
decreasing_by all_goals scalar_decr_tac

theorem mem_flat (R : List (alloc.vec.Vec VId)) (x : VId) : x ∈ flat R ↔ ∃ r ∈ R, x ∈ r.val := by
  simp [flat]

theorem good_trans {N R : List (alloc.vec.Vec VId)} {S : List VId} {cap : ℕ}
    (hN : Good N (flat R) (lens R)) (hR : Good R S cap) : Good N S cap :=
  ⟨hN.1, fun x => (hN.2.1 x).trans ((mem_flat R x).trans (hR.2.1 x)), le_trans hN.2.2 hR.2.2⟩

theorem clone_vid_spec (v : alloc.vec.Vec VId) :
    alloc.vec.CloneVec.clone index.VersionId.Insts.CoreCloneClone v ⦃ w => w = v ⦄ := by
  unfold alloc.vec.CloneVec.clone
  apply WP.spec_bind (Slice.clone_spec (fun x _ => rfl))
  intro s hs; simp [← hs]

@[step]
theorem index.sort_ids_loop1_spec (runs : alloc.vec.Vec (alloc.vec.Vec VId)) (S : List VId) (cap : ℕ)
    (hg : Good runs.val S cap) (hcap : cap ≤ Usize.max) (hrl : runs.length < Usize.max) :
    index.sort_ids_loop1 runs ⦃ r => Good r.val S cap ∧ r.length ≤ 1 ⦄ := by
  unfold index.sort_ids_loop1
  have hlens : lens runs.val ≤ Usize.max := le_trans hg.2.2 hcap
  simp only []
  split
  · rename_i hgt
    step as ⟨ next, j, h1, h2, h3, h4 ⟩
    · exact hg.1
    · simp [Good, flat, lens]
    split
    · rename_i hjl
      have hjl' : j.val = runs.length - 1 := by scalar_tac
      step as ⟨ v, hv ⟩
      step with clone_vid_spec v as ⟨ w, hw ⟩
      subst w
      step as ⟨ n1, hn1 ⟩
      have hgood : Good n1.val S cap := by
        apply good_trans _ hg
        have hall : runs.val.take (j.val + 1) = runs.val := by
          rw [List.take_of_length_le]; scalar_tac
        rw [hn1, ← hall, flat_take_succ _ _ (by scalar_tac), lens_take_succ _ _ (by scalar_tac), ← hv]
        obtain ⟨g1, g2, g3⟩ := h4
        refine ⟨fun r hr => ?_, fun x => ?_, ?_⟩
        · rcases List.mem_append.mp hr with hr | hr
          · exact g1 r hr
          · simp at hr; subst hr; exact hg.1 _ (by rw [hv]; exact List.getElem_mem _)
        · simp only [List.mem_append, List.mem_singleton]
          constructor
          · rintro ⟨r, hr | rfl, hx⟩
            · exact Or.inl ((g2 x).mp ⟨r, hr, hx⟩)
            · exact Or.inr hx
          · rintro (hx | hx)
            · obtain ⟨r, hr, hxr⟩ := (g2 x).mpr hx; exact ⟨r, Or.inl hr, hxr⟩
            · exact ⟨v, Or.inr rfl, hx⟩
        · simp [lens, alloc.vec.Vec.length] at g3 ⊢; omega
      have hn1l : n1.length < Usize.max := by
        have : n1.val.length = next.val.length + 1 := by simp [hn1]
        have : next.val.length = next.length := rfl
        scalar_tac
      have hdec : n1.length < runs.length := by
        have : n1.val.length = next.val.length + 1 := by simp [hn1]
        have : next.val.length = next.length := rfl
        scalar_tac
      apply WP.spec_mono (index.sort_ids_loop1_spec n1 S cap hgood hcap hn1l)
      intro r hr; exact hr
    · rename_i hjl
      have hall : runs.val.take j.val = runs.val := by rw [List.take_of_length_le]; scalar_tac
      rw [hall] at h4
      have hgood : Good next.val S cap := good_trans h4 hg
      have hnl : next.length < Usize.max := by scalar_tac
      have hdec : next.length < runs.length := by scalar_tac
      apply WP.spec_mono (index.sort_ids_loop1_spec next S cap hgood hcap hnl)
      intro r hr; exact hr
  · rw [WP.spec_ok]; exact ⟨hg, by scalar_tac⟩
termination_by runs.length
decreasing_by all_goals (simp_wf; exact hdec)

/-- `sort_ids` makes any list canonical: strictly ascending by id, with exactly its members
(repeats dropped). -/
@[step]
theorem index.sort_ids_spec (v : Slice VId) (hv : v.length < Usize.max) :
    index.sort_ids v ⦃ r => SortedBy idkey r.val ∧ ∀ x, x ∈ r.val ↔ x ∈ v.val ⦄ := by
  unfold index.sort_ids
  step as ⟨ runs, hg, hl ⟩
  · simp [Good, lens]
  step with index.sort_ids_loop1_spec runs v.val v.length hg (by scalar_tac) (by scalar_tac)
    as ⟨ r1, hg1, hl1 ⟩
  split
  · step as ⟨ w, hw ⟩
    step with clone_vid_spec w as ⟨ u, hu ⟩
    subst u
    have hmem : w ∈ r1.val := by rw [hw]; exact List.getElem_mem _
    refine ⟨hg1.1 w hmem, fun x => ?_⟩
    rw [← hg1.2.1 x]
    constructor
    · intro hx; exact ⟨w, hmem, hx⟩
    · rintro ⟨r, hr, hxr⟩
      have : r1.val.length = 1 := by scalar_tac
      obtain ⟨a, ha⟩ := List.length_eq_one_iff.mp this
      rw [ha] at hr hmem; simp at hr hmem; subst hr; subst hmem; exact hxr
  · rw [WP.spec_ok]
    have : r1.val = [] := by
      have : r1.val.length = 0 := by scalar_tac
      exact List.eq_nil_of_length_eq_zero this
    refine ⟨by simp [SortedBy], fun x => ?_⟩
    rw [← hg1.2.1 x, this]; simp

end StorageCore
