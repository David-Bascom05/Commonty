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

/-- The path of version `k`, if there is one. -/
def pathAt (l : List index.Version) (k : ℕ) : Option (List U8) := l[k]?.map (·.path.val)

theorem pathAt_of_lt {l : List index.Version} {k : ℕ} (h : k < l.length) :
    pathAt l k = some l[k].path.val := by simp [pathAt, h]

@[step]
theorem index.listing_loop0_loop0_spec (v : alloc.vec.Vec index.Version) (start e : Usize)
    (hs : start.val < e.val) (he : e.val ≤ v.length)
    (hr : ∀ k, start.val ≤ k → k < e.val → pathAt v.val k = pathAt v.val start.val) :
    index.listing_loop0_loop0 v start e ⦃ r => e.val ≤ r.val ∧ r.val ≤ v.length ∧
      (∀ k, start.val ≤ k → k < r.val → pathAt v.val k = pathAt v.val start.val) ∧
      (r.val < v.length → pathAt v.val r.val ≠ pathAt v.val start.val) ⦄ := by
  unfold index.listing_loop0_loop0
  simp only []
  split
  · have hel : e.val < v.val.length := by scalar_tac
    have hsl : start.val < v.val.length := by omega
    step as ⟨ a, ha ⟩
    step as ⟨ b, hb ⟩
    step as ⟨ o, ho ⟩
    obtain ⟨hlt, heq, hgt⟩ := ho
    simp only [Vec.deref_val] at heq
    have hiff : o = .eq ↔ pathAt v.val e.val = pathAt v.val start.val := by
      rw [heq, pathAt_of_lt hel, pathAt_of_lt hsl, ← ha, ← hb]
      constructor
      · intro h; rw [bkey_inj h]
      · intro h; simp at h; rw [h]
    cases o with
    | eq =>
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok, ↓reduceIte]
      step as ⟨ e1, he1 ⟩
      have hr' : ∀ k, start.val ≤ k → k < e1.val → pathAt v.val k = pathAt v.val start.val := by
        intro k h1 h2
        rcases Nat.lt_or_ge k e.val with h | h
        · exact hr k h1 h
        · have : k = e.val := by omega
          subst this; exact hiff.mp rfl
      apply WP.spec_mono (index.listing_loop0_loop0_spec v start e1 (by omega) (by scalar_tac) hr')
      intro r ⟨h1, h2, h3, h4⟩; exact ⟨by omega, h2, h3, h4⟩
    | lt =>
      simp only [Aeneas.Std.bind_ok, Bool.false_eq_true, ↓reduceIte]
      rw [WP.spec_ok]
      exact ⟨le_rfl, by scalar_tac, hr, fun _ h => absurd (hiff.mpr h) (by simp)⟩
    | gt =>
      simp only [Aeneas.Std.bind_ok, Bool.false_eq_true, ↓reduceIte]
      rw [WP.spec_ok]
      exact ⟨le_rfl, by scalar_tac, hr, fun _ h => absurd (hiff.mpr h) (by simp)⟩
  · rw [WP.spec_ok]
    exact ⟨le_rfl, he, hr, fun h => absurd h (by scalar_tac)⟩
termination_by v.length - e.val
decreasing_by all_goals scalar_decr_tac

theorem wins_trans {a b c : index.Version} (h1 : Wins a b) (h2 : Wins b c) : Wins a c := by
  unfold Wins at *
  rcases h1 with h1 | ⟨h1, h1'⟩ <;> rcases h2 with h2 | ⟨h2, h2'⟩
  · left; omega
  · left; omega
  · left; omega
  · right; exact ⟨by omega, lt_trans h2' h1'⟩

theorem wins_asymm {a b : index.Version} (h : Wins a b) : ¬ Wins b a := by
  unfold Wins at *
  rcases h with h | ⟨h, h'⟩ <;> rintro (g | ⟨g, g'⟩)
  · omega
  · omega
  · omega
  · exact lt_asymm h' g'

/-- Version `j` beats version `w` (both exist). -/
def WinsAt (l : List index.Version) (j w : ℕ) : Prop :=
  ∃ hj : j < l.length, ∃ hw : w < l.length, Wins l[j] l[w]

