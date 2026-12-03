import CoreProofs.Sort
import CoreProofs.Repair
import CoreProofs.MergeL
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

/-- Places of the live holders of pieces below `n`, as a set. -/
def aliveSet (reports : List repair.Report) (n : ℕ) : Finset U64 :=
  ((reports.filter (fun r => r.alive && decide (r.holder.piece.val < n))).map
    (fun r => r.holder.place)).toFinset

theorem aliveSet_append (a b : List repair.Report) (n : ℕ) :
    aliveSet (a ++ b) n = aliveSet a n ∪ aliveSet b n := by
  simp [aliveSet, List.filter_append, List.toFinset_append]

@[step]
theorem repair.alive_places_loop_spec (reports : Slice repair.Report) (n : U64)
    (out : alloc.vec.Vec U64) (i : Usize)
    (hi : i.val ≤ reports.length) (hlen : out.length ≤ i.val) (hnd : out.val.Nodup)
    (hset : out.val.toFinset = aliveSet (reports.val.take i.val) n.val) :
    repair.alive_places_loop reports n out i ⦃ r =>
      r.val.Nodup ∧ r.val.toFinset = aliveSet reports.val n.val ⦄ := by
  unfold repair.alive_places_loop
  simp only []
  split
  · step as ⟨ rp, hrp ⟩
    have htake : reports.val.take (i.val + 1) = reports.val.take i.val ++ [rp] := by
      rw [hrp]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hs1 : aliveSet (reports.val.take (i.val + 1)) n.val =
        aliveSet (reports.val.take i.val) n.val ∪
          (if rp.alive = true ∧ rp.holder.piece.val < n.val then {rp.holder.place} else ∅) := by
      rw [htake, aliveSet_append]; congr 1
      by_cases c1 : rp.alive = true <;> by_cases c2 : rp.holder.piece.val < n.val <;>
        simp [aliveSet, c1, c2]
    have hpush : out.length < Usize.max := by scalar_tac
    have hskip : ∀ (hno : ¬ (rp.alive = true ∧ rp.holder.piece.val < n.val) ∨
          rp.holder.place ∈ out.val),
        (do
          let i2 ← i + 1#usize
          repair.alive_places_loop reports n out i2) ⦃ r =>
          r.val.Nodup ∧ r.val.toFinset = aliveSet reports.val n.val ⦄ := by
      intro hno
      step as ⟨ i2, hi2 ⟩
      step
      · rw [hi2, hs1]
        rcases hno with h | h
        · rw [if_neg h, Finset.union_empty, hset]
        · split
          · rw [← hset]; ext z; simp only [Finset.mem_union, Finset.mem_singleton, List.mem_toFinset]
            constructor
            · intro hz; exact Or.inl hz
            · rintro (hz | rfl) <;> assumption
          · rw [Finset.union_empty, hset]
      · exact ⟨‹_›, ‹_›⟩
    split
    · rename_i hal
      split
      · rename_i hpn
        have hpn' : rp.holder.piece.val < n.val := by scalar_tac
        step as ⟨ b, hb ⟩
        simp only [Vec.deref_val] at hb
        split
        · rename_i hbt
          simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
          exact hskip (Or.inr (hb.mp hbt))
        · rename_i hbf
          have hnin : rp.holder.place ∉ out.val := fun h => hbf (hb.mpr h)
          step as ⟨ out1, hout1 ⟩
          step as ⟨ i2, hi2 ⟩
          step
          · simp [alloc.vec.Vec.length, hout1]; scalar_tac
          · rw [hout1, ← List.concat_eq_append]; exact hnd.concat hnin
          · rw [hi2, hs1, if_pos ⟨hal, hpn'⟩, hout1, ← hset]
            ext z; simp [or_comm]
          · exact ⟨‹_›, ‹_›⟩
      · rename_i hpn
        have : ¬ rp.holder.piece.val < n.val := by scalar_tac
        simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
        exact hskip (Or.inl (fun h => this h.2))
    · rename_i hal
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      exact hskip (Or.inl (fun h => hal h.1))
  · have : reports.val.take i.val = reports.val := by simp; scalar_tac
    rw [WP.spec_ok]; simp_all
termination_by reports.length - i.val
decreasing_by all_goals scalar_decr_tac

theorem strict_of_asc_nodup {l : List U64} (ha : Asc l) (hn : l.Nodup) :
    SortedBy (fun x : U64 => x.val) l := by
  unfold SortedBy Asc at *
  induction l with
  | nil => simp
  | cons a l ih =>
    rw [List.pairwise_cons] at ha ⊢
    rw [List.nodup_cons] at hn
    refine ⟨fun b hb => ?_, ih ha.2 hn.2⟩
    have hle := ha.1 b hb
    have hne : a ≠ b := fun h => hn.1 (h ▸ hb)
    have : a.val ≠ b.val := fun h => hne (UScalar.eq_of_val_eq h)
    show a.val < b.val
    omega

/-- `alive_places` is the set of live places, strictly ascending. -/
@[step]
theorem repair.alive_places_spec (reports : Slice repair.Report) (n : U64) :
    repair.alive_places reports n ⦃ r =>
      SortedBy (fun x : U64 => x.val) r.val ∧ r.val.toFinset = aliveSet reports.val n.val ⦄ := by
  unfold repair.alive_places
  step as ⟨ out, hnd, hset ⟩
  · simp
  · simp [aliveSet]
  simp only [lift, alloc.vec.Vec.deref_mut]
  step as ⟨ s1, hasc, hperm ⟩
  have hv : (alloc.vec.Vec.mk s1).val = s1.val := rfl
  rw [hv]
  have hperm' : s1.val.Perm out.val := hperm
  exact ⟨strict_of_asc_nodup hasc (hperm'.nodup_iff.mpr hnd),
    by rw [← hset]; exact List.toFinset_eq_of_perm _ _ hperm'⟩

/-- Order independence: two boxes whose reports name the same live places (in any order, with
any repeats) compute the same `alive` list, hence the same repairer for every piece. -/
theorem repair.alive_places_agree (r1 r2 : Slice repair.Report) (n : U64)
    (h : aliveSet r1.val n.val = aliveSet r2.val n.val) :
    repair.alive_places r1 n ⦃ a1 => repair.alive_places r2 n ⦃ a2 => a1 = a2 ⦄ ⦄ := by
  apply WP.spec_mono (repair.alive_places_spec r1 n); intro a1 ⟨h1, h1s⟩
  apply WP.spec_mono (repair.alive_places_spec r2 n); intro a2 ⟨h2, h2s⟩
  apply alloc.vec.Vec.ext
  apply sortedBy_ext _ _ h1 h2
  intro z
  rw [← List.mem_toFinset, ← List.mem_toFinset, h1s, h2s, h]

end StorageCore
