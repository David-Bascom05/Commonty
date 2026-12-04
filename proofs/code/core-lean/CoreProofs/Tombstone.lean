import CoreProofs.SortIds
import CoreProofs.MergeVersions
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

deriving instance DecidableEq for index.VersionId

theorem mem_take_lt_id {l : List VId} (hs : SortedBy idkey l) {mid : ℕ} (hmid : mid < l.length)
    {h : VId} (hlt : idkey l[mid] < idkey h) :
    ∀ x ∈ l.take (mid + 1), idkey x < idkey h := by
  intro x hx
  obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hx
  simp only [List.length_take] at hj
  simp only [List.getElem_take]
  rcases Nat.lt_or_ge j mid with hjm | hjm
  · exact lt_trans ((List.pairwise_iff_getElem.mp (show List.Pairwise _ l from hs)) j mid (by omega) hmid hjm) hlt
  · have : j = mid := by omega
    subst this; exact hlt

theorem mem_drop_gt_id {l : List VId} (hs : SortedBy idkey l) {mid : ℕ} (hmid : mid < l.length)
    {h : VId} (hgt : idkey h < idkey l[mid]) :
    ∀ x ∈ l.drop mid, idkey h < idkey x := by
  intro x hx
  obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hx
  simp only [List.length_drop] at hj
  simp only [List.getElem_drop]
  rcases Nat.eq_zero_or_pos j with h0 | h0
  · subst h0; simpa using hgt
  · exact lt_trans hgt ((List.pairwise_iff_getElem.mp (show List.Pairwise _ l from hs)) mid (mid + j) hmid (by omega) (by omega))

@[step]
theorem index.contains_id_loop_spec (sorted : Slice VId) (h : VId) (lo hi : Usize)
    (hs : SortedBy idkey sorted.val) (hlo : lo.val ≤ hi.val) (hhi : hi.val ≤ sorted.length)
    (hbelow : ∀ x ∈ sorted.val.take lo.val, idkey x < idkey h)
    (habove : ∀ x ∈ sorted.val.drop hi.val, idkey h < idkey x) :
    index.contains_id_loop sorted h lo hi ⦃ b => b = true ↔ h ∈ sorted.val ⦄ := by
  unfold index.contains_id_loop
  split
  · step as ⟨ d, hd ⟩
    step as ⟨ half, hhalf ⟩
    step as ⟨ mid, hmid ⟩
    have hmid' : mid.val < sorted.length := by scalar_tac
    step as ⟨ a, ha ⟩
    step as ⟨ o, hlt, heq, hgt ⟩
    split
    · step as ⟨ lo1, hlo1 ⟩
      step
      · rw [hlo1]
        exact mem_take_lt_id hs hmid' (by rw [← ha]; exact hlt.mp rfl)
      · assumption
    · have : h ∈ sorted.val := by rw [← heq.mp rfl, ha]; exact List.getElem_mem _
      simp [this]
    · step
      · exact mem_drop_gt_id hs hmid' (by rw [← ha]; exact hgt.mp rfl)
      · assumption
  · have heqlh : lo.val = hi.val := by scalar_tac
    simp
    intro hm
    rw [← List.take_append_drop lo.val sorted.val, List.mem_append] at hm
    rcases hm with hm | hm
    · exact lt_irrefl _ (hbelow h hm)
    · rw [heqlh] at hm; exact lt_irrefl _ (habove h hm)
termination_by hi.val - lo.val
decreasing_by all_goals scalar_decr_tac


@[step]
theorem index.contains_id_spec (sorted : Slice VId) (h : VId) (hs : SortedBy idkey sorted.val) :
    index.contains_id sorted h ⦃ b => b = true ↔ h ∈ sorted.val ⦄ := by
  unfold index.contains_id
  step*
  · simp
  · simp

@[step]
theorem index.parents_loop_spec (idx : index.Index) (ps : alloc.vec.Vec VId) (i : Usize)
    (hi : i.val ≤ idx.versions.length)
    (hps : ps.val = (idx.versions.val.take i.val).filterMap (·.parent)) :
    index.parents_loop idx ps i ⦃ r => r.val = idx.versions.val.filterMap (·.parent) ⦄ := by
  unfold index.parents_loop
  simp only []
  split
  · have hil : i.val < idx.versions.val.length := by scalar_tac
    step as ⟨ v, hv ⟩
    have htake : idx.versions.val.take (i.val + 1) = idx.versions.val.take i.val ++ [v] := by
      rw [hv]; exact List.take_succ_eq_append_getElem hil
    have hpl : ps.length ≤ i.val := by
      simp only [alloc.vec.Vec.length, hps]
      exact (List.length_filterMap_le _ _).trans (by simp)
    cases hp : v.parent with
    | none =>
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      step as ⟨ i2, hi2 ⟩
      step
      · rw [hi2, htake, List.filterMap_append, hps]; simp [hp]
      · assumption
    | some p =>
      simp only []
      step as ⟨ ps1, hps1 ⟩
      step as ⟨ i2, hi2 ⟩
      step
      · rw [hi2, htake, List.filterMap_append, hps1, hps]; simp [hp]
      · assumption
  · rw [WP.spec_ok]
    have : idx.versions.val.take i.val = idx.versions.val := by simp; scalar_tac
    rw [hps, this]