/-- The winner so far among `[start, i)`: none when nothing there is listed, else a listed
version no other listed one there beats. -/
def WinInv (idx : index.Index) (H : List Bool) (start i : ℕ) : Option Usize → Prop
  | none => ∀ j, start ≤ j → j < i → ¬ Listed idx H j
  | some w => start ≤ w.val ∧ w.val < i ∧ Listed idx H w.val ∧
      ∀ j, start ≤ j → j < i → Listed idx H j → j ≠ w.val → ¬ WinsAt idx.versions.val j w.val

@[step]
theorem index.listing_loop0_loop1_spec (v : alloc.vec.Vec index.Version)
    (fg : alloc.vec.Vec index.VersionId) (is_head : alloc.vec.Vec Bool) (e : Usize)
    (winner : Option Usize) (i : Usize) (start : ℕ)
    (he : e.val ≤ v.length) (hh : is_head.length = v.length) (hf : SortedBy idkey fg.val)
    (hi1 : start ≤ i.val) (hi2 : i.val ≤ e.val)
    (hinv : WinInv ⟨v, fg⟩ is_head.val start i.val winner) :
    index.listing_loop0_loop1 v fg is_head e winner i ⦃ r =>
      WinInv ⟨v, fg⟩ is_head.val start e.val r ⦄ := by
  unfold index.listing_loop0_loop1
  split
  · have hil : i.val < v.val.length := by scalar_tac
    step with index.listed_spec as ⟨ b, hb ⟩
    all_goals try (simp [Slice.length, alloc.vec.Vec.length] at *; omega; done)
    simp only [Vec.deref_val] at hb
    split
    · rename_i hbt
      have hL : Listed ⟨v, fg⟩ is_head.val i.val := hb.mp hbt
      cases winner with
      | none =>
        simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
        step as ⟨ i1, hi1' ⟩
        apply index.listing_loop0_loop1_spec v fg is_head e (some i) i1 start he hh hf (by omega) (by scalar_tac)
        refine ⟨hi1, by omega, hL, fun j h1 h2 h3 h4 => ?_⟩
        exfalso
        rcases Nat.lt_or_ge j i.val with h | h
        · exact hinv j h1 h h3
        · exact h4 (by omega)
      | some w =>
        obtain ⟨w1, w2, w3, w4⟩ := hinv
        have hwl : w.val < v.val.length := by omega
        step as ⟨ a, ha ⟩
        step as ⟨ c, hc ⟩
        step as ⟨ b1, hb1 ⟩
        split
        · rename_i hw
          have hW : Wins v.val[i.val] v.val[w.val] := by rw [ha, hc] at hb1; exact hb1.mp hw
          simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
          step as ⟨ i1, hi1' ⟩
          apply index.listing_loop0_loop1_spec v fg is_head e (some i) i1 start he hh hf (by omega) (by scalar_tac)
          refine ⟨hi1, by omega, hL, fun j h1 h2 h3 h4 => ?_⟩
          rintro ⟨hj, _, hji⟩
          rcases Nat.lt_or_ge j i.val with h | h
          · by_cases hjw : j = w.val
            · subst hjw; exact wins_asymm hW hji
            · exact w4 j h1 h h3 hjw ⟨hj, hwl, wins_trans hji hW⟩
          · exact h4 (by omega)
        · rename_i hw
          have hW : ¬ Wins v.val[i.val] v.val[w.val] := by rw [ha, hc] at hb1; exact fun h => hw (hb1.mpr h)
          simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
          step as ⟨ i1, hi1' ⟩
          apply index.listing_loop0_loop1_spec v fg is_head e (some w) i1 start he hh hf (by omega) (by scalar_tac)
          refine ⟨w1, by omega, w3, fun j h1 h2 h3 h4 => ?_⟩
          rcases Nat.lt_or_ge j i.val with h | h
          · exact w4 j h1 h h3 h4
          · have : j = i.val := by omega
            subst this; rintro ⟨_, _, hji⟩; exact hW hji
    · rename_i hbt
      have hL : ¬ Listed ⟨v, fg⟩ is_head.val i.val := fun h => hbt (hb.mpr h)
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      step as ⟨ i1, hi1' ⟩
      apply index.listing_loop0_loop1_spec v fg is_head e winner i1 start he hh hf (by omega) (by scalar_tac)
      cases winner with
      | none =>
        intro j h1 h2
        rcases Nat.lt_or_ge j i.val with h | h
        · exact hinv j h1 h
        · have : j = i.val := by omega
          subst this; exact hL
      | some w =>
        obtain ⟨w1, w2, w3, w4⟩ := hinv
        refine ⟨w1, by omega, w3, fun j h1 h2 h3 h4 => ?_⟩
        rcases Nat.lt_or_ge j i.val with h | h
        · exact w4 j h1 h h3 h4
        · have : j = i.val := by omega
          subst this; exact absurd h3 hL
  · rw [WP.spec_ok]
    have : i.val = e.val := by scalar_tac
    rw [← this]; exact hinv
