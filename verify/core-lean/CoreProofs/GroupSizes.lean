import CoreProofs.SortDesc
import CoreProofs.Spread
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

@[step]
theorem place.group_sizes_loop0_loop0_spec (keys sizes : alloc.vec.Vec U64) (key : U64) (j : Usize)
    (found : Bool) (hj : j.val ≤ keys.length) (hl : sizes.length = keys.length)
    (hnd : keys.val.Nodup)
    (hb : ∀ t (h : t < keys.val.length), j.val ≤ t → keys.val[t] = key → (sizes.val[t]!).val < U64.max) :
    place.group_sizes_loop0_loop0 keys sizes key j found ⦃ s f =>
      s.length = sizes.length ∧
      (∀ t (h : t < keys.val.length), (s.val[t]!).val =
        (sizes.val[t]!).val + (if j.val ≤ t ∧ keys.val[t] = key then 1 else 0)) ∧
      (f = true ↔ (found = true ∨ key ∈ keys.val.drop j.val)) ⦄ := by
  unfold place.group_sizes_loop0_loop0
  simp only []
  split
  · have hjl : j.val < keys.val.length := by scalar_tac
    step as ⟨ k, hk ⟩
    have hd : keys.val.drop j.val = k :: keys.val.drop (j.val + 1) := by
      rw [hk]; exact List.drop_eq_getElem_cons hjl
    split
    · rename_i hkk
      have hjs : j.val < sizes.val.length := by scalar_tac
      step as ⟨ pr, hx, hback ⟩
      obtain ⟨x, back⟩ := pr
      simp only [] at hx hback
      have hxv : x.val < U64.max := by
        have := hb j.val hjl le_rfl (by rw [← hk, hkk])
        rw [hx]; simpa [List.getElem!_eq_getElem?_getD, hjs] using this
      step as ⟨ x1, hx1 ⟩
      step as ⟨ j1, hj1 ⟩
      subst hback
      have hs2 : ∀ t, ((sizes.set j x1).val[t]!) = if t = j.val then x1 else sizes.val[t]! := by
        intro t
        simp only [alloc.vec.Vec.set_val_eq, List.getElem!_eq_getElem?_getD]
        by_cases h : t = j.val
        · subst h; simp [hjs]
        · simp [h, List.getElem?_set]
      step as ⟨ s, f, h1, h2, h3 ⟩
      all_goals try (intro t ht hjt hkt; exfalso
                     have := (List.Nodup.getElem_inj_iff hnd).mp (show keys.val[t] = keys.val[j.val] by rw [hkt, ← hk, hkk])
                     omega)
      refine ⟨by rw [h1]; simp [alloc.vec.Vec.length], fun t ht => ?_, ?_⟩
      · rw [h2 t ht, hs2, hj1]
        by_cases htj : t = j.val
        · subst htj; simp only [↓reduceIte]
          rw [hx1, hx]; simp [List.getElem!_eq_getElem?_getD, hjs, ← hk, hkk]
        · simp only [htj, ↓reduceIte]
          have e : (j.val + 1 ≤ t) ↔ (j.val ≤ t) := by omega
          simp only [e]
      · rw [h3]; simp [hd, ← hk, hkk]
    · rename_i hkk
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      step as ⟨ j1, hj1 ⟩
      step as ⟨ s, f, h1, h2, h3 ⟩
      refine ⟨h1, fun t ht => ?_, ?_⟩
      · rw [h2 t ht, hj1]
        by_cases htj : t = j.val
        · subst htj; rw [← hk]; simp [hkk]
        · have e : (j.val + 1 ≤ t) ↔ (j.val ≤ t) := by omega
          simp only [e]
      · rw [h3, hj1, hd]; simp; constructor
        · rintro (h | h); exact Or.inl h; exact Or.inr (Or.inr h)
        · rintro (h | h | h); exact Or.inl h; exact absurd h.symm hkk; exact Or.inr h
  · rw [WP.spec_ok]
    have : keys.val.drop j.val = [] := by simp; scalar_tac
    refine ⟨rfl, fun t ht => ?_, by simp [this]⟩
    have : ¬ j.val ≤ t := by scalar_tac
    simp [this]
termination_by keys.length - j.val
decreasing_by all_goals scalar_decr_tac

/-- The failure domain of a place at a level: region 0, home 1, box 2, else disk. -/
def lkey (level : ℕ) (p : place.Place) : U64 :=
  if level = 0 then p.region else if level = 1 then p.home else if level = 2 then p.box_id else p.id

