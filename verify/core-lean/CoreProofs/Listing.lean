import CoreProofs.Tombstone
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

/-- Version `i` is kept history for `path`: that path, and not forgotten. -/
def InHist (idx : index.Index) (path : List U8) (i : ℕ) : Prop :=
  ∃ h : i < idx.versions.val.length, idx.versions.val[i].path.val = path ∧
    idx.versions.val[i].id ∉ idx.forgotten.val

instance (idx : index.Index) (path : List U8) (i : ℕ) : Decidable (InHist idx path i) := by
  unfold InHist; infer_instance

theorem bkey_inj {a b : List U8} (h : bkey a = bkey b) : a = b := by
  apply List.map_injective_iff.mpr _ h
  intro x y hxy; exact UScalar.eq_of_val_eq hxy

@[step]
theorem index.in_history_spec (idx : index.Index) (path : Slice U8) (i : Usize)
    (hi : i.val < idx.versions.length) (hf : SortedBy idkey idx.forgotten.val) :
    index.in_history idx path i ⦃ b => b = true ↔ InHist idx path.val i.val ⦄ := by
  unfold index.in_history
  step as ⟨ v, hv ⟩
  step as ⟨ o, hcmp ⟩
  obtain ⟨hlt, heq, hgt⟩ := hcmp
  simp only [Vec.deref_val] at hlt heq hgt
  have hil : i.val < idx.versions.val.length := hi
  cases o with
  | eq =>
    have hp : v.path.val = path.val := bkey_inj (heq.mp rfl)
    simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok, ↓reduceIte]
    step as ⟨ c, hc ⟩
    · simpa using hf
    simp only [Vec.deref_val] at hc
    try rw [WP.spec_ok]
    rw [hv] at hc hp
    constructor
    · intro h; refine ⟨hil, hp, fun hm => ?_⟩; simp at h; rw [h] at hc; simp at hc; exact hc hm
    · rintro ⟨_, _, h2⟩; simp
      cases c
      · rfl
      · exact absurd (hc.mp rfl) h2
  | lt =>
    simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok, Bool.false_eq_true, ↓reduceIte]
    rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
    rintro ⟨_, h1, _⟩
    have := hlt.mp rfl; rw [← hv] at h1; rw [h1] at this; exact lt_irrefl _ this
  | gt =>
    simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok, Bool.false_eq_true, ↓reduceIte]
    rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
    rintro ⟨_, h1, _⟩
    have := hgt.mp rfl; rw [← hv] at h1; rw [h1] at this; exact lt_irrefl _ this

@[step]
theorem index.history_loop_spec (idx : index.Index) (path : Slice U8) (out : alloc.vec.Vec U64)
    (i : Usize) (hi : i.val ≤ idx.versions.length) (hf : SortedBy idkey idx.forgotten.val)
    (hout : out.val.map (·.val) = (List.range i.val).filter (fun j => decide (InHist idx path.val j))) :
    index.history_loop idx path out i ⦃ r =>
      r.val.map (·.val) = (List.range idx.versions.length).filter
        (fun j => decide (InHist idx path.val j)) ⦄ := by
  unfold index.history_loop
  simp only []
  have hol : out.length ≤ i.val := by
    have := congrArg List.length hout; simp at this
    have := List.length_filter_le (fun j => decide (InHist idx path.val j)) (List.range i.val)
    simp at this; simp only [alloc.vec.Vec.length]; omega
  split
  · step as ⟨ b, hb ⟩
    have hrange : List.range (i.val + 1) = List.range i.val ++ [i.val] := List.range_succ
    split
    · rename_i hbt
      have hc : (UScalar.cast .U64 i).val = i.val := by
        have := Usize.bounds_eq
        rw [UScalar.cast_val_mod_pow_of_inBounds_eq]; scalar_tac
      simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      step as ⟨ o1, ho1 ⟩
      step as ⟨ i2, hi2 ⟩
      step
      all_goals first | exact ‹_› | scalar_tac |
        (rw [hi2, hrange, List.filter_append, ho1, List.map_append, hout]; simp [hc, hb.mp hbt])
    · rename_i hbf
      step as ⟨ i2, hi2 ⟩
      step
      all_goals first | exact ‹_› | scalar_tac |
        (rw [hi2, hrange, List.filter_append, hout]; simp; exact fun h => hbf (hb.mpr h))
  · rw [WP.spec_ok]
    have : i.val = idx.versions.length := by scalar_tac
    rw [hout, this]