termination_by e.val - i.val
decreasing_by all_goals scalar_decr_tac

/-- An entry as (version index, conflict). -/
def ent (e : index.Entry) : ℕ × Bool := (e.at.val, e.conflict)

theorem cast_usize_u64 (n : Usize) : (UScalar.cast .U64 n).val = n.val := by
  have := Usize.bounds_eq
  rw [UScalar.cast_val_mod_pow_of_inBounds_eq] <;> scalar_tac

/-- The conflict entries of a run: every listed version of `[j, e)` other than the winner. -/
def conflicts (idx : index.Index) (H : List Bool) (w j e : ℕ) : List (ℕ × Bool) :=
  ((List.range' j (e - j)).filter (fun k => decide (k ≠ w ∧ Listed idx H k))).map (fun k => (k, true))

@[step]
theorem index.listing_loop0_loop2_spec (v : alloc.vec.Vec index.Version)
    (fg : alloc.vec.Vec index.VersionId) (is_head : alloc.vec.Vec Bool) (out : alloc.vec.Vec index.Entry)
    (e w j : Usize) (he : e.val ≤ v.length) (hh : is_head.length = v.length)
    (hf : SortedBy idkey fg.val) (hj : j.val ≤ e.val) (hcap : out.length + (e.val - j.val) ≤ Usize.max) :
    index.listing_loop0_loop2 v fg is_head out e w j ⦃ r =>
      r.val.map ent = out.val.map ent ++ conflicts ⟨v, fg⟩ is_head.val w.val j.val e.val ⦄ := by
  unfold index.listing_loop0_loop2
  split
  · have hjl : j.val < v.val.length := by scalar_tac
    have hc : conflicts ⟨v, fg⟩ is_head.val w.val j.val e.val =
        (if j.val ≠ w.val ∧ Listed ⟨v, fg⟩ is_head.val j.val then [(j.val, true)] else []) ++
          conflicts ⟨v, fg⟩ is_head.val w.val (j.val + 1) e.val := by
      unfold conflicts
      rw [show e.val - j.val = (e.val - (j.val + 1)) + 1 by scalar_tac, List.range'_succ]
      rw [List.filter_cons]
      split <;> simp_all
    split
    · rename_i hne
      have hne' : j.val ≠ w.val := by
        intro h; rw [UScalar.eq_of_val_eq h] at hne; simp at hne
      step with index.listed_spec as ⟨ b, hb ⟩
      all_goals try (simp [Slice.length, alloc.vec.Vec.length] at *; omega; done)
      simp only [Vec.deref_val] at hb
      split
      · rename_i hbt
        simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
        step as ⟨ o1, ho1 ⟩
        step as ⟨ j1, hj1 ⟩
        apply WP.spec_mono (index.listing_loop0_loop2_spec v fg is_head o1 e w j1 he hh hf (by scalar_tac)
          (by simp [alloc.vec.Vec.length, ho1] at *; scalar_tac))
        intro r hr
        rw [hr, ho1, hc, hj1]
        simp [ent, cast_usize_u64, hne', hb.mp hbt]
      · rename_i hbt
        simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
        step as ⟨ j1, hj1 ⟩
        apply WP.spec_mono (index.listing_loop0_loop2_spec v fg is_head out e w j1 he hh hf (by scalar_tac)
          (by scalar_tac))
        intro r hr
        rw [hr, hc, hj1]
        have : ¬ Listed ⟨v, fg⟩ is_head.val j.val := fun h => hbt (hb.mpr h)
        simp [this]
    · rename_i heq
      have heq' : j.val = w.val := by simp at heq; rw [heq]
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      step as ⟨ j1, hj1 ⟩
      apply WP.spec_mono (index.listing_loop0_loop2_spec v fg is_head out e w j1 he hh hf (by scalar_tac)
        (by scalar_tac))
      intro r hr
      rw [hr, hc, hj1]
      simp [heq']
  · rw [WP.spec_ok]
    have : e.val - j.val = 0 := by scalar_tac
    simp [conflicts, this]
termination_by e.val - j.val
decreasing_by all_goals scalar_decr_tac

/-- Equal paths sit together: anything between two versions of a path has that path too. -/
def Grouped (l : List index.Version) : Prop :=
  ∀ a b c, a ≤ b → b ≤ c → c < l.length → pathAt l a = pathAt l c → pathAt l b = pathAt l a

/-- `s` starts a run: nothing before it has its path's neighbour. -/
def Boundary (l : List index.Version) (s : ℕ) : Prop :=
  s = 0 ∨ l.length ≤ s ∨ pathAt l (s - 1) ≠ pathAt l s

theorem sep {l : List index.Version} (hg : Grouped l) {s a b : ℕ} (hb : Boundary l s)
    (ha : a < s) (hsb : s ≤ b) (hbl : b < l.length) : pathAt l a ≠ pathAt l b := by
  intro h
  rcases hb with hb | hb | hb
  · omega
  · omega
  · apply hb
    rw [hg a (s - 1) b (by omega) (by omega) hbl h, hg a s b (by omega) hsb hbl h]

theorem conflicts_mem {idx : index.Index} {H : List Bool} {w j e : ℕ} {x : ℕ × Bool} :
    x ∈ conflicts idx H w j e ↔ x.2 = true ∧ j ≤ x.1 ∧ x.1 < e ∧ x.1 ≠ w ∧ Listed idx H x.1 := by
  unfold conflicts
  simp only [List.mem_map, List.mem_filter, List.mem_range', decide_eq_true_eq]
  constructor
  · rintro ⟨k, ⟨⟨i, hi, rfl⟩, h1, h2⟩, rfl⟩
    refine ⟨rfl, ?_, ?_, h1, h2⟩ <;> simp <;> omega
  · obtain ⟨k, b⟩ := x
    rintro ⟨h0, h1, h2, h3, h4⟩
    simp at h0 h1 h2 h3; subst h0
    exact ⟨k, ⟨⟨k - j, by omega, by omega⟩, h3, h4⟩, rfl⟩

theorem conflicts_nodup (idx : index.Index) (H : List Bool) (w j e : ℕ) :
    ((conflicts idx H w j e).map Prod.fst).Nodup := by
  unfold conflicts
  rw [List.map_map]
  simp only [Function.comp_def, List.map_id']
  exact (List.nodup_range' (s := j) (n := e - j)).filter _

/-- What the listing has built over `[0, s)`, as (index, conflict) pairs. -/
def LInv (idx : index.Index) (H : List Bool) (O : List (ℕ × Bool)) (s : ℕ) : Prop :=
  (∀ x ∈ O, x.1 < s ∧ Listed idx H x.1) ∧
  (O.map Prod.fst).Nodup ∧
  (∀ i, i < s → Listed idx H i → i ∈ O.map Prod.fst) ∧
  (∀ x ∈ O, x.2 = false → ∀ j, j < s → Listed idx H j → pathAt idx.versions.val j = pathAt idx.versions.val x.1 →
    j ≠ x.1 → ¬ WinsAt idx.versions.val j x.1) ∧
  (∀ x ∈ O, x.2 = true → ∃ y ∈ O, y.2 = false ∧ pathAt idx.versions.val y.1 = pathAt idx.versions.val x.1) ∧
  (∀ x ∈ O, ∀ y ∈ O, x.2 = false → y.2 = false →
    pathAt idx.versions.val x.1 = pathAt idx.versions.val y.1 → x.1 = y.1)

theorem LInv.length_le {idx : index.Index} {H : List Bool} {O : List (ℕ × Bool)} {s : ℕ}
    (h : LInv idx H O s) : O.length ≤ s := by
  have hs : (O.map Prod.fst).Subperm (List.range s) :=
    h.2.1.subperm (fun x hx => by
      obtain ⟨y, hy, rfl⟩ := List.mem_map.mp hx
      exact List.mem_range.mpr (h.1 y hy).1)
  simpa using hs.length_le

theorem LInv.skip {idx : index.Index} {H : List Bool} {O : List (ℕ × Bool)} {s e : ℕ}
    (h : LInv idx H O s) (hse : s ≤ e) (hn : ∀ j, s ≤ j → j < e → ¬ Listed idx H j) :
    LInv idx H O e := by
  obtain ⟨a, b, c, d, f, g⟩ := h
  refine ⟨fun x hx => ⟨by have := (a x hx).1; omega, (a x hx).2⟩, b, fun i hi hl => ?_,
    fun x hx hx2 j hj hl => ?_, f, g⟩
  · rcases Nat.lt_or_ge i s with h | h
    · exact c i h hl
    · exact absurd hl (hn i h hi)
  · rcases Nat.lt_or_ge j s with h | h
    · exact d x hx hx2 j h hl
    · exact absurd hl (hn j h hj)

theorem LInv.add {idx : index.Index} {H : List Bool} {O : List (ℕ × Bool)} {s e w : ℕ}
    (h : LInv idx H O s) (hg : Grouped idx.versions.val) (hb : Boundary idx.versions.val s)
    (hse : s ≤ e) (he : e ≤ idx.versions.val.length)
    (hrun : ∀ k, s ≤ k → k < e → pathAt idx.versions.val k = pathAt idx.versions.val s)
    (hw1 : s ≤ w) (hw2 : w < e) (hwl : Listed idx H w)
    (hwin : ∀ j, s ≤ j → j < e → Listed idx H j → j ≠ w → ¬ WinsAt idx.versions.val j w) :
    LInv idx H (O ++ [(w, false)] ++ conflicts idx H w s e) e := by
  obtain ⟨a, b, c, d, f, g⟩ := h
  have hlen : ∀ {k}, Listed idx H k → k < idx.versions.val.length := fun hk => hk.2.1
  have hpw : ∀ k, s ≤ k → k < e → pathAt idx.versions.val k = pathAt idx.versions.val w := by
    intro k h1 h2; rw [hrun k h1 h2, hrun w hw1 hw2]
  have hO : ∀ x ∈ O, x.1 < s := fun x hx => (a x hx).1
  simp only [LInv, List.mem_append, List.mem_singleton]
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
  · rintro x ((hx | rfl) | hx)
    · exact ⟨by have := hO x hx; omega, (a x hx).2⟩
    · exact ⟨hw2, hwl⟩
    · have := conflicts_mem.mp hx; exact ⟨this.2.2.1, this.2.2.2.2⟩
  · rw [List.map_append, List.map_append, List.nodup_append, List.nodup_append]
    refine ⟨⟨b, by simp, ?_⟩, conflicts_nodup _ _ _ _ _, ?_⟩
    · intro x hx y hy; simp at hy; subst hy
      obtain ⟨z, hz, rfl⟩ := List.mem_map.mp hx; have := hO z hz; omega
    · intro x hx y hy
      obtain ⟨z, hz, rfl⟩ := List.mem_map.mp hy
      have hz' := conflicts_mem.mp hz
      rw [List.mem_append] at hx
      rcases hx with hx | hx
      · obtain ⟨u, hu, rfl⟩ := List.mem_map.mp hx; have := hO u hu; omega
      · simp at hx; rw [hx]; exact fun h => hz'.2.2.2.1 h.symm
  · intro i hi hl
    simp only [List.map_append, List.mem_append, List.map_cons, List.map_nil, List.mem_singleton]
    rcases Nat.lt_or_ge i s with h | h
    · exact Or.inl (Or.inl (c i h hl))
    · by_cases hiw : i = w
      · exact Or.inl (Or.inr hiw)
      · right; apply List.mem_map.mpr
        exact ⟨(i, true), conflicts_mem.mpr ⟨rfl, h, hi, hiw, hl⟩, rfl⟩
  · rintro x ((hx | rfl) | hx) hx2 j hj hl hp hne
    · rcases Nat.lt_or_ge j s with h | h
      · exact d x hx hx2 j h hl hp hne
      · exact absurd hp.symm (sep hg hb (hO x hx) h (hlen hl))
    · rcases Nat.lt_or_ge j s with h | h
      · exact absurd hp (sep hg hb h hw1 (hlen hwl))
      · exact hwin j h hj hl hne
    · have := (conflicts_mem.mp hx).1; rw [hx2] at this; simp at this
  · rintro x ((hx | rfl) | hx) hx2
    · obtain ⟨y, hy, h1, h2⟩ := f x hx hx2
      exact ⟨y, Or.inl (Or.inl hy), h1, h2⟩
    · simp at hx2
    · have hx' := conflicts_mem.mp hx
      exact ⟨(w, false), Or.inl (Or.inr rfl), rfl, (hpw x.1 hx'.2.1 hx'.2.2.1).symm⟩
  · rintro x ((hx | rfl) | hx) y ((hy | rfl) | hy) hx2 hy2 hp
    · exact g x hx y hy hx2 hy2 hp
    · exact absurd hp (sep hg hb (hO x hx) hw1 (hlen hwl))
    · have := (conflicts_mem.mp hy).1; rw [hy2] at this; simp at this
    · exact absurd hp.symm (sep hg hb (hO y hy) hw1 (hlen hwl))
    · rfl
    · have := (conflicts_mem.mp hy).1; rw [hy2] at this; simp at this
    all_goals (have := (conflicts_mem.mp hx).1; rw [hx2] at this; simp at this)

@[step]
theorem index.listing_loop0_spec (idx : index.Index) (is_head : alloc.vec.Vec Bool)
    (out : alloc.vec.Vec index.Entry) (start : Usize)
    (hs : start.val ≤ idx.versions.length) (hh : is_head.length = idx.versions.length)
    (hf : SortedBy idkey idx.forgotten.val) (hg : Grouped idx.versions.val)
    (hlen : idx.versions.length < Usize.max) (hb : Boundary idx.versions.val start.val)
    (hinv : LInv idx is_head.val (out.val.map ent) start.val) :
    index.listing_loop0 idx is_head out start ⦃ r =>
      LInv idx is_head.val (r.val.map ent) idx.versions.length ⦄ := by
  unfold index.listing_loop0
  simp only []
  split
  · have hsl : start.val < idx.versions.val.length := by scalar_tac
    step as ⟨ e0, he0 ⟩
    step as ⟨ e1, h1, h2, h3, h4 ⟩
    have hb1 : Boundary idx.versions.val e1.val := by
      right
      rcases Nat.lt_or_ge e1.val idx.versions.val.length with h | h
      · right; rw [h3 (e1.val - 1) (by omega) (by omega)]; exact (h4 h).symm
      · left; exact h
    apply WP.spec_bind (index.listing_loop0_loop1_spec idx.versions idx.forgotten is_head e1 none start
      start.val h2 hh hf le_rfl (by omega) (fun j h1 h2 => by omega))
    intro win hwin
    cases win with
    | none =>
      simp only []
      apply index.listing_loop0_spec idx is_head out e1 (by scalar_tac) hh hf hg hlen hb1
      exact hinv.skip (by omega) hwin
    | some w =>
      simp only []
      obtain ⟨w1, w2, w3, w4⟩ := hwin
      have hol := hinv.length_le
      simp only [List.length_map] at hol
      simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      step as ⟨ o1, ho1 ⟩
      all_goals try (simp [alloc.vec.Vec.length] at *; scalar_tac; done)
      have ho1l : o1.length = out.length + 1 := by simp [alloc.vec.Vec.length, ho1]
      apply WP.spec_bind (index.listing_loop0_loop2_spec idx.versions idx.forgotten is_head o1 e1 w start
        h2 hh hf (by omega) (by rw [ho1l]; simp [alloc.vec.Vec.length] at *; scalar_tac))
      intro o2 ho2
      apply index.listing_loop0_spec idx is_head o2 e1 (by scalar_tac) hh hf hg hlen hb1
      rw [ho2, ho1]
      simp only [List.map_append, List.map_cons, List.map_nil]
      have : ent { «at» := UScalar.cast .U64 w, conflict := false } = (w.val, false) := by
        simp [ent, cast_usize_u64]
      rw [this]
      exact hinv.add hg hb (by omega) (by scalar_tac) h3 w1 w2 w3 w4
  · rw [WP.spec_ok]
    have : start.val = idx.versions.length := by scalar_tac
    rw [← this]; exact hinv
termination_by idx.versions.length - start.val
decreasing_by all_goals scalar_decr_tac

theorem vkey_path_le {a b : index.Version} (h : vkey a < vkey b) : bkey a.path.val ≤ bkey b.path.val := by
  unfold vkey at h
  rcases List.cons_lt_cons_iff.mp h with h | ⟨h, _⟩
  · exact le_of_lt h
  · exact le_of_eq h

/-- Canonical indexes are sorted by path first, so each path's versions sit together. -/
theorem grouped_of_sorted {l : List index.Version} (hs : SortedBy vkey l) : Grouped l := by
  intro a b c hab hbc hc hac
  have hbl : b < l.length := by omega
  have hal : a < l.length := by omega
  rw [pathAt_of_lt hal, pathAt_of_lt hc] at hac
  rw [pathAt_of_lt hbl, pathAt_of_lt hal]
  simp only [Option.some.injEq] at hac ⊢
  have pw := List.pairwise_iff_getElem.mp hs
  have h1 : bkey l[a].path.val ≤ bkey l[b].path.val := by
    rcases Nat.lt_or_ge a b with h | h
    · exact vkey_path_le (pw a b hal hbl h)
    · have : a = b := by omega
      subst this; exact le_rfl
  have h2 : bkey l[b].path.val ≤ bkey l[c].path.val := by
    rcases Nat.lt_or_ge b c with h | h
    · exact vkey_path_le (pw b c hbl hc h)
    · have : b = c := by omega
      subst this; exact le_rfl
  rw [← hac] at h2
  exact bkey_inj (le_antisymm h2 h1)

/-- `listing`: over the heads `H` of a canonical index, every listed version (a head, not
deleted, not forgotten) appears exactly once; for each path exactly one entry is the plain
(non-conflict) one, and no other listed version of that path beats it (later time, then larger
id); every other listed version of the path is a conflict entry, and each conflict entry has
its path's plain entry. -/
theorem index.listing_spec (idx : index.Index) (hc : Canonical idx)
    (hlen : idx.versions.length < Usize.max) :
    index.listing idx ⦃ r =>
      let H := idx.versions.val.map (fun v => decide (v.id ∉ idx.versions.val.filterMap (·.parent)))
      let O := r.val.map ent
      let P := pathAt idx.versions.val
      (∀ x ∈ O, Listed idx H x.1) ∧ (O.map Prod.fst).Nodup ∧
      (∀ i, Listed idx H i → i ∈ O.map Prod.fst) ∧
      (∀ x ∈ O, x.2 = false → ∀ j, Listed idx H j → P j = P x.1 → j ≠ x.1 →
        ¬ WinsAt idx.versions.val j x.1) ∧
      (∀ x ∈ O, x.2 = true → ∃ y ∈ O, y.2 = false ∧ P y.1 = P x.1) ∧
      (∀ x ∈ O, ∀ y ∈ O, x.2 = false → y.2 = false → P x.1 = P y.1 → x.1 = y.1) ⦄ := by
  unfold index.listing
  step with index.heads_spec as ⟨ H, hH ⟩
  have hhl : H.length = idx.versions.length := by
    simp [alloc.vec.Vec.length, hH]
  apply WP.spec_mono (index.listing_loop0_spec idx H _ 0#usize (by simp) hhl hc.2
    (grouped_of_sorted hc.1) hlen (Or.inl rfl) ?_)
  · rintro r ⟨a, b, c, d, f, g⟩
    rw [hH] at a c d
    refine ⟨fun x hx => (a x hx).2, b, fun i hi => c i hi.2.1 hi, fun x hx hx2 j hl => d x hx hx2 j hl.2.1 hl,
      f, g⟩
  · simp [LInv]

end StorageCore