@[step]
theorem place.level_key_spec (p : place.Place) (level : U8) :
    place.level_key p level ⦃ k => k = lkey level.val p ⦄ := by
  unfold place.level_key lkey
  simp only [place.LEVEL_REGION, place.LEVEL_HOME, place.LEVEL_BOX]
  split
  · rename_i h; simp [show level.val = 0 by rw [h]; rfl]
  · rename_i h
    have h0 : level.val ≠ 0 := fun e => h (UScalar.eq_of_val_eq (by rw [e]; rfl))
    split
    · rename_i h'; simp [h0, show level.val = 1 by rw [h']; rfl]
    · rename_i h'
      have h1 : level.val ≠ 1 := fun e => h' (UScalar.eq_of_val_eq (by rw [e]; rfl))
      split
      · rename_i h''; simp [h0, h1, show level.val = 2 by rw [h'']; rfl]
      · rename_i h''
        have h2 : level.val ≠ 2 := fun e => h'' (UScalar.eq_of_val_eq (by rw [e]; rfl))
        simp [h0, h1, h2]

/-- Group bookkeeping over the first places: distinct keys, and each size is its key's count. -/
def GroupInv (U : List place.Place) (level : ℕ) (keys sizes : List U64) : Prop :=
  keys.Nodup ∧ (∀ k, k ∈ keys ↔ k ∈ U.map (lkey level)) ∧ sizes.length = keys.length ∧
  ∀ t (h : t < keys.length), (sizes[t]!).val = (U.map (lkey level)).count keys[t]

@[step]
theorem place.group_sizes_loop0_spec (used : Slice place.Place) (level : U8)
    (keys sizes : alloc.vec.Vec U64) (i : Usize) (hi : i.val ≤ used.length)
    (hg : GroupInv (used.val.take i.val) level.val keys.val sizes.val) :
    place.group_sizes_loop0 used level keys sizes i ⦃ r =>
      ∃ ks : List U64, GroupInv used.val level.val ks r.val ⦄ := by
  unfold place.group_sizes_loop0
  simp only []
  split
  · have hil : i.val < used.val.length := by scalar_tac
    obtain ⟨g1, g2, g3, g4⟩ := hg
    step as ⟨ p, hp ⟩
    have htake : used.val.take (i.val + 1) = used.val.take i.val ++ [p] := by
      rw [hp]; exact List.take_succ_eq_append_getElem hil
    step as ⟨ k, hk ⟩
    have hcnt : ∀ t (h : t < keys.val.length), (sizes.val[t]!).val ≤ i.val := by
      intro t h; rw [g4 t h]
      exact (List.count_le_length).trans (by simp)
    have hmax : used.val.length ≤ U64.max := by
      have := used.property; have := Usize.bounds_eq; scalar_tac
    step as ⟨ s1, f, h1, h2, h3 ⟩
    all_goals try (simp [alloc.vec.Vec.length] at *; omega; done)
    all_goals try (intro t ht _ _; have := hcnt t ht; omega; done)
    simp only [Nat.zero_le, true_and, List.drop_zero, Bool.false_eq_true, false_or] at h2 h3
    have hcount : ∀ x, (List.map (lkey level.val) (used.val.take (i.val + 1))).count x =
        (List.map (lkey level.val) (used.val.take i.val)).count x + (if k = x then 1 else 0) := by
      intro x; rw [htake, List.map_append, List.count_append]; simp [hk, List.count_cons]
    split
    · rename_i hf
      have hkin : k ∈ keys.val := h3.mp hf
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      step as ⟨ i2, hi2 ⟩
      apply WP.spec_mono (place.group_sizes_loop0_spec used level keys s1 i2 (by scalar_tac) ?_)
      · exact fun _ h => h
      rw [hi2, htake]
      refine ⟨g1, fun x => ?_, by simp [alloc.vec.Vec.length] at h1 ⊢; omega, fun t ht => ?_⟩
      · rw [g2, List.map_append, List.mem_append]; simp [hk]
        intro h; rw [h, ← hk]; have := (g2 k).mp hkin; simpa [List.map_take] using this
      · rw [h2 t ht, g4 t ht, ← htake, hcount]
        simp [eq_comm]
    · rename_i hf
      have hkn : k ∉ keys.val := fun h => hf (h3.mpr h)
      have hkl0 : keys.val.length ≤ i.val := by
        have := List.Nodup.length_le_of_subset g1 (l₂ := (used.val.take i.val).map (lkey level.val))
          (fun x hx => (g2 x).mp hx)
        simp at this; omega
      have hkp : keys.val.length < Usize.max := by scalar_tac
      have hsp : s1.val.length < Usize.max := by simp [alloc.vec.Vec.length] at h1; omega
      step as ⟨ keys2, hk2 ⟩
      step as ⟨ s3, hs3 ⟩
      step as ⟨ i2, hi2 ⟩
      apply WP.spec_mono (place.group_sizes_loop0_spec used level keys2 s3 i2 (by scalar_tac) ?_)
      · exact fun _ h => h
      rw [hi2]
      have hkU : k ∉ (used.val.take i.val).map (lkey level.val) := fun h => hkn ((g2 k).mpr h)
      refine ⟨by rw [hk2, ← List.concat_eq_append]; exact g1.concat hkn, fun x => ?_, ?_, fun t ht => ?_⟩
      · rw [hk2, htake, List.map_append, List.mem_append, List.mem_append, g2]; simp [hk]
      · simp [hk2, hs3]; simp [alloc.vec.Vec.length] at h1; omega
      · have hkl : keys2.val.length = keys.val.length + 1 := by simp [hk2]
        rw [hcount]
        rcases Nat.lt_or_ge t keys.val.length with h | h
        · have e1 : keys2.val[t] = keys.val[t] := by simp [hk2, List.getElem_append_left h]
          have e2 : s3.val[t]! = s1.val[t]! := by
            simp [hs3, List.getElem!_eq_getElem?_getD]
            rw [List.getElem?_append_left (by simp [alloc.vec.Vec.length] at h1; omega)]
          rw [e1, e2, h2 t h, g4 t h]
          have : keys.val[t] ≠ k := fun e => hkn (e ▸ List.getElem_mem h)
          simp [this, Ne.symm this]
        · have ht' : t = keys.val.length := by omega
          subst ht'
          have e1 : keys2.val[keys.val.length] = k := by simp [hk2]
          have e2 : s3.val[keys.val.length]! = 1#u64 := by
            simp [hs3, List.getElem!_eq_getElem?_getD]
            rw [List.getElem?_append_right (by simp [alloc.vec.Vec.length] at h1; omega)]
            simp [alloc.vec.Vec.length] at h1; simp [h1, g3]
          rw [e1, e2, List.count_eq_zero_of_not_mem hkU]; simp
  · rw [WP.spec_ok]
    have : used.val.take i.val = used.val := by simp; scalar_tac
    rw [this] at hg; exact ⟨_, hg⟩
