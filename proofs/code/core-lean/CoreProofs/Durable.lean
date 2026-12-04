import CoreProofs.Order
set_option linter.deprecated false
open Aeneas Aeneas.Std Result

namespace StorageCore

/-- Distinct pieces below `n` with at least one holder outside `failed`. -/
def survSet (holders : List durable.Holder) (n : Nat) (failed : List U64) : Finset U64 :=
  ((holders.filter (fun h => decide (h.piece.val < n) && decide (h.place ∉ failed))).map
    (fun h => h.piece)).toFinset

theorem survSet_append (a b : List durable.Holder) (n : Nat) (failed : List U64) :
    survSet (a ++ b) n failed = survSet a n failed ∪ survSet b n failed := by
  simp [survSet, List.filter_append, List.toFinset_append]

theorem survSet_single (h : durable.Holder) (n : Nat) (failed : List U64) :
    survSet [h] n failed = if h.piece.val < n ∧ h.place ∉ failed then {h.piece} else ∅ := by
  unfold survSet
  by_cases c1 : h.piece.val < n
  · by_cases c2 : h.place ∈ failed <;> simp_all [List.filter]
  · simp [List.filter, c1]

@[step]
theorem durable.surviving_loop_spec (holders : Slice durable.Holder) (n : U64)
    (failed : Slice U64) (seen : alloc.vec.Vec U64) (j : Usize)
    (hj : j.val ≤ holders.length) (hlen : seen.length ≤ j.val) (hnd : seen.val.Nodup)
    (hset : seen.val.toFinset = survSet (holders.val.take j.val) n.val failed.val) :
    durable.surviving_loop holders n failed seen j ⦃ r =>
      r.val.Nodup ∧ r.val.toFinset = survSet holders.val n.val failed.val ⦄ := by
  unfold durable.surviving_loop
  simp only []
  split
  · step as ⟨ h, hh ⟩
    have htake : holders.val.take (j.val + 1) = holders.val.take j.val ++ [h] := by
      rw [hh]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hs1 : survSet (holders.val.take (j.val + 1)) n.val failed.val =
        survSet (holders.val.take j.val) n.val failed.val ∪ survSet [h] n.val failed.val := by
      rw [htake, survSet_append]
    rw [survSet_single] at hs1
    have hpush : seen.length < Usize.max := by scalar_tac
    split
    · rename_i hlt
      have hlt' : h.piece.val < n.val := by scalar_tac
      step as ⟨ b, hb ⟩
      split
      · rename_i hbt
        have hf : h.place ∈ failed.val := hb.mp hbt
        step as ⟨ j1, hj1 ⟩
        step
        · rw [hj1, hs1, if_neg (by simp [hf]), Finset.union_empty, hset]
        · exact ⟨‹_›, ‹_›⟩
      · rename_i hbf
        have hf : h.place ∉ failed.val := fun hm => hbf (hb.mpr hm)
        step as ⟨ b1, hb1 ⟩
        split
        · rename_i hb1t
          have hin : h.piece ∈ seen.val := by simpa using hb1.mp hb1t
          step as ⟨ j1, hj1 ⟩
          step
          · rw [hj1, hs1, if_pos ⟨hlt', hf⟩, ← hset]
            ext x; simp only [Finset.mem_union, Finset.mem_singleton, List.mem_toFinset]
            constructor
            · intro hx; exact Or.inl hx
            · rintro (hx | rfl) <;> assumption
          · exact ⟨‹_›, ‹_›⟩
        · rename_i hb1f
          have hnin : h.piece ∉ seen.val := fun hm => hb1f (hb1.mpr (by simpa using hm))
          step as ⟨ seen1, hseen1 ⟩
          step as ⟨ j1, hj1 ⟩
          step
          · have : seen1.length = seen.length + 1 := by simp [alloc.vec.Vec.length, hseen1]
            scalar_tac
          · rw [hseen1, ← List.concat_eq_append]; exact hnd.concat hnin
          · rw [hj1, hs1, if_pos ⟨hlt', hf⟩, hseen1, ← hset]
            ext x; simp
          · exact ⟨‹_›, ‹_›⟩
    · rename_i hge
      have hge' : ¬ h.piece.val < n.val := by scalar_tac
      step as ⟨ j1, hj1 ⟩
      step
      · rw [hj1, hs1, if_neg (by simp [hge']), Finset.union_empty, hset]
      · exact ⟨‹_›, ‹_›⟩
  · have : holders.val.take j.val = holders.val := by simp; scalar_tac
    simp_all
termination_by holders.length - j.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- `surviving` counts the distinct pieces below `n` that some holder outside `failed` has. -/
@[step]
theorem durable.surviving_spec (holders : Slice durable.Holder) (n : U64) (failed : Slice U64) :
    durable.surviving holders n failed ⦃ s =>
      s.val = (survSet holders.val n.val failed.val).card ⦄ := by
  unfold durable.surviving
  step as ⟨ seen, hnd, hset ⟩ <;> try (simp [survSet]; done)
  have hc : (survSet holders.val n.val failed.val).card = seen.val.length := by
    rw [← hset, List.toFinset_card_of_nodup hnd]
  rw [hc, UScalar.cast_val_mod_pow_of_inBounds_eq]
  · simp
  · have := seen.property
    have := Usize.bounds_eq
    simp at *; scalar_tac

/-- The ratio is one the erasure code takes: `1 ≤ k ≤ 255` and `k + m ≤ 255`. -/
def ValidRatio (k m : Nat) : Prop := 1 ≤ k ∧ k ≤ 255 ∧ m ≤ 255 - k

instance (k m : Nat) : Decidable (ValidRatio k m) := by unfold ValidRatio; infer_instance

@[step]
theorem ratio.valid_ratio_spec (k m : U64) :
    ratio.valid_ratio k m ⦃ b => b = true ↔ ValidRatio k.val m.val ⦄ := by
  unfold ratio.valid_ratio ValidRatio
  simp only [ratio.MAX_PIECES]
  step*

/-- Durability check: `rebuildable` is true exactly when the ratio is valid and at least `k`
distinct pieces survive. -/
theorem durable.rebuildable_spec (holders : Slice durable.Holder) (k m : U64) (failed : Slice U64) :
    durable.rebuildable holders k m failed ⦃ b =>
      b = true ↔ ValidRatio k.val m.val ∧
        k.val ≤ (survSet holders.val (k.val + m.val) failed.val).card ⦄ := by
  unfold durable.rebuildable
  step as ⟨ v, hv ⟩
  split
  · have hvr : ValidRatio k.val m.val := hv.mp ‹_›
    have : k.val + m.val ≤ U64.max := by unfold ValidRatio at hvr; scalar_tac
    step as ⟨ n, hn ⟩
    step as ⟨ s, hs ⟩
    simp [hvr, hs, hn]
  · have : ¬ ValidRatio k.val m.val := fun h => ‹¬v = true› (hv.mpr h)
    simp [this]

/-- `spare` is the surviving count minus `k`, floored at 0, and 0 for an invalid ratio. -/
theorem durable.spare_spec (holders : Slice durable.Holder) (k m : U64) (failed : Slice U64) :
    durable.spare holders k m failed ⦃ s =>
      s.val = if ValidRatio k.val m.val then
        (survSet holders.val (k.val + m.val) failed.val).card - k.val else 0 ⦄ := by
  unfold durable.spare
  step as ⟨ v, hv ⟩
  split
  · have hvr : ValidRatio k.val m.val := hv.mp ‹_›
    have : k.val + m.val ≤ U64.max := by unfold ValidRatio at hvr; scalar_tac
    step as ⟨ n, hn ⟩
    step as ⟨ c, hc ⟩
    rw [hn] at hc
    split
    · step*
    · simp; scalar_tac
  · have : ¬ ValidRatio k.val m.val := fun h => ‹¬v = true› (hv.mpr h)
    simp only [this, if_false]; simp

/-- Property 1 at the code level, counting form: pieces with distinct numbers below `n`, on
distinct places; losing a set of places `failed` loses at most `|failed|` pieces. -/
theorem survSet_card_ge (holders : List durable.Holder) (n : Nat) (failed : List U64)
    (hpieces : (holders.map (·.piece)).Nodup) (hlt : ∀ h ∈ holders, h.piece.val < n)
    (hplaces : (holders.map (·.place)).Nodup) :
    holders.length - failed.toFinset.card ≤ (survSet holders n failed).card := by
  set A := holders.filter (fun h => decide (h.place ∈ failed))
  set B := holders.filter (fun h => !decide (h.place ∈ failed))
  have hAB : A.length + B.length = holders.length := by
    have := List.length_eq_length_filter_add (l := holders) (fun h => decide (h.place ∈ failed))
    simp [A, B] at this ⊢; omega
  have hA : A.length ≤ failed.toFinset.card := by
    have hnd : (A.map (·.place)).Nodup := ((List.filter_sublist (l := holders)).map _).nodup hplaces
    rw [← List.length_map (f := (·.place)), ← List.toFinset_card_of_nodup hnd]
    apply Finset.card_le_card
    intro x hx
    simp only [List.mem_toFinset, A, List.mem_map, List.mem_filter, decide_eq_true_eq] at hx
    obtain ⟨h, ⟨_, hin⟩, hx⟩ := hx
    rw [← hx]; simpa using hin
  have hS : survSet holders n failed = (B.map (·.piece)).toFinset := by
    unfold survSet; congr 2
    apply List.filter_congr
    intro h hh; simp [hlt h hh]
  have hB : (B.map (·.piece)).Nodup := ((List.filter_sublist (l := holders)).map _).nodup hpieces
  rw [hS, List.toFinset_card_of_nodup hB, List.length_map]
  omega

/-- Property 1 for the extracted check: a valid `k + m` stripe whose pieces `0..k+m` sit one per
holder on distinct places stays rebuildable after losing any `m` places. -/
theorem durable.rebuildable_of_distinct (holders : Slice durable.Holder) (k m : U64)
    (failed : Slice U64) (hvalid : ValidRatio k.val m.val)
    (hlen : holders.length = k.val + m.val)
    (hpieces : (holders.val.map (·.piece)).Nodup)
    (hlt : ∀ h ∈ holders.val, h.piece.val < k.val + m.val)
    (hplaces : (holders.val.map (·.place)).Nodup)
    (hfailed : failed.val.toFinset.card ≤ m.val) :
    durable.rebuildable holders k m failed ⦃ b => b = true ⦄ := by
  have := durable.rebuildable_spec holders k m failed
  apply WP.spec_mono this
  intro b hb
  apply hb.mpr
  refine ⟨hvalid, ?_⟩
  have := survSet_card_ge holders.val (k.val + m.val) failed.val hpieces hlt hplaces
  simp only [Slice.length] at hlen
  omega

end StorageCore