termination_by idx.versions.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `history`: the positions of the kept versions of one path (not forgotten), in index order. -/
theorem index.history_spec (idx : index.Index) (path : Slice U8)
    (hf : SortedBy idkey idx.forgotten.val) :
    index.history idx path ⦃ r =>
      r.val.map (·.val) = (List.range idx.versions.length).filter
        (fun j => decide (InHist idx path.val j)) ⦄ := by
  unfold index.history
  step*
  simp

/-- The later save wins; on the same time, the larger id. -/
def Wins (a b : index.Version) : Prop :=
  b.time.val < a.time.val ∨ (a.time.val = b.time.val ∧ idkey b.id < idkey a.id)

@[step]
theorem index.wins_over_spec (a b : index.Version) :
    index.wins_over a b ⦃ r => r = true ↔ Wins a b ⦄ := by
  unfold index.wins_over Wins
  split
  · rename_i hne
    have : a.time.val ≠ b.time.val := by simpa using hne
    rw [WP.spec_ok]; simp; omega
  · rename_i he
    have : a.time.val = b.time.val := by simpa using he
    step as ⟨ o, hlt, heq, hgt ⟩
    cases o with
    | lt => rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_or, not_and]
            exact ⟨by omega, fun _ h => lt_asymm h (hlt.mp rfl)⟩
    | eq => rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_or, not_and]
            refine ⟨by omega, fun _ h => ?_⟩
            rw [heq.mp rfl] at h; exact lt_irrefl _ h
    | gt => rw [WP.spec_ok]; simp only [true_iff]; right; exact ⟨this, hgt.mp rfl⟩

/-- Shown in the listing: a head, not deleted, not forgotten. -/
def Listed (idx : index.Index) (isHead : List Bool) (i : ℕ) : Prop :=
  isHead[i]? = some true ∧ ∃ h : i < idx.versions.val.length,
    idx.versions.val[i].deleted = false ∧ idx.versions.val[i].id ∉ idx.forgotten.val

instance (idx : index.Index) (isHead : List Bool) (i : ℕ) : Decidable (Listed idx isHead i) := by
  unfold Listed; infer_instance

@[step]
theorem index.listed_spec (idx : index.Index) (is_head : Slice Bool) (i : Usize)
    (hi : i.val < is_head.length) (hiv : i.val < idx.versions.length)
    (hf : SortedBy idkey idx.forgotten.val) :
    index.listed idx is_head i ⦃ b => b = true ↔ Listed idx is_head.val i.val ⦄ := by
  unfold index.listed Listed
  have hil : i.val < is_head.val.length := hi
  have hvl : i.val < idx.versions.val.length := hiv
  step as ⟨ h, hh ⟩
  have hh' : is_head.val[i.val]? = some h := by rw [hh]; simp [hil]
  split
  · rename_i ht
    step as ⟨ v, hv ⟩
    split
    · rename_i hd
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and, not_exists]
      intro _ _ h2; rw [← hv] at h2; rw [hd] at h2; simp at h2
    · rename_i hd
      step as ⟨ c, hc ⟩
      · simpa using hf
      simp only [Vec.deref_val] at hc
      try rw [WP.spec_ok]
      rw [hh', ht]
      rw [hv] at hc hd
      constructor
      · intro h; simp at h
        refine ⟨rfl, hvl, by simpa using hd, fun hm => ?_⟩
        rw [h] at hc; simp at hc; exact hc hm
      · rintro ⟨_, _, _, h2⟩; simp
        cases c
        · rfl
        · exact absurd (hc.mp rfl) h2
  · rename_i hf'
    rw [WP.spec_ok, hh']; simp only [Bool.false_eq_true, false_iff, not_and]
    intro h; simp at h; exact absurd h hf'

end StorageCore
