import CoreProofs.GroupSizes
import CoreProofs.Sort
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

/-- `r` is the spread of `chosen` (what `spread_spec` says of it, which fixes every field). -/
def SpreadOf (places : Slice place.Place) (chosen : Slice U64) (m : U64) (r : place.Spread) :
    Prop :=
  r.pieces.val = chosen.length ∧
    let U := chosen.val.map (placeOf places.val)
    (∃ sz, Groups U 0 sz ∧ r.regions.val = sz.length ∧ Surv sz m r.region_failures.val) ∧
    (∃ sz, Groups U 1 sz ∧ r.homes.val = sz.length ∧ Surv sz m r.home_failures.val) ∧
    (∃ sz, Groups U 2 sz ∧ r.boxes.val = sz.length ∧ Surv sz m r.box_failures.val) ∧
    (∃ sz, Groups U 3 sz ∧ r.disks.val = sz.length ∧ Surv sz m r.disk_failures.val)

theorem spread_of_spec (places : Slice place.Place) (chosen : Slice U64) (m : U64) :
    place.spread places chosen m ⦃ r => SpreadOf places chosen m r ⦄ :=
  place.spread_spec places chosen m

theorem place.LOCAL_FILE_spec : place.LOCAL_FILE ⦃ x => x.val = 64 * 1024 * 1024 ⦄ := by
  unfold place.LOCAL_FILE
  step*

/-- Room for the local piece, exactly: a known size, at most 90% full, and no fuller than the
fleet (`used / total ≤ fleet_used / fleet_total`, cross-multiplied). -/
def MayTakeLocal (used total fu ft : ℕ) : Prop :=
  total ≠ 0 ∧ used * 100 ≤ total * 90 ∧ used * ft ≤ fu * total

theorem place.may_take_local_spec (used total fu ft : U64) :
    place.may_take_local used total fu ft ⦃ b =>
      b = true ↔ MayTakeLocal used.val total.val fu.val ft.val ⦄ := by
  unfold place.may_take_local MayTakeLocal
  split
  · rename_i h0
    simp only [WP.spec_ok]
    have : total.val = 0 := by scalar_tac
    simp [this]
  · rename_i h0
    have ht : total.val ≠ 0 := by scalar_tac
    step*
    all_goals simp_all [place.FILL_LIMIT_PERCENT]
    all_goals scalar_tac

/-- `a` spreads a stripe at least as far as `b`. -/
def NoWorse (a b : place.Spread) : Prop :=
  a.pieces = b.pieces ∧ b.regions ≤ a.regions ∧ b.homes ≤ a.homes ∧ b.boxes ≤ a.boxes ∧
  b.disks ≤ a.disks ∧ b.region_failures ≤ a.region_failures ∧
  b.home_failures ≤ a.home_failures ∧ b.box_failures ≤ a.box_failures ∧
  b.disk_failures ≤ a.disk_failures

@[step]
theorem place.no_worse_spec (a b : place.Spread) :
    place.no_worse a b ⦃ r => r = true ↔ NoWorse a b ⦄ := by
  unfold place.no_worse NoWorse
  split_ifs <;> simp_all

@[step]
theorem place.copy_ids_loop_spec (xs : Slice U64) (out : alloc.vec.Vec U64) (i : Usize)
    (hi : i.val ≤ xs.length) (ho : out.length + (xs.length - i.val) ≤ Usize.max) :
    place.copy_ids_loop xs out i ⦃ r => r.val = out.val ++ xs.val.drop i.val ⦄ := by
  unfold place.copy_ids_loop
  simp only []
  split
  · step as ⟨ y, hy ⟩
    have hd : xs.val.drop i.val = y :: xs.val.drop (i.val + 1) := by
      rw [hy]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ out1, hout1 ⟩
    step as ⟨ i3, hi3 ⟩
    step as ⟨ r, hr ⟩
    · simp [alloc.vec.Vec.length, hout1] at *; scalar_tac
    · rw [hr, hout1, hd, hi3]; simp
  · have : xs.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by xs.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `copy_ids` copies. -/
@[step]
theorem place.copy_ids_spec (xs : Slice U64) : place.copy_ids xs ⦃ r => r.val = xs.val ⦄ := by
  unfold place.copy_ids
  have := xs.property
  step*
  simp_all

@[step]
theorem place.local_data_loop_spec (chosen : Slice U64) (k : U64) (loc : Slice U64) (i : Usize)
    (hi : i.val ≤ chosen.length) :
    place.local_data_loop chosen k loc i ⦃ _ => True ⦄ := by
  unfold place.local_data_loop
  simp only []
  split
  · step*
  · simp
