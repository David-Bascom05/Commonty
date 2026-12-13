import CoreProofs.Durable
import CoreProofs.Place
open Aeneas Aeneas.Std Result
set_option linter.deprecated false
namespace StorageCore
attribute [local step] durable.rebuildable_spec

def downIds (ps : List place.Place) : List U64 :=
  (ps.filter fun p => !p.up).map (·.id)
def homeIds (ps : List place.Place) (home : U64) : List U64 :=
  (ps.filter fun p => p.home == home).map (·.id)
def unknownIds (hs : List durable.Holder) (ps : List place.Place) : List U64 :=
  (hs.filter fun h => (lookup ps h.place).isNone).map (·.place)

@[step] theorem durable.failed_home_loop0_spec (us : Slice U64) (out : alloc.vec.Vec U64)
    (i : Usize) (hi : i.val ≤ us.length)
    (hc : out.length + (us.length - i.val) ≤ Usize.max) :
    durable.failed_home_loop0 us out i ⦃ r => r.val = out.val ++ us.val.drop i.val ⦄ := by
  unfold durable.failed_home_loop0
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have hd : us.val.drop i.val = x :: us.val.drop (i.val + 1) := by
      rw [hx]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ o, ho ⟩
    step as ⟨ j, hj ⟩
    step as ⟨ r, hr ⟩
    · simp [alloc.vec.Vec.length, ho] at *; scalar_tac
    · rw [hr, ho, hd, hj]; simp
  · have : us.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by us.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step] theorem durable.failed_home_loop1_spec (ps : Slice place.Place) (home : U64)
    (out : alloc.vec.Vec U64) (i : Usize) (hi : i.val ≤ ps.length)
    (hc : out.length + (ps.length - i.val) ≤ Usize.max) :
    durable.failed_home_loop1 ps home out i ⦃ r =>
      r.val = out.val ++ homeIds (ps.val.drop i.val) home ⦄ := by
  unfold durable.failed_home_loop1
  simp only []
  split
  · step as ⟨ p, hp ⟩
    have hd : ps.val.drop i.val = p :: ps.val.drop (i.val + 1) := by
      rw [hp]; exact List.drop_eq_getElem_cons (by scalar_tac)
    split
    · rename_i heq
      step as ⟨ o, ho ⟩
      step as ⟨ j, hj ⟩
      step as ⟨ r, hr ⟩
      · simp [alloc.vec.Vec.length, ho] at *; scalar_tac
      · rw [hr, ho, hj, hd]; simp [homeIds, heq]
    · rename_i hne
      step as ⟨ j, hj ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hj, hd]; simp [homeIds, hne]
  · have : ps.val.drop i.val = [] := by simp; scalar_tac
    simp [this, homeIds]
termination_by ps.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step] theorem durable.failed_home_spec (ps : Slice place.Place) (us : Slice U64) (home : U64)
    (hc : us.length + ps.length ≤ Usize.max) :
    durable.failed_home ps us home ⦃ r => r.val = us.val ++ homeIds ps.val home ⦄ := by
  unfold durable.failed_home
  step as ⟨ f, hf ⟩
  simp only [List.drop_zero, alloc.vec.Vec.new, List.nil_append] at hf
  step as ⟨ r, hr ⟩
  simpa [hf] using hr

@[step] theorem durable.unavailable_places_loop0_spec (ps : Slice place.Place)
    (out : alloc.vec.Vec U64) (i : Usize) (hi : i.val ≤ ps.length)
    (hc : out.length + (ps.length - i.val) ≤ Usize.max) :
    durable.unavailable_places_loop0 ps out i ⦃ r =>
      r.val = out.val ++ downIds (ps.val.drop i.val) ⦄ := by
  unfold durable.unavailable_places_loop0
  simp only []
  split
  · step as ⟨ p, hp ⟩
    have hd : ps.val.drop i.val = p :: ps.val.drop (i.val + 1) := by
      rw [hp]; exact List.drop_eq_getElem_cons (by scalar_tac)
    split
    · rename_i hup
      step as ⟨ j, hj ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hj, hd]; simp [downIds, hup]
    · rename_i hdown
      step as ⟨ o, ho ⟩
      step as ⟨ j, hj ⟩
      step as ⟨ r, hr ⟩
      · simp [alloc.vec.Vec.length, ho] at *; scalar_tac
      · rw [hr, ho, hj, hd]; simp [downIds, hdown]
  · have : ps.val.drop i.val = [] := by simp; scalar_tac
    simp [this, downIds]
