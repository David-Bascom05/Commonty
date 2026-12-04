import CoreProofs.Place
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

/-- Distinct values of `key` over the places that are up. -/
def upSet (places : List place.Place) (key : place.Place → U64) : Finset U64 :=
  ((places.filter (fun p => p.up)).map key).toFinset

theorem upSet_append (a b : List place.Place) (key : place.Place → U64) :
    upSet (a ++ b) key = upSet a key ∪ upSet b key := by
  simp [upSet, List.filter_append, List.toFinset_append]

theorem upSet_single (p : place.Place) (key : place.Place → U64) :
    upSet [p] key = if p.up then {key p} else ∅ := by
  by_cases h : p.up <;> simp [upSet, h]

@[step]
theorem place.up_disks_loop_spec (places : Slice place.Place) (ids : alloc.vec.Vec U64) (i : Usize)
    (hi : i.val ≤ places.length) (hlen : ids.length ≤ i.val) (hnd : ids.val.Nodup)
    (hset : ids.val.toFinset = upSet (places.val.take i.val) (·.id)) :
    place.up_disks_loop places ids i ⦃ r =>
      r.val.Nodup ∧ r.val.toFinset = upSet places.val (·.id) ⦄ := by
  unfold place.up_disks_loop
  simp only []
  split
  · step as ⟨ p, hp ⟩
    have htake : places.val.take (i.val + 1) = places.val.take i.val ++ [p] := by
      rw [hp]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hs1 : upSet (places.val.take (i.val + 1)) (·.id) =
        upSet (places.val.take i.val) (·.id) ∪ (if p.up then {p.id} else ∅) := by
      rw [htake, upSet_append, upSet_single]
    have hpush : ids.length < Usize.max := by scalar_tac
    have hb : (if p.up = true then do
          let b ← order.contains_u64 (alloc.vec.Vec.deref ids) p.id
          if b = true then ok ids else alloc.vec.Vec.push ids p.id
        else ok ids) ⦃ ids1 => ids1.length ≤ i.val + 1 ∧ ids1.val.Nodup ∧
          ids1.val.toFinset = upSet (places.val.take (i.val + 1)) (·.id) ⦄ := by
      rw [hs1]
      split
      · rename_i hup
        step as ⟨ b, hbb ⟩
        simp only [Vec.deref_val] at hbb
        split
        · rename_i hbt
          rw [WP.spec_ok]
          refine ⟨by scalar_tac, hnd, ?_⟩
          try rw [if_pos hup]
          rw [← hset]
          ext z; simp only [Finset.mem_union, Finset.mem_singleton, List.mem_toFinset]
          constructor
          · intro h; exact Or.inl h
          · rintro (h | rfl)
            · exact h
            · exact hbb.mp hbt
        · rename_i hbf
          have hnin : p.id ∉ ids.val := fun h => hbf (hbb.mpr h)
          step as ⟨ ids1, hids1 ⟩
          refine ⟨by simp [alloc.vec.Vec.length, hids1]; scalar_tac, ?_, ?_⟩
          · rw [hids1, ← List.concat_eq_append]; exact hnd.concat hnin
          · try rw [if_pos hup]
            rw [hids1, ← hset]; ext z; simp [or_comm]
      · rename_i hup
        rw [WP.spec_ok]
        refine ⟨by scalar_tac, hnd, ?_⟩
        try rw [if_neg hup]
        rw [Finset.union_empty, hset]
    step with hb as ⟨ ids1, h1, h2, h3 ⟩
    step as ⟨ i2, hi2 ⟩
    step
    all_goals first | exact ⟨‹_›, ‹_›⟩ | (rw [hi2]; exact h3) | scalar_tac | exact h2
  · rw [WP.spec_ok]
    have : places.val.take i.val = places.val := by simp; scalar_tac
    rw [this] at hset; exact ⟨hnd, hset⟩
termination_by places.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `up_disks` counts the distinct disks that are up. -/
theorem place.up_disks_spec (places : Slice place.Place) :
    place.up_disks places ⦃ r => r.val = (upSet places.val (·.id)).card ⦄ := by
  unfold place.up_disks
  step as ⟨ ids, hnd, hset ⟩ <;> try (simp [upSet]; done)
  have hc : (UScalar.cast .U64 ids.len).val = ids.length := by
    have := ids.property; have := Usize.bounds_eq
    rw [UScalar.cast_val_mod_pow_of_inBounds_eq] <;> scalar_tac
  try rw [WP.spec_ok]
  rw [hc, ← hset, List.toFinset_card_of_nodup hnd]