termination_by chosen.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `local_data` returns (whether a data piece is on a local place: no property is needed). -/
@[step]
theorem place.local_data_spec (chosen : Slice U64) (k : U64) (loc : Slice U64) :
    place.local_data chosen k loc ⦃ _ => True ⦄ := by
  unfold place.local_data
  step*

@[step]
theorem place.local_parity_loop_spec (chosen : Slice U64) (k : U64) (loc : Slice U64) (i : Usize)
    (hi : i.val ≤ chosen.length) :
    place.local_parity_loop chosen k loc i ⦃ r => match r with
      | none => True
      | some j => j.val < chosen.length ∧ k.val ≤ j.val ∧ chosen.val[j.val]! ∈ loc.val ⦄ := by
  unfold place.local_parity_loop
  simp only []
  split
  · step as ⟨ i2, hi2 ⟩
    split
    · step as ⟨ y, hy ⟩
      step as ⟨ b, hb ⟩
      split
      · rename_i hbt
        simp only [WP.spec_ok]
        refine ⟨by scalar_tac, by scalar_tac, ?_⟩
        have hil : i.val < chosen.val.length := by scalar_tac
        have hyl : chosen.val[i.val]! = y := by rw [hy]; exact getElem!_pos chosen.val i.val hil
        rw [hyl]; exact hb.mp hbt
      · step*
    · step*
  · simp
termination_by chosen.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `local_parity`: a spare piece's index (at least `k`) on a local place, or none. -/
@[step]
theorem place.local_parity_spec (chosen : Slice U64) (k : U64) (loc : Slice U64) :
    place.local_parity chosen k loc ⦃ r => match r with
      | none => True
      | some j => j.val < chosen.length ∧ k.val ≤ j.val ∧ chosen.val[j.val]! ∈ loc.val ⦄ := by
  unfold place.local_parity
  step*

/-- `fits_local`: a local place the stripe does not use, up, with room for a piece. -/
@[step]
theorem place.fits_local_spec (p : place.Place) (existing chosen : Slice U64) (size : U64)
    (loc : Slice U64) :
    place.fits_local p existing chosen size loc ⦃ b => b = true ↔
      (p.up = true ∧ RoomP p.free.val 0 size.val ∧ p.id ∈ loc.val ∧ p.id ∉ chosen.val ∧
        p.id ∉ existing.val) ⦄ := by
  unfold place.fits_local
  split
  · step*
    all_goals simp_all
  · simp_all