termination_by ps.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step] theorem durable.unavailable_places_loop1_spec (hs : Slice durable.Holder)
    (ps : Slice place.Place) (out : alloc.vec.Vec U64) (i : Usize)
    (hi : i.val ≤ hs.length) (hc : out.length + (hs.length - i.val) ≤ Usize.max) :
    durable.unavailable_places_loop1 hs ps out i ⦃ r =>
      r.val = out.val ++ unknownIds (hs.val.drop i.val) ps.val ⦄ := by
  unfold durable.unavailable_places_loop1
  simp only []
  split
  · step as ⟨ h, hh ⟩
    have hd : hs.val.drop i.val = h :: hs.val.drop (i.val + 1) := by
      rw [hh]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ o, ho ⟩
    simp only [List.drop_zero] at ho
    split
    · step as ⟨ out1, hout ⟩
      step as ⟨ j, hj ⟩
      step as ⟨ r, hr ⟩
      · simp [alloc.vec.Vec.length, hout] at *; scalar_tac
      · rw [hr, hout, hj, hd]; simp [unknownIds, ho]
    · obtain ⟨_, ho⟩ := ho
      step as ⟨ j, hj ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hj, hd]; simp [unknownIds, ho]
  · have : hs.val.drop i.val = [] := by simp; scalar_tac
    simp [this, unknownIds]
termination_by hs.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step] theorem durable.unavailable_places_spec (hs : Slice durable.Holder)
    (ps : Slice place.Place) (hc : ps.length + hs.length ≤ Usize.max) :
    durable.unavailable_places hs ps ⦃ r =>
      r.val = downIds ps.val ++ unknownIds hs.val ps.val ⦄ := by
  unfold durable.unavailable_places
  step as ⟨ u, hu ⟩
  step as ⟨ r, hr ⟩
  · have hlen : (downIds ps.val).length ≤ ps.length := by
      simp only [downIds, List.length_map]; exact List.length_filter_le _ _
    simp [alloc.vec.Vec.length, hu]; scalar_tac
  · simpa [hu] using hr

@[step] theorem durable.unique_places_loop_spec (ps : Slice place.Place)
    (known : alloc.vec.Vec U64) (i : Usize) (hi : i.val ≤ ps.length)
    (hlen : known.length ≤ i.val) (hnd : known.val.Nodup) :
    durable.unique_places_loop ps known i ⦃ r =>
      r = true ↔ (known.val ++ (ps.val.drop i.val).map (·.id)).Nodup ⦄ := by
  unfold durable.unique_places_loop
  simp only []
  split
  · step as ⟨ p, hp ⟩
    have hd : ps.val.drop i.val = p :: ps.val.drop (i.val + 1) := by
      rw [hp]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ b, hb ⟩
    split
    · have hin : p.id ∈ known.val := by simpa using hb.mp ‹b = true›
      simp only [WP.spec_ok, Bool.false_eq_true, false_iff]
      rw [hd, List.map_cons]
      intro hn
      have := (List.nodup_append.mp hn).2.2 p.id hin p.id (by simp)
      exact this rfl
    · have hnot : p.id ∉ known.val := fun h => ‹¬b = true› (hb.mpr (by simpa using h))
      step as ⟨ k, hk ⟩
      step as ⟨ j, hj ⟩
      step as ⟨ r, hr ⟩
      · simp [alloc.vec.Vec.length, hk]; scalar_tac
      · rw [hk, ← List.concat_eq_append]; exact hnd.concat hnot
      · rw [hr, hk, hj, hd]; simp
  · have : ps.val.drop i.val = [] := by simp; scalar_tac
    simp [this, hnd]