termination_by used.length - i.val
decreasing_by all_goals scalar_decr_tac

theorem groupInv_map {U : List place.Place} {level : ℕ} {ks sizes : List U64}
    (hg : GroupInv U level ks sizes) :
    sizes.map (·.val) = ks.map (fun k => (U.map (lkey level)).count k) := by
  obtain ⟨_, _, h3, h4⟩ := hg
  apply List.ext_getElem (by simp [h3])
  intro n h1 h2
  simp only [List.getElem_map]
  have hn : n < ks.length := by simpa using h2
  have := h4 n hn
  rw [List.getElem!_eq_getElem?_getD, List.getElem?_eq_getElem (by simp at h1; exact h1)] at this
  simpa using this

/-- `group_sizes`: for each distinct failure domain at `level` among the places, how many of
them it holds, largest first. -/
theorem place.group_sizes_spec (used : Slice place.Place) (level : U8) :
    place.group_sizes used level ⦃ r => r.val.Pairwise (fun a b => b.val ≤ a.val) ∧
      ∃ ks : List U64, ks.Nodup ∧ (∀ k, k ∈ ks ↔ k ∈ used.val.map (lkey level.val)) ∧
        (r.val.map (·.val)).Perm (ks.map (fun k => (used.val.map (lkey level.val)).count k)) ⦄ := by
  unfold place.group_sizes
  step as ⟨ sizes, ks, hg ⟩
  · simp [GroupInv]
  simp only [lift, alloc.vec.Vec.deref_mut]
  step with order.sort_u64_descending_spec _ as ⟨ s1, h1, h2 ⟩
  refine ⟨h1, ks, hg.1, hg.2.1, ?_⟩
  rw [← groupInv_map hg]
  exact List.Perm.map _ h2

end StorageCore