@[step]
theorem place.up_regions_loop_spec (places : Slice place.Place) (ids : alloc.vec.Vec U64) (i : Usize)
    (hi : i.val ≤ places.length) (hlen : ids.length ≤ i.val) (hnd : ids.val.Nodup)
    (hset : ids.val.toFinset = upSet (places.val.take i.val) (·.region)) :
    place.up_regions_loop places ids i ⦃ r =>
      r.val.Nodup ∧ r.val.toFinset = upSet places.val (·.region) ⦄ := by
  unfold place.up_regions_loop
  simp only []
  split
  · step as ⟨ p, hp ⟩
    have htake : places.val.take (i.val + 1) = places.val.take i.val ++ [p] := by
      rw [hp]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hs1 : upSet (places.val.take (i.val + 1)) (·.region) =
        upSet (places.val.take i.val) (·.region) ∪ (if p.up then {p.region} else ∅) := by
      rw [htake, upSet_append, upSet_single]
    have hpush : ids.length < Usize.max := by scalar_tac
    have hb : (if p.up = true then do
          let b ← order.contains_u64 (alloc.vec.Vec.deref ids) p.region
          if b = true then ok ids else alloc.vec.Vec.push ids p.region
        else ok ids) ⦃ ids1 => ids1.length ≤ i.val + 1 ∧ ids1.val.Nodup ∧
          ids1.val.toFinset = upSet (places.val.take (i.val + 1)) (·.region) ⦄ := by
      rw [hs1]
      split
      · rename_i hup
        step as ⟨ b, hbb ⟩
        simp only [Vec.deref_val] at hbb
        split
        · rename_i hbt
          rw [WP.spec_ok]
          refine ⟨by scalar_tac, hnd, ?_⟩
          try rw [if_pos hup]
          rw [← hset]
          ext z; simp only [Finset.mem_union, Finset.mem_singleton, List.mem_toFinset]
          constructor
          · intro h; exact Or.inl h
          · rintro (h | rfl)
            · exact h
            · exact hbb.mp hbt
        · rename_i hbf
          have hnin : p.region ∉ ids.val := fun h => hbf (hbb.mpr h)
          step as ⟨ ids1, hids1 ⟩
          refine ⟨by simp [alloc.vec.Vec.length, hids1]; scalar_tac, ?_, ?_⟩
          · rw [hids1, ← List.concat_eq_append]; exact hnd.concat hnin
          · try rw [if_pos hup]
            rw [hids1, ← hset]; ext z; simp [or_comm]
      · rename_i hup
        rw [WP.spec_ok]
        refine ⟨by scalar_tac, hnd, ?_⟩
        try rw [if_neg hup]
        rw [Finset.union_empty, hset]
    step with hb as ⟨ ids1, h1, h2, h3 ⟩
    step as ⟨ i2, hi2 ⟩
    step
    all_goals first | exact ⟨‹_›, ‹_›⟩ | (rw [hi2]; exact h3) | scalar_tac | exact h2
  · rw [WP.spec_ok]
    have : places.val.take i.val = places.val := by simp; scalar_tac
    rw [this] at hset; exact ⟨hnd, hset⟩
termination_by places.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `up_regions` counts the distinct regions with a place that is up. -/
theorem place.up_regions_spec (places : Slice place.Place) :
    place.up_regions places ⦃ r => r.val = (upSet places.val (·.region)).card ⦄ := by
  unfold place.up_regions
  step as ⟨ ids, hnd, hset ⟩ <;> try (simp [upSet]; done)
  have hc : (UScalar.cast .U64 ids.len).val = ids.length := by
    have := ids.property; have := Usize.bounds_eq
    rw [UScalar.cast_val_mod_pow_of_inBounds_eq] <;> scalar_tac
  try rw [WP.spec_ok]
  rw [hc, ← hset, List.toFinset_card_of_nodup hnd]

