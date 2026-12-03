import CoreProofs.Repair
open Aeneas Aeneas.Std Result

namespace StorageCore

/-- What `give_way_to`'s loop computes on the rest of the owner's record. -/
def gw (l : List durable.Holder) (piece me best : U64) : Option U64 :=
  match l with
  | [] => if best > me then some best else none
  | x :: t =>
    if x.piece = piece then
      if x.place = me then none
      else gw t piece me (if x.place > best then x.place else best)
    else gw t piece me best

@[step]
theorem repair.give_way_to_loop_spec (kept : Slice durable.Holder) (piece me best : U64)
    (i : Usize) (hi : i.val ≤ kept.length) :
    repair.give_way_to_loop kept piece me best i ⦃ r =>
      r = gw (kept.val.drop i.val) piece me best ⦄ := by
  unfold repair.give_way_to_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have hd : kept.val.drop i.val = x :: kept.val.drop (i.val + 1) := by
      rw [hx]; exact List.drop_eq_getElem_cons (by scalar_tac)
    rw [hd]
    split
    · rename_i hp
      split
      · rename_i hm; simp [gw, hp, hm]
      · rename_i hm
        split
        · rename_i hgt
          step as ⟨ i2, hi2 ⟩
          step as ⟨ r, hr ⟩
          rw [hr, hi2]; simp [gw, hp, hm, hgt]
        · rename_i hgt
          step as ⟨ i2, hi2 ⟩
          step as ⟨ r, hr ⟩
          rw [hr, hi2]; simp [gw, hp, hm, hgt]
    · rename_i hp
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hi2]; simp [gw, hp]
  · have : kept.val.drop i.val = [] := by simp; scalar_tac
    rw [this]; simp only [gw]; split <;> simp_all
termination_by kept.length - i.val
decreasing_by all_goals scalar_decr_tac

theorem gw_some (l : List durable.Holder) (piece me : U64) :
    ∀ (best y : U64), me.val ≤ best.val → gw l piece me best = some y →
      me.val < y.val ∧ (y = best ∨ ∃ x ∈ l, x.piece = piece ∧ x.place = y) ∧
      (∀ x ∈ l, x.piece = piece → x.place ≠ me ∧ x.place.val ≤ y.val) ∧ best.val ≤ y.val := by
  induction l with
  | nil =>
    intro best y _ h
    simp only [gw] at h
    split at h
    · rename_i hgt; simp only [Option.some.injEq] at h; subst h
      refine ⟨by scalar_tac, Or.inl rfl, by simp, le_refl _⟩
    · simp at h
  | cons x t ih =>
    intro best y hb h
    simp only [gw] at h
    split at h
    · rename_i hp
      split at h
      · simp at h
      · rename_i hm
        set b' := (if x.place > best then x.place else best) with hb'
        have hbb : best.val ≤ b'.val := by rw [hb']; split <;> scalar_tac
        have hxb : x.place.val ≤ b'.val := by rw [hb']; split <;> scalar_tac
        obtain ⟨h1, h2, h3, h4⟩ := ih b' y (le_trans hb hbb) h
        refine ⟨h1, ?_, ?_, le_trans hbb h4⟩
        · rcases h2 with h2 | ⟨z, hz, hz1, hz2⟩
          · rw [hb'] at h2; split at h2
            · exact Or.inr ⟨x, by simp, hp, h2.symm⟩
            · exact Or.inl h2
          · exact Or.inr ⟨z, by simp [hz], hz1, hz2⟩
        · intro z hz hzp
          rcases List.mem_cons.mp hz with hz | hz
          · subst hz; exact ⟨hm, le_trans hxb h4⟩
          · exact h3 z hz hzp
    · rename_i hp
      obtain ⟨h1, h2, h3, h4⟩ := ih best y hb h
      refine ⟨h1, ?_, ?_, h4⟩
      · rcases h2 with h2 | ⟨z, hz, hz1, hz2⟩
        · exact Or.inl h2
        · exact Or.inr ⟨z, by simp [hz], hz1, hz2⟩
      · intro z hz hzp
        rcases List.mem_cons.mp hz with hz | hz
        · subst hz; exact absurd hzp hp
        · exact h3 z hz hzp

theorem gw_none (l : List durable.Holder) (piece me : U64) :
    ∀ (best : U64), me.val ≤ best.val → gw l piece me best = none →
      (∃ x ∈ l, x.piece = piece ∧ x.place = me) ∨
      (best.val ≤ me.val ∧ ∀ x ∈ l, x.piece = piece → x.place.val ≤ me.val) := by
  induction l with
  | nil =>
    intro best _ h
    simp only [gw] at h
    split at h
    · simp at h
    · rename_i hgt; right; refine ⟨by scalar_tac, by simp⟩
  | cons x t ih =>
    intro best hb h
    simp only [gw] at h
    split at h
    · rename_i hp
      split at h
      · rename_i hm; exact Or.inl ⟨x, by simp, hp, hm⟩
      · rename_i hm
        set b' := (if x.place > best then x.place else best) with hb'
        have hbb : best.val ≤ b'.val := by rw [hb']; split <;> scalar_tac
        have hxb : x.place.val ≤ b'.val := by rw [hb']; split <;> scalar_tac
        rcases ih b' (le_trans hb hbb) h with ⟨z, hz, hz1, hz2⟩ | ⟨h1, h2⟩
        · exact Or.inl ⟨z, by simp [hz], hz1, hz2⟩
        · right; refine ⟨le_trans hbb h1, ?_⟩
          intro z hz hzp
          rcases List.mem_cons.mp hz with hz | hz
          · subst hz; exact le_trans hxb h1
          · exact h2 z hz hzp
    · rename_i hp
      rcases ih best hb h with ⟨z, hz, hz1, hz2⟩ | ⟨h1, h2⟩
      · exact Or.inl ⟨z, by simp [hz], hz1, hz2⟩
      · right; refine ⟨h1, ?_⟩
        intro z hz hzp
        rcases List.mem_cons.mp hz with hz | hz
        · subst hz; exact absurd hzp hp
        · exact h2 z hz hzp

