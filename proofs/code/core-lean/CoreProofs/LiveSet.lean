import CoreProofs.GC
import CoreProofs.MergeL
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

theorem hkey_inj' : ∀ a b : Hash, hkey a = hkey b → a = b := fun _ _ h => hkey_inj.mp h

theorem drop_cons_of_lt' {β : Type} (l : List β) (i : ℕ) (h : i < l.length) :
    l.drop i = l[i] :: l.drop (i + 1) := List.drop_eq_getElem_cons h

@[step]
theorem gc.live_set_loop0_spec (referenced pinned : Slice Hash)
    (out : alloc.vec.Vec Hash) (i j : Usize)
    (hi : i.val ≤ referenced.length) (hj : j.val ≤ pinned.length) (hout : out.length ≤ i.val + j.val)
    (hcap : referenced.length + pinned.length ≤ Usize.max) :
    gc.live_set_loop0 referenced pinned out i j ⦃ out' i' j' =>
      out'.val ++ mergeL hkey (referenced.val.drop i'.val) (pinned.val.drop j'.val) =
        out.val ++ mergeL hkey (referenced.val.drop i.val) (pinned.val.drop j.val) ∧
      i'.val ≤ referenced.length ∧ j'.val ≤ pinned.length ∧ out'.length ≤ i'.val + j'.val ∧
      (i'.val = referenced.length ∨ j'.val = pinned.length) ⦄ := by
  unfold gc.live_set_loop0
  simp only []
  split
  · split
    · step as ⟨ x, hx ⟩
      step as ⟨ y, hy ⟩
      have hda := drop_cons_of_lt' referenced.val i.val (by scalar_tac)
      have hdb := drop_cons_of_lt' pinned.val j.val (by scalar_tac)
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
termination_by (referenced.length - i.val) + (pinned.length - j.val)
decreasing_by all_goals scalar_decr_tac

@[step]
theorem gc.live_set_loop1_spec (referenced : Slice Hash)
    (out : alloc.vec.Vec Hash) (i : Usize)
    (hi : i.val ≤ referenced.length) (hcap : out.length + (referenced.length - i.val) ≤ Usize.max) :
    gc.live_set_loop1 referenced out i ⦃ r => r.val = out.val ++ referenced.val.drop i.val ⦄ := by
  unfold gc.live_set_loop1
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have hda := drop_cons_of_lt' referenced.val i.val (by scalar_tac)
    rw [← hx] at hda
    step as ⟨ out1, hout1 ⟩
    step as ⟨ i2, hi2 ⟩
    step as ⟨ r, hr ⟩
    · simp [alloc.vec.Vec.length, hout1] at *; scalar_tac
    · rw [hr, hout1, hda, hi2]; simp
  · have : referenced.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by referenced.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem gc.live_set_loop2_spec (pinned : Slice Hash)
    (out : alloc.vec.Vec Hash) (j : Usize)
    (hj : j.val ≤ pinned.length) (hcap : out.length + (pinned.length - j.val) ≤ Usize.max) :
    gc.live_set_loop2 pinned out j ⦃ r => r.val = out.val ++ pinned.val.drop j.val ⦄ := by
  unfold gc.live_set_loop2
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have hdb := drop_cons_of_lt' pinned.val j.val (by scalar_tac)
    rw [← hx] at hdb
    step as ⟨ out1, hout1 ⟩
    step as ⟨ j1, hj1 ⟩
    step as ⟨ r, hr ⟩
    · simp [alloc.vec.Vec.length, hout1] at *; scalar_tac
    · rw [hr, hout1, hdb, hj1]; simp
  · have : pinned.val.drop j.val = [] := by simp; scalar_tac
    simp [this]
termination_by pinned.length - j.val
decreasing_by all_goals scalar_decr_tac

/-- The extracted `merge_ids` is the sorted union `mergeL` (when the result fits in memory). -/
@[step]
theorem gc.live_set_spec (referenced pinned : Slice Hash)
    (hcap : referenced.length + pinned.length ≤ Usize.max) :
    gc.live_set referenced pinned ⦃ r => r.val = mergeL hkey referenced.val pinned.val ⦄ := by
  unfold gc.live_set
  step as ⟨ out, i, j, h1, h2, h3, h4, h5 ⟩
  step as ⟨ out1, hout1 ⟩
  step as ⟨ r, hr ⟩
  rw [hr, hout1]
  simp only [List.drop_zero, alloc.vec.Vec.new, alloc.vec.Vec.from_val, List.nil_append] at h1
  rw [← h1]
  rcases h5 with h5 | h5
  · have : referenced.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
  · have : pinned.val.drop j.val = [] := by simp; scalar_tac
    simp [this]


/-- `live_set` is the sorted union of referenced and pinned: nothing either side protects is
missing from it, and it stays sorted for `deletable`'s binary search. -/
theorem gc.live_set_union (referenced pinned : Slice Hash)
    (hr : HSorted referenced.val) (hp : HSorted pinned.val)
    (hcap : referenced.length + pinned.length ≤ Usize.max) :
    gc.live_set referenced pinned ⦃ r => HSorted r.val ∧
      ∀ x, x ∈ r.val ↔ x ∈ referenced.val ∨ x ∈ pinned.val ⦄ := by
  apply WP.spec_mono (gc.live_set_spec referenced pinned hcap)
  intro r h
  rw [h]
  exact ⟨mergeL_sorted hkey_inj' _ _ hr hp, mem_mergeL hkey_inj' _ _⟩

@[step]
theorem gc.bundle_fate_loop1_spec (chunks live : Slice Hash) (any : Bool) (j : Usize)
    (hl : HSorted live.val) (hj : j.val ≤ chunks.length) :
    gc.bundle_fate_loop1 chunks live any j ⦃ r =>
      r = true ↔ (any = true ∨ ∃ c ∈ chunks.val.drop j.val, c ∈ live.val) ⦄ := by
  unfold gc.bundle_fate_loop1
  simp only []
  split
  · step as ⟨ a, ha ⟩
    have hd := drop_cons_of_lt' chunks.val j.val (by scalar_tac)
    rw [← ha] at hd
    step as ⟨ b, hb ⟩
    have hany : (if b = true then ok true else ok any) ⦃ x => x = true ↔ (any = true ∨ a ∈ live.val) ⦄ := by
      split <;> simp_all
    step with hany as ⟨ a1, ha1 ⟩
    step as ⟨ j1, hj1 ⟩
    step as ⟨ r, hr ⟩
    rw [hr, ha1, hj1, hd]
    simp only [List.mem_cons, exists_eq_or_imp]
    tauto
  · have : chunks.val.drop j.val = [] := by simp; scalar_tac
    simp [this]
termination_by chunks.length - j.val
decreasing_by all_goals scalar_decr_tac

/-- Saturating u128 addition. -/
@[step]
theorem gc.add_u128_spec (a b : U128) :
    gc.add_u128 a b ⦃ r => r.val = min (a.val + b.val) U128.max ⦄ := by
  unfold gc.add_u128
  simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
  have h := U128.checked_add_bv_spec a b
  have hmx : (core.num.U128.MAX).val = U128.max := by
    simp [core.num.U128.MAX]; simp [U128.rMax, U128.max, U128.numBits]
  split at h <;> rename_i heq <;> rw [heq] <;> simp only [WP.spec_ok]
  · rw [h.2.1]; omega
  · rw [hmx]; omega

@[step]
theorem gc.bundle_fate_loop0_spec (chunks : Slice Hash) (sizes : Slice U64) (live : Slice Hash)
    (lb tot : U128) (i : Usize) (hl : HSorted live.val) (hi : i.val ≤ chunks.length)
    (hlt : lb.val ≤ tot.val) :
    gc.bundle_fate_loop0 chunks sizes live lb tot i ⦃ a b => a.val ≤ b.val ⦄ := by
  unfold gc.bundle_fate_loop0
  simp only []
  split
  · have hsz : (if i < sizes.len then do
          let i3 ← sizes.index_usize i
          ok (UScalar.cast UScalarTy.U128 i3)
        else ok 0#u128) ⦃ _ => True ⦄ := by
      split
      · step*
      · simp
    step with hsz as ⟨ size ⟩
    step as ⟨ tot1, htot1 ⟩
    step as ⟨ a, ha ⟩
    step as ⟨ b, hb ⟩
    have hlbv : (if b = true then gc.add_u128 lb size else ok lb) ⦃ x => x.val ≤ tot1.val ⦄ := by
      split
      · step as ⟨ y, hy ⟩; rw [hy, htot1]; omega
      · rw [WP.spec_ok, htot1]; have := tot.hBounds; have : tot.val ≤ U128.max := by scalar_tac
        omega
    step with hlbv as ⟨ lb1, hlb1 ⟩
    step as ⟨ i3, hi3 ⟩
    step
    all_goals first | assumption | omega
  · rw [WP.spec_ok]; exact hlt
termination_by chunks.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- Property 5 for bundles: `bundle_fate` says Delete exactly when no chunk of the bundle is
live (with `live` sorted, as `live_set` makes it), for any number and size of chunks. -/
theorem gc.bundle_fate_delete_iff (chunks : Slice Hash) (sizes : Slice U64) (live : Slice Hash)
    (hl : HSorted live.val) :
    gc.bundle_fate chunks sizes live ⦃ f =>
      (f = .Delete ↔ ∀ c ∈ chunks.val, c ∉ live.val) ⦄ := by
  unfold gc.bundle_fate
  step as ⟨ lb, tot, hle ⟩
  step as ⟨ any, hany ⟩
  simp only [Bool.false_eq_true, false_or, List.drop_zero] at hany
  split
  · rename_i ht
    obtain ⟨c, hc, hcl⟩ := hany.mp ht
    have : ¬ ∀ c ∈ chunks.val, c ∉ live.val := fun h => h c hc hcl
    step as ⟨ i, hi ⟩
    split <;> simp [*]
  · rename_i hf
    have : ∀ c ∈ chunks.val, c ∉ live.val := fun c hc hcl => hf (hany.mpr ⟨c, hc, hcl⟩)
    simp; exact this

end StorageCore