@[step]
theorem place.up_boxes_loop_spec (places : Slice place.Place) (ids : alloc.vec.Vec U64) (i : Usize)
    (hi : i.val ≤ places.length) (hlen : ids.length ≤ i.val) (hnd : ids.val.Nodup)
    (hset : ids.val.toFinset = upSet (places.val.take i.val) (·.box_id)) :
    place.up_boxes_loop places ids i ⦃ r =>
      r.val.Nodup ∧ r.val.toFinset = upSet places.val (·.box_id) ⦄ := by
  unfold place.up_boxes_loop
  simp only []
  split
  · step as ⟨ p, hp ⟩
    have htake : places.val.take (i.val + 1) = places.val.take i.val ++ [p] := by
      rw [hp]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hs1 : upSet (places.val.take (i.val + 1)) (·.box_id) =
        upSet (places.val.take i.val) (·.box_id) ∪ (if p.up then {p.box_id} else ∅) := by
      rw [htake, upSet_append, upSet_single]
    have hpush : ids.length < Usize.max := by scalar_tac
    have hb : (if p.up = true then do
          let b ← order.contains_u64 (alloc.vec.Vec.deref ids) p.box_id
          if b = true then ok ids else alloc.vec.Vec.push ids p.box_id
        else ok ids) ⦃ ids1 => ids1.length ≤ i.val + 1 ∧ ids1.val.Nodup ∧
          ids1.val.toFinset = upSet (places.val.take (i.val + 1)) (·.box_id) ⦄ := by
      rw [hs1]
      split
      · rename_i hup
        step as ⟨ b, hbb ⟩
        simp only [Vec.deref_val] at hbb
        split
        · rename_i hbt
          rw [WP.spec_ok]
          refine ⟨by scalar_tac, hnd, ?_⟩
          try rw [if_pos hup]
          rw [← hset]
          ext z; simp only [Finset.mem_union, Finset.mem_singleton, List.mem_toFinset]
          constructor
          · intro h; exact Or.inl h
          · rintro (h | rfl)
            · exact h
            · exact hbb.mp hbt
        · rename_i hbf
          have hnin : p.box_id ∉ ids.val := fun h => hbf (hbb.mpr h)
          step as ⟨ ids1, hids1 ⟩
          refine ⟨by simp [alloc.vec.Vec.length, hids1]; scalar_tac, ?_, ?_⟩
          · rw [hids1, ← List.concat_eq_append]; exact hnd.concat hnin
          · try rw [if_pos hup]
            rw [hids1, ← hset]; ext z; simp [or_comm]
      · rename_i hup
        rw [WP.spec_ok]
        refine ⟨by scalar_tac, hnd, ?_⟩
        try rw [if_neg hup]
        rw [Finset.union_empty, hset]
    step with hb as ⟨ ids1, h1, h2, h3 ⟩
    step as ⟨ i2, hi2 ⟩
    step
    all_goals first | exact ⟨‹_›, ‹_›⟩ | (rw [hi2]; exact h3) | scalar_tac | exact h2
  · rw [WP.spec_ok]
    have : places.val.take i.val = places.val := by simp; scalar_tac
    rw [this] at hset; exact ⟨hnd, hset⟩
termination_by places.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `up_boxes` counts the distinct boxes with a place that is up. -/
theorem place.up_boxes_spec (places : Slice place.Place) :
    place.up_boxes places ⦃ r => r.val = (upSet places.val (·.box_id)).card ⦄ := by
  unfold place.up_boxes
  step as ⟨ ids, hnd, hset ⟩ <;> try (simp [upSet]; done)
  have hc : (UScalar.cast .U64 ids.len).val = ids.length := by
    have := ids.property; have := Usize.bounds_eq
    rw [UScalar.cast_val_mod_pow_of_inBounds_eq] <;> scalar_tac
  try rw [WP.spec_ok]
  rw [hc, ← hset, List.toFinset_card_of_nodup hnd]

instance (a b c : ℕ) : Decidable (RoomP a b c) := by unfold RoomP; infer_instance

/-- Distinct disks that are up and have room for one piece of `size` bytes. -/
def roomySet (places : List place.Place) (size : ℕ) : Finset U64 :=
  ((places.filter (fun p => p.up && decide (RoomP p.free.val 0 size))).map (·.id)).toFinset