/-- The place a box at `me` may drop its copy for: some place `y` only when `y` is above `me`,
the owner's record keeps the piece at `y`, and it keeps it at no place `me`; `y` is the highest
place it keeps the piece at. `none` when the record keeps the piece at `me`, or nowhere above. -/
@[step]
theorem repair.give_way_to_spec (kept : Slice durable.Holder) (piece me : U64) :
    repair.give_way_to kept piece me ⦃ r =>
      match r with
      | some y => me.val < y.val ∧ (∃ x ∈ kept.val, x.piece = piece ∧ x.place = y) ∧
          ∀ x ∈ kept.val, x.piece = piece → x.place ≠ me ∧ x.place.val ≤ y.val
      | none => (∃ x ∈ kept.val, x.piece = piece ∧ x.place = me) ∨
          ∀ x ∈ kept.val, x.piece = piece → x.place.val ≤ me.val ⦄ := by
  unfold repair.give_way_to
  apply WP.spec_mono (repair.give_way_to_loop_spec kept piece me me 0#usize (by simp))
  intro r hr
  rw [show (0#usize : Usize).val = 0 from rfl, List.drop_zero] at hr
  cases r with
  | some y =>
    obtain ⟨h1, h2, h3, _⟩ := gw_some kept.val piece me me y (le_refl _) hr.symm
    refine ⟨h1, ?_, h3⟩
    rcases h2 with h2 | h2
    · subst h2; exact absurd h1 (lt_irrefl _)
    · exact h2
  | none =>
    rcases gw_none kept.val piece me me (le_refl _) hr.symm with h | ⟨_, h⟩
    · exact Or.inl h
    · exact Or.inr h

/-- Two boxes never drop their copies of a piece for each other, whatever two owner records
they read: a copy only gives way to a higher place. -/
theorem repair.give_way_to_never_both (ka kb : Slice durable.Holder) (piece a b : U64) :
    repair.give_way_to ka piece a ⦃ ya => repair.give_way_to kb piece b ⦃ yb =>
      ¬ (ya = some b ∧ yb = some a) ⦄ ⦄ := by
  apply WP.spec_mono (repair.give_way_to_spec ka piece a); intro ya ha
  apply WP.spec_mono (repair.give_way_to_spec kb piece b); intro yb hb
  rintro ⟨rfl, rfl⟩
  have := ha.1; have := hb.1; omega

end StorageCore