@[step]
theorem place.try_slots_loop_spec (places : Slice place.Place) (chosen : Slice U64)
    (k m id : U64) (base : place.Spread) (i : Usize) (hi : i.val ≤ chosen.length) :
    place.try_slots_loop places chosen k m id base i ⦃ r => match r with
      | none => True
      | some c => c.length = chosen.length ∧
          ∃ s, SpreadOf places (alloc.vec.Vec.deref c) m s ∧ NoWorse s base ⦄ := by
  unfold place.try_slots_loop
  simp only []
  split
  · step as ⟨ c, hc ⟩
    have hcl : i.val < c.length := by
      have : c.length = chosen.length := by simp [alloc.vec.Vec.length, hc]
      scalar_tac
    step as ⟨ v, back, hv, hbk ⟩
    subst hbk
    step as ⟨ i2, hi2 ⟩
    have hlen1 : (c.set i id).length = chosen.length := by
      simp [alloc.vec.Vec.length, hc]
    split
    · simp only [lift, alloc.vec.Vec.deref_mut, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      have hsl : (c.set i id).slice.length = chosen.length := hlen1
      step with swap_val (c.set i id).slice 0#usize i (by scalar_tac) (by scalar_tac)
        as ⟨ l1, hl1 ⟩
      have hl1len : (alloc.vec.Vec.mk l1).length = chosen.length := by
        show l1.length = _
        simp only [Slice.length] at hsl ⊢
        rw [hl1]; simpa using hsl
      step with spread_of_spec as ⟨ s, hs ⟩
      step as ⟨ b, hb ⟩
      split
      · rename_i hbt
        rw [WP.spec_ok]
        exact ⟨hl1len, s, hs, hb.mp hbt⟩
      · step*
    · step with spread_of_spec as ⟨ s, hs ⟩
      step as ⟨ b, hb ⟩
      split
      · rename_i hbt
        rw [WP.spec_ok]
        exact ⟨hlen1, s, hs, hb.mp hbt⟩
      · step*
  · simp
termination_by chosen.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem place.try_slots_spec (places : Slice place.Place) (chosen : Slice U64)
    (k m id : U64) (base : place.Spread) :
    place.try_slots places chosen k m id base ⦃ r => match r with
      | none => True
      | some c => c.length = chosen.length ∧
          ∃ s, SpreadOf places (alloc.vec.Vec.deref c) m s ∧ NoWorse s base ⦄ := by
  unfold place.try_slots
  step*

@[step]
theorem place.try_places_loop_spec (places : Slice place.Place) (existing chosen : Slice U64)
    (k m size : U64) (loc : Slice U64) (base : place.Spread) (j : Usize)
    (hj : j.val ≤ places.length) :
    place.try_places_loop places existing chosen k m size loc base j ⦃ r => match r with
      | none => True
      | some c => c.length = chosen.length ∧
          ∃ s, SpreadOf places (alloc.vec.Vec.deref c) m s ∧ NoWorse s base ⦄ := by
  unfold place.try_places_loop
  simp only []
  split
  · step as ⟨ p, hp ⟩
    step as ⟨ b, hb ⟩
    split
    · step as ⟨ o, ho ⟩
      split
      · step*
      · rename_i c heq
        simp only [WP.spec_ok]
        simpa using ho
    · step*
  · simp
termination_by places.length - j.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem place.try_places_spec (places : Slice place.Place) (existing chosen : Slice U64)
    (k m size : U64) (loc : Slice U64) (base : place.Spread) :
    place.try_places places existing chosen k m size loc base ⦃ r => match r with
      | none => True
      | some c => c.length = chosen.length ∧
          ∃ s, SpreadOf places (alloc.vec.Vec.deref c) m s ∧ NoWorse s base ⦄ := by
  unfold place.try_places
  step*

/-- A large file's local piece (`local_first`): the places `choose` gave, unchanged, or changed
only when the stripe is then spread no worse at any level (as many pieces, regions, homes, boxes
and disks, and as many of each that can be lost), as `spread` measures it. It never fails. -/
theorem place.local_first_spec (places : Slice place.Place) (existing chosen : Slice U64)
    (k m size : U64) (loc : Slice U64) :
    place.local_first places existing chosen k m size loc ⦃ r =>
      r.length = chosen.length ∧
      (r.val = chosen.val ∨
        ∃ s0 s1, SpreadOf places chosen m s0 ∧
          SpreadOf places (alloc.vec.Vec.deref r) m s1 ∧ NoWorse s1 s0) ⦄ := by
  unfold place.local_first
  have hcl : ∀ (c : alloc.vec.Vec U64), c.val = chosen.val → c.length = chosen.length := by
    intro c hc; simp [alloc.vec.Vec.length, Slice.length, hc]
  split
  · step as ⟨ c, hc ⟩
    exact ⟨hcl c hc, Or.inl hc⟩
  · step as ⟨ b, _ ⟩
    split
    · step as ⟨ c, hc ⟩
      exact ⟨hcl c hc, Or.inl hc⟩
    · step with spread_of_spec as ⟨ base, hbase ⟩
      step as ⟨ o, ho ⟩
      cases o with
      | none =>
        step as ⟨ o1, ho1 ⟩
        cases o1 with
        | none =>
          step as ⟨ c, hc ⟩
          exact ⟨hcl c hc, Or.inl hc⟩
        | some c =>
          obtain ⟨hl, s, hs, hw⟩ := ho1
          simp only [WP.spec_ok]
          exact ⟨hl, Or.inr ⟨base, s, hbase, hs, hw⟩⟩
      | some j =>
        obtain ⟨hjl, _, _⟩ := ho
        step as ⟨ c, hc ⟩
        have hcs : c.slice.length = chosen.length := hcl c hc
        simp only [lift, alloc.vec.Vec.deref_mut, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
        step with swap_val c.slice 0#usize j (by scalar_tac) (by scalar_tac) as ⟨ l1, hl1 ⟩
        have hl1len : (alloc.vec.Vec.mk l1).length = chosen.length := by
          show l1.length = _
          simp [Slice.length, hl1] at hcs ⊢
          simpa [alloc.vec.Vec.slice, List.length_set] using hcs
        step with spread_of_spec as ⟨ s, hs ⟩
        step as ⟨ b1, hb1 ⟩
        split
        · rename_i hbt
          simp only [WP.spec_ok]
          exact ⟨hl1len, Or.inr ⟨base, s, hbase, hs, hb1.mp hbt⟩⟩
        · step as ⟨ o1, ho1 ⟩
          cases o1 with
          | none =>
            simp only [WP.spec_ok]
            exact ⟨hcl c hc, Or.inl hc⟩
          | some c2 =>
            obtain ⟨hl, s2, hs2, hw⟩ := ho1
            simp only [WP.spec_ok]
            exact ⟨hl, Or.inr ⟨base, s2, hbase, hs2, hw⟩⟩

end StorageCore