@[step]
theorem place.roomy_disks_loop_spec (places : Slice place.Place) (size : U64)
    (ids : alloc.vec.Vec U64) (i : Usize)
    (hi : i.val ≤ places.length) (hlen : ids.length ≤ i.val) (hnd : ids.val.Nodup)
    (hset : ids.val.toFinset = roomySet (places.val.take i.val) size.val) :
    place.roomy_disks_loop places size ids i ⦃ r =>
      r.val.Nodup ∧ r.val.toFinset = roomySet places.val size.val ⦄ := by
  unfold place.roomy_disks_loop
  simp only []
  split
  · step as ⟨ p, hp ⟩
    have htake : places.val.take (i.val + 1) = places.val.take i.val ++ [p] := by
      rw [hp]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hs1 : roomySet (places.val.take (i.val + 1)) size.val =
        roomySet (places.val.take i.val) size.val ∪
          (if p.up ∧ RoomP p.free.val 0 size.val then {p.id} else ∅) := by
      rw [htake]; unfold roomySet
      rw [List.filter_append, List.map_append, List.toFinset_append]; congr 1
      by_cases h1 : p.up <;> by_cases h2 : RoomP p.free.val 0 size.val <;> simp [h1, h2]
    have hpush : ids.length < Usize.max := by scalar_tac
    have keep : ¬ (p.up ∧ RoomP p.free.val 0 size.val) → (ok ids : Result (alloc.vec.Vec U64)) ⦃ ids1 =>
        ids1.length ≤ i.val + 1 ∧ ids1.val.Nodup ∧
          ids1.val.toFinset = roomySet (places.val.take (i.val + 1)) size.val ⦄ := by
      intro hn; rw [WP.spec_ok]; refine ⟨by scalar_tac, hnd, ?_⟩
      rw [hs1, if_neg hn, Finset.union_empty, hset]
    have hb : (if p.up = true then do
          let b ← place.has_room p.free 0#u64 size
          if b = true then do
            let b1 ← order.contains_u64 (alloc.vec.Vec.deref ids) p.id
            if b1 = true then ok ids else alloc.vec.Vec.push ids p.id
          else ok ids
        else ok ids) ⦃ ids1 => ids1.length ≤ i.val + 1 ∧ ids1.val.Nodup ∧
          ids1.val.toFinset = roomySet (places.val.take (i.val + 1)) size.val ⦄ := by
      split
      · rename_i hup
        step as ⟨ b, hb ⟩
        split
        · rename_i hbt
          have hroom : RoomP p.free.val 0 size.val := by simpa using hb.mp hbt
          step as ⟨ b1, hbb ⟩
          simp only [Vec.deref_val] at hbb
          split
          · rename_i hb1
            rw [WP.spec_ok]; refine ⟨by scalar_tac, hnd, ?_⟩
            rw [hs1, if_pos ⟨hup, hroom⟩, ← hset]
            ext z; simp only [Finset.mem_union, Finset.mem_singleton, List.mem_toFinset]
            constructor
            · intro h; exact Or.inl h
            · rintro (h | rfl)
              · exact h
              · exact hbb.mp hb1
          · rename_i hb1
            have hnin : p.id ∉ ids.val := fun h => hb1 (hbb.mpr h)
            step as ⟨ ids1, hids1 ⟩
            refine ⟨by simp [alloc.vec.Vec.length, hids1]; scalar_tac, ?_, ?_⟩
            · rw [hids1, ← List.concat_eq_append]; exact hnd.concat hnin
            · rw [hs1, if_pos ⟨hup, hroom⟩, hids1, ← hset]; ext z; simp [or_comm]
        · rename_i hbf
          exact keep (fun ⟨_, h⟩ => hbf (hb.mpr (by simpa using h)))
      · rename_i hup
        exact keep (fun ⟨h, _⟩ => hup h)
    step with hb as ⟨ ids1, h1, h2, h3 ⟩
    step as ⟨ i2, hi2 ⟩
    step
    all_goals first | exact ⟨‹_›, ‹_›⟩ | (rw [hi2]; exact h3) | scalar_tac | exact h2
  · rw [WP.spec_ok]
    have : places.val.take i.val = places.val := by simp; scalar_tac
    rw [this] at hset; exact ⟨hnd, hset⟩
termination_by places.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `roomy_disks` counts the distinct disks that are up with room for one piece. -/
theorem place.roomy_disks_spec (places : Slice place.Place) (size : U64) :
    place.roomy_disks places size ⦃ r => r.val = (roomySet places.val size.val).card ⦄ := by
  unfold place.roomy_disks
  step as ⟨ ids, hnd, hset ⟩ <;> try (simp [roomySet]; done)
  have hc : (UScalar.cast .U64 ids.len).val = ids.length := by
    have := ids.property; have := Usize.bounds_eq
    rw [UScalar.cast_val_mod_pow_of_inBounds_eq] <;> scalar_tac
  try rw [WP.spec_ok]
  rw [hc, ← hset, List.toFinset_card_of_nodup hnd]

end StorageCore