termination_by idx.versions.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- Every id some version names as parent, canonical. -/
@[step]
theorem index.parents_spec (idx : index.Index) (h : idx.versions.length < Usize.max) :
    index.parents idx ⦃ r => SortedBy idkey r.val ∧
      ∀ x, x ∈ r.val ↔ x ∈ idx.versions.val.filterMap (·.parent) ⦄ := by
  unfold index.parents
  step as ⟨ ps, hps ⟩
  · simp
  have hl : ps.val.length < Usize.max := by
    rw [hps]; exact lt_of_le_of_lt (List.length_filterMap_le _ _) h
  step as ⟨ r, h1, h2 ⟩
  · simpa [Slice.length] using hl
  refine ⟨h1, fun x => ?_⟩
  rw [h2]; simp [hps]

@[step]
theorem index.heads_loop_spec (idx : index.Index) (ps : alloc.vec.Vec VId) (out : alloc.vec.Vec Bool)
    (i : Usize) (hs : SortedBy idkey ps.val) (hi : i.val ≤ idx.versions.length)
    (hout : out.val = (idx.versions.val.take i.val).map (fun v => decide (v.id ∉ ps.val))) :
    index.heads_loop idx ps out i ⦃ r =>
      r.val = idx.versions.val.map (fun v => decide (v.id ∉ ps.val)) ⦄ := by
  unfold index.heads_loop
  simp only []
  split
  · have hil : i.val < idx.versions.val.length := by scalar_tac
    step as ⟨ v, hv ⟩
    have htake : idx.versions.val.take (i.val + 1) = idx.versions.val.take i.val ++ [v] := by
      rw [hv]; exact List.take_succ_eq_append_getElem hil
    step as ⟨ b, hb ⟩
    · simpa using hs
    simp only [Vec.deref_val] at hb
    have hol : out.length < Usize.max := by
      have : out.val.length = i.val := by rw [hout]; simp; omega
      scalar_tac
    step as ⟨ o1, ho1 ⟩
    step as ⟨ i2, hi2 ⟩
    step
    · rw [hi2, htake, List.map_append, ho1, hout]
      simp only [List.map_cons, List.map_nil]
      congr 2
      by_cases hc : v.id ∈ ps.val <;> simp_all
    · assumption
  · rw [WP.spec_ok]
    have : idx.versions.val.take i.val = idx.versions.val := by simp; scalar_tac
    rw [hout, this]
termination_by idx.versions.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- Heads: version `i` is a head exactly when no version of the index names it as parent
(the proof model's `¬ Superseded`). -/
theorem index.heads_spec (idx : index.Index) (h : idx.versions.length < Usize.max) :
    index.heads idx ⦃ r =>
      r.val = idx.versions.val.map (fun v =>
        decide (v.id ∉ idx.versions.val.filterMap (·.parent))) ⦄ := by
  unfold index.heads
  step as ⟨ ps, h1, h2 ⟩
  step as ⟨ r, hr ⟩
  · simp
  rw [hr]
  congr 1; funext v
  simp [h2]

theorem clone_versions_spec (v : alloc.vec.Vec index.Version) :
    alloc.vec.CloneVec.clone index.Version.Insts.CoreCloneClone v ⦃ w => w = v ⦄ := by
  unfold alloc.vec.CloneVec.clone Slice.clone List.clone
  have hm := List.mapM_with_length_spec (l := v.slice.val) (f := index.Version.Insts.CoreCloneClone.clone)
    (post := fun i y => ∃ h : i < v.slice.val.length, y = v.slice.val[i])
    (fun i hi => by
      apply WP.spec_mono (index.Version.clone_spec _)
      intro y hy; exact ⟨hi, hy⟩)
  step with hm as ⟨ l, hl ⟩
  cases v with
  | mk sl =>
    simp only [alloc.vec.Vec.mk.injEq]
    apply Slice.eq_iff _ _ |>.mpr
    simp only [Slice.from_val]
    apply List.ext_getElem (by rw [l.property])
    intro n h1 h2
    obtain ⟨_, he⟩ := hl n h1
    exact he

/-- Tombstones: `forget` keeps every version and every id already forgotten, adds exactly the
given ids, and keeps the forgotten list canonical. -/
theorem index.forget_spec (idx : index.Index) (ids : Slice VId)
    (hf : SortedBy idkey idx.forgotten.val)
    (hcap : idx.forgotten.length + ids.length < Usize.max) :
    index.forget idx ids ⦃ r =>
      r.versions = idx.versions ∧ SortedBy idkey r.forgotten.val ∧
      ∀ x, x ∈ r.forgotten.val ↔ x ∈ idx.forgotten.val ∨ x ∈ ids.val ⦄ := by
  unfold index.forget
  step with clone_versions_spec idx.versions as ⟨ v, hv ⟩
  step as ⟨ s, hs1, hs2 ⟩
  have hsl : s.val.length ≤ ids.val.length := by
    have hnd : s.val.Nodup := by
      unfold SortedBy at hs1
      exact hs1.imp (fun hlt heq => by subst heq; exact lt_irrefl _ hlt)
    rw [← List.toFinset_card_of_nodup hnd]
    refine le_trans (Finset.card_le_card (fun x hx => ?_)) (List.toFinset_card_le _)
    simp only [List.mem_toFinset] at hx ⊢; exact (hs2 x).mp hx
  step as ⟨ m, hm ⟩
  · simp [Slice.length]; scalar_tac
  simp only [Vec.deref_val] at hm
  refine ⟨hv, ?_, fun x => ?_⟩
  · rw [hm]; exact mergeL_sorted idkey_inj _ _ hf hs1
  · rw [hm, mem_mergeL idkey_inj, hs2]

theorem index.copy_parent_spec (p : Option index.VersionId) :
    index.copy_parent p ⦃ q => q = p ⦄ := by
  unfold index.copy_parent
  cases p <;> simp

end StorageCore