termination_by ps.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step] theorem durable.unique_places_spec (ps : Slice place.Place) :
    durable.unique_places ps ⦃ r => r = true ↔ (ps.val.map (·.id)).Nodup ⦄ := by
  unfold durable.unique_places
  step as ⟨ r, hr ⟩
  · simp
  · simpa using hr

/-- Exact mathematical count after deleting a complete home and all unavailable locations. -/
def HomeSurvives (hs : List durable.Holder) (ps : List place.Place)
    (k m : Nat) (us : List U64) (home : U64) : Prop :=
  ValidRatio k m ∧ k ≤ (survSet hs (k+m) (us ++ homeIds ps home)).card

@[step] theorem durable.survives_home_loss_loop_spec (hs : Slice durable.Holder)
    (ps : Slice place.Place) (k m : U64) (us : alloc.vec.Vec U64) (i : Usize)
    (hi : i.val ≤ ps.length) (hc : us.length + ps.length ≤ Usize.max) :
    durable.survives_home_loss_loop hs ps k m us i ⦃ r =>
      r = true ↔ ∀ p ∈ ps.val.drop i.val, HomeSurvives hs.val ps.val k.val m.val us.val p.home ⦄ := by
  unfold durable.survives_home_loss_loop
  simp only []
  split
  · step as ⟨ p, hp ⟩
    have hd : ps.val.drop i.val = p :: ps.val.drop (i.val + 1) := by
      rw [hp]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ f, hf ⟩
    · simpa using hc
    step as ⟨ b, hb ⟩
    have heq : b = true ↔ HomeSurvives hs.val ps.val k.val m.val us.val p.home := by
      simpa [HomeSurvives, hf] using hb
    split
    · have hpok := heq.mp ‹b = true›
      step as ⟨ j, hj ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hj, hd]; simp [hpok]
    · have hpbad : ¬ HomeSurvives hs.val ps.val k.val m.val us.val p.home :=
        fun h => ‹¬b = true› (heq.mpr h)
      simp [hd, hpbad]
  · have : ps.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by ps.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- The executable check is exact: valid coding, unambiguous nonempty topology,
then enough distinct pieces after every whole-home failure, excluding unknown
and already-down locations. The capacity precondition rules out allocation overflow. -/
@[step] theorem durable.survives_home_loss_spec (hs : Slice durable.Holder)
    (ps : Slice place.Place) (k m : U64)
    (hc : 2 * ps.length + hs.length ≤ Usize.max) :
    durable.survives_home_loss hs ps k m ⦃ r => r = true ↔
      ValidRatio k.val m.val ∧ ps.length ≠ 0 ∧ (ps.val.map (·.id)).Nodup ∧
      ∀ p ∈ ps.val, HomeSurvives hs.val ps.val k.val m.val
        (downIds ps.val ++ unknownIds hs.val ps.val) p.home ⦄ := by
  unfold durable.survives_home_loss
  step as ⟨ v, hv ⟩
  split
  · have hvalid := hv.mp ‹v = true›
    step as ⟨ e, he ⟩
    split
    · have hz : ps.length = 0 := by simp_all
      simp [hz]
    · have hnz : ps.length ≠ 0 := by simp_all
      step as ⟨ unique, hu ⟩
      split
      · have hnd := hu.mp ‹unique = true›
        step as ⟨ us, hus ⟩
        step as ⟨ r, hr ⟩
        · have hdown : (downIds ps.val).length ≤ ps.length := by
            simp only [downIds, List.length_map]; exact List.length_filter_le _ _
          have hunknown : (unknownIds hs.val ps.val).length ≤ hs.length := by
            simp only [unknownIds, List.length_map]; exact List.length_filter_le _ _
          simp only [alloc.vec.Vec.length, hus, List.length_append]; scalar_tac
        · simpa [hvalid, hnz, hnd, hus] using hr
      · have hbad : ¬ (ps.val.map (·.id)).Nodup := fun h => ‹¬unique = true› (hu.mpr h)
        simp [hbad]
  · have hbad : ¬ValidRatio k.val m.val := fun h => ‹¬v = true› (hv.mpr h)
    simp [hbad]
end StorageCore
