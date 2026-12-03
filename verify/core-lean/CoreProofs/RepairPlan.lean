import CoreProofs.Sort
import CoreProofs.Repair
import CoreProofs.MergeL
import CoreProofs.Place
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

@[step]
theorem repair.piece_alive_loop_spec (reports : Slice repair.Report) (piece : U64) (i : Usize)
    (hi : i.val ≤ reports.length) : repair.piece_alive_loop reports piece i ⦃ _ => True ⦄ := by
  unfold repair.piece_alive_loop
  step*
termination_by reports.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem repair.piece_alive_spec (reports : Slice repair.Report) (piece : U64) :
    repair.piece_alive reports piece ⦃ _ => True ⦄ := by
  unfold repair.piece_alive; step*

@[step]
theorem repair.piece_silence_loop_spec (reports : Slice repair.Report) (piece s : U64) (i : Usize)
    (hi : i.val ≤ reports.length) : repair.piece_silence_loop reports piece s i ⦃ _ => True ⦄ := by
  unfold repair.piece_silence_loop
  simp only []
  split
  · step as ⟨ r, hr ⟩
    have h : (if r.holder.piece = piece then (if r.silent_for < s then ok r.silent_for else ok s)
        else ok s) ⦃ _ => True ⦄ := by split <;> (try split) <;> simp
    step with h as ⟨ s1 ⟩
    step*
  · simp
termination_by reports.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem repair.piece_silence_spec (reports : Slice repair.Report) (piece : U64) :
    repair.piece_silence reports piece ⦃ _ => True ⦄ := by
  unfold repair.piece_silence; step*

@[step]
theorem repair.max_gen_loop_spec (reports : Slice repair.Report) (g : U64) (i : Usize)
    (hi : i.val ≤ reports.length) : repair.max_gen_loop reports g i ⦃ _ => True ⦄ := by
  unfold repair.max_gen_loop
  simp only []
  split
  · step as ⟨ r, hr ⟩
    have h : (if r.holder.gen > g then ok r.holder.gen else ok g) ⦃ _ => True ⦄ := by
      split <;> simp
    step with h as ⟨ g1 ⟩
    step*
  · simp
termination_by reports.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem repair.max_gen_spec (reports : Slice repair.Report) :
    repair.max_gen reports ⦃ _ => True ⦄ := by
  unfold repair.max_gen; step*

@[step]
theorem repair.threshold_spec (s : U64) : repair.threshold s ⦃ _ => True ⦄ := by
  unfold repair.threshold; split <;> simp

@[step]
theorem repair.kept_copy_loop_spec (reports : Slice repair.Report) (piece : U64)
    (best : Option durable.Holder) (i : Usize) (hi : i.val ≤ reports.length) :
    repair.kept_copy_loop reports piece best i ⦃ _ => True ⦄ := by
  unfold repair.kept_copy_loop
  simp only []
  split
  · step as ⟨ r, hr ⟩
    have h : (if r.alive = true then
          (if r.holder.piece = piece then do
            let (i2, i3, i4) ←
              (match best with
              | none => ok (r.holder.piece, r.holder.place, r.holder.gen)
              | some b =>
                if r.holder.gen > b.gen then ok (r.holder.piece, r.holder.place, r.holder.gen)
                else if r.holder.gen = b.gen then
                  (if r.holder.place > b.place then ok (r.holder.piece, r.holder.place, r.holder.gen)
                   else ok (b.piece, b.place, b.gen))
                else ok (b.piece, b.place, b.gen) : Result (U64 × U64 × U64))
            ok (some ({ piece := i2, place := i3, gen := i4 } : durable.Holder))
          else ok best)
        else ok best) ⦃ _ => True ⦄ := by
      split
      · split
        · cases best with
          | none => simp
          | some b =>
            simp only []
            split
            · simp
            · split
              · split <;> simp
              · simp
        · simp
      · simp
    step with h as ⟨ b1 ⟩
    step*
  · simp
termination_by reports.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem repair.kept_copy_spec (reports : Slice repair.Report) (piece : U64) :
    repair.kept_copy reports piece ⦃ _ => True ⦄ := by
  unfold repair.kept_copy; step*

@[step]
theorem repair.contains_holder_loop_spec (list : Slice durable.Holder) (h : durable.Holder)
    (i : Usize) (hi : i.val ≤ list.length) :
    repair.contains_holder_loop list h i ⦃ _ => True ⦄ := by
  unfold repair.contains_holder_loop
  step*
termination_by list.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem repair.contains_holder_spec (list : Slice durable.Holder) (h : durable.Holder) :
    repair.contains_holder list h ⦃ _ => True ⦄ := by
  unfold repair.contains_holder; step*

@[step]
theorem repair.plan_loop3_spec (reports : Slice repair.Report) (n : U64)
    (remove : alloc.vec.Vec durable.Holder) (j : Usize)
    (hj : j.val ≤ reports.length) (hl : remove.length ≤ j.val) :
    repair.plan_loop3 reports n remove j ⦃ _ => True ⦄ := by
  unfold repair.plan_loop3
  simp only []
  split
  · step as ⟨ r, hr ⟩
    have hp : remove.length < Usize.max := by scalar_tac
    have h : (if r.alive = true then
          (if r.holder.piece < n then do
            let o ← repair.kept_copy reports r.holder.piece
            match o with
            | none => ok remove
            | some kept =>
              if kept.place != r.holder.place then do
                let b ← repair.contains_holder (alloc.vec.Vec.deref remove) r.holder
                if b = true then ok remove else alloc.vec.Vec.push remove r.holder
              else ok remove
          else ok remove)
        else ok remove) ⦃ r1 => r1.length ≤ remove.length + 1 ⦄ := by
      split
      · split
        · step as ⟨ o ⟩
          split
          · simp
          · split
            · step as ⟨ b ⟩
              split
              · simp
              · step*
                simp [alloc.vec.Vec.length, *]
            · simp
        · simp
      · simp
    step with h as ⟨ r1, hr1 ⟩
    step as ⟨ j1, hj1 ⟩
    step

  · simp
termination_by reports.length - j.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem repair.plan_loop0_spec (reports : Slice repair.Report) (n surviving : U64)
    (missing : alloc.vec.Vec U64) (p : U64) (hn : n.val ≤ 510) (hp : p.val ≤ n.val)
    (hc : surviving.val + missing.length = p.val) (hnd : missing.val.Nodup)
    (hlt : ∀ x ∈ missing.val, x.val < p.val) :
    repair.plan_loop0 reports n surviving missing p ⦃ s ms =>
      s.val + ms.length = n.val ∧ ms.val.Nodup ∧ ∀ x ∈ ms.val, x.val < n.val ⦄ := by
  unfold repair.plan_loop0
  split
  · step as ⟨ b ⟩
    have hmax : missing.length < Usize.max := by have := Usize.bounds_eq; scalar_tac
    split
    · step as ⟨ s2, hs2 ⟩
      step as ⟨ p1, hp1 ⟩
      step
      all_goals first | exact ⟨‹_›, ‹_›, ‹_›⟩ | scalar_tac | (intro x hx; have := hlt x hx; scalar_tac)
    · step as ⟨ m2, hm2 ⟩
      step as ⟨ p1, hp1 ⟩
      step
      · simp [alloc.vec.Vec.length, hm2] at *; scalar_tac
      · rw [hm2, ← List.concat_eq_append]
        exact hnd.concat (fun h => by have := hlt p h; omega)
      · intro x hx; rw [hm2] at hx; simp at hx
        rcases hx with hx | rfl
        · have := hlt x hx; scalar_tac
        · scalar_tac
      · exact ⟨‹_›, ‹_›, ‹_›⟩
  · have : p.val = n.val := by scalar_tac
    simp only [WP.spec_ok]
    refine ⟨by omega, hnd, fun x hx => by have := hlt x hx; omega⟩
termination_by n.val - p.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem repair.plan_loop1_spec (reserved : Slice U64) (existing : alloc.vec.Vec U64) (r : Usize)
    (hr : r.val ≤ reserved.length) (hcap : existing.length + (reserved.length - r.val) ≤ Usize.max) :
    repair.plan_loop1 reserved existing r ⦃ e =>
      e.length = existing.length + (reserved.length - r.val) ⦄ := by
  unfold repair.plan_loop1
  simp only []
  split
  · step as ⟨ x ⟩
    step as ⟨ e1, he1 ⟩
    step as ⟨ r1, hr1 ⟩
    step as ⟨ e, he ⟩
    · simp [alloc.vec.Vec.length, he1] at *; scalar_tac
    · simp [alloc.vec.Vec.length, he1] at *; scalar_tac
  · rw [WP.spec_ok]; scalar_tac
termination_by reserved.length - r.val
decreasing_by all_goals scalar_decr_tac

/-- The repairer rule as a predicate: `b` is the live holder at `piece mod |alive|`. -/
def IsRepairer (alive : List U64) (piece b : U64) : Prop :=
  ∃ h : 0 < alive.length, b = alive[piece.val % alive.length]'(Nat.mod_lt _ h)

/-- The plan loop's invariant: every missing piece seen so far is either in exactly one task or
waiting, and every task's repairer is the fixed rule's choice. -/
def PlanInv (alive missing : List U64) (i : ℕ) (tasks : List repair.Task) (waiting : List U64) :
    Prop :=
  (tasks.map (·.piece) ++ waiting).Perm (missing.take i) ∧
  ∀ t ∈ tasks, IsRepairer alive t.piece t.repairer

@[step]
theorem repair.plan_loop2_spec (reports : Slice repair.Report) (places : Slice place.Place)
    (piece_size : U64) (alive missing : alloc.vec.Vec U64) (stuck : Bool) (wait gen : U64)
    (tasks : alloc.vec.Vec repair.Task) (waiting : alloc.vec.Vec U64) (no_room : U64)
    (existing : alloc.vec.Vec U64) (i : Usize) (hi : i.val ≤ missing.length)
    (hcap : existing.length + (missing.length - i.val) + 1 ≤ Usize.max)
    (hcnt : tasks.length + waiting.length = i.val) (hnr : no_room.val ≤ i.val)
    (hmiss : missing.length ≤ 510)
    (hinv : PlanInv alive.val missing.val i.val tasks.val waiting.val) :
    repair.plan_loop2 reports places piece_size alive missing stuck wait gen tasks waiting
      no_room existing i ⦃ t w _ => PlanInv alive.val missing.val missing.length t.val w.val ⦄ := by
  unfold repair.plan_loop2
  simp only []
  split
  · have hil : i.val < missing.val.length := by scalar_tac
    step as ⟨ piece, hpiece ⟩
    have htake : missing.val.take (i.val + 1) = missing.val.take i.val ++ [piece] := by
      rw [hpiece]; exact List.take_succ_eq_append_getElem hil
    step as ⟨ by_, hby ⟩
    simp only [Vec.deref_val] at hby
    have hwait : waiting.length < Usize.max := by have := Usize.bounds_eq; scalar_tac
    have htask : tasks.length < Usize.max := by have := Usize.bounds_eq; scalar_tac
    -- the piece waits
    have hW : ∀ (w2 : alloc.vec.Vec U64), w2.val = waiting.val ++ [piece] → ∀ nr e,
        nr.val ≤ i.val + 1 → e.length ≤ existing.length →
        (do
          let i2 ← i + 1#usize
          repair.plan_loop2 reports places piece_size alive missing stuck wait gen tasks w2 nr e i2)
        ⦃ t w _ => PlanInv alive.val missing.val missing.length t.val w.val ⦄ := by
      intro w2 hw2 nr e hnr' he
      have hinv' : PlanInv alive.val missing.val (i.val + 1) tasks.val w2.val := by
        unfold PlanInv; rw [htake]; refine ⟨?_, hinv.2⟩
        rw [hw2, ← List.append_assoc]; exact hinv.1.append_right _
      have hcnt' : tasks.length + w2.length = i.val + 1 := by
        simp only [alloc.vec.Vec.length, hw2, List.length_append, List.length_singleton] at *; omega
      step as ⟨ i2, hi2 ⟩
      rw [← hi2] at hinv' hcnt' hnr'
      step
      all_goals first | exact hinv' | exact hcnt' | exact hnr' | exact ‹_› | scalar_tac
    have hT : ∀ (b : U64), IsRepairer alive.val piece b → ∀ (tgt : U64)
        (t2 : alloc.vec.Vec repair.Task),
        t2.val = tasks.val ++ [{ piece := piece, repairer := b, target := tgt, gen := gen }] →
        ∀ (e2 : alloc.vec.Vec U64), e2.length ≤ existing.length + 1 →
        (do
          let i2 ← i + 1#usize
          repair.plan_loop2 reports places piece_size alive missing stuck wait gen t2 waiting
            no_room e2 i2)
        ⦃ t w _ => PlanInv alive.val missing.val missing.length t.val w.val ⦄ := by
      intro b hb tgt t2 ht2 e2 he2
      have hinv' : PlanInv alive.val missing.val (i.val + 1) t2.val waiting.val := by
        unfold PlanInv; rw [htake]; refine ⟨?_, ?_⟩
        · rw [ht2]; simp only [List.map_append, List.map_cons, List.map_nil]
          have := hinv.1.append_right [piece]
          refine List.Perm.trans ?_ this
          rw [List.append_assoc, List.append_assoc]
          exact List.Perm.append_left _ List.perm_append_comm
        · intro t ht; rw [ht2] at ht
          rcases List.mem_append.mp ht with ht | ht
          · exact hinv.2 t ht
          · simp at ht; subst ht; exact hb
      have hcnt' : t2.length + waiting.length = i.val + 1 := by
        simp only [alloc.vec.Vec.length, ht2, List.length_append, List.length_singleton] at *; omega
      have hnr' : no_room.val ≤ i.val + 1 := by omega
      step as ⟨ i2, hi2 ⟩
      rw [← hi2] at hinv' hcnt' hnr'
      step
      all_goals first | exact hinv' | exact hcnt' | exact hnr' | exact ‹_› | scalar_tac
    have hpw : ∀ nr : U64, nr.val ≤ i.val + 1 →
        (do
          let (a, b, c, d) ← (do
            let waiting2 ← alloc.vec.Vec.push waiting piece
            (ok (tasks, waiting2, nr, existing) :
              Result (alloc.vec.Vec repair.Task × alloc.vec.Vec U64 × U64 × alloc.vec.Vec U64)))
          let i2 ← i + 1#usize
          repair.plan_loop2 reports places piece_size alive missing stuck wait gen a b c d i2)
        ⦃ t w _ => PlanInv alive.val missing.val missing.length t.val w.val ⦄ := by
      intro nr hnr'
      step as ⟨ w2, hw2 ⟩
      exact hW w2 hw2 nr existing hnr' le_rfl
    cases by_ with
    | none =>
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      split
      · exact hpw no_room (by omega)
      · simp only [↓reduceIte]
        exact hpw no_room (by omega)
    | some b =>
      have hb : IsRepairer alive.val piece b := by
        obtain ⟨h, hbv⟩ := hby
        simp only [Vec.deref_val, Slice.length] at h hbv
        exact ⟨by omega, hbv⟩
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      split
      · exact hpw no_room (by omega)
      · simp only [Bool.false_eq_true, ↓reduceIte]
        step as ⟨ sil ⟩
        split
        · exact hpw no_room (by omega)
        · step with place.choose_spec places (alloc.vec.Vec.deref existing) 1#u64 piece_size
            (by simp [Slice.length]; scalar_tac) as ⟨ o ⟩
          cases o with
          | none =>
            simp only []
            step as ⟨ w2, hw2 ⟩
            step as ⟨ nr2, hnr2 ⟩
            exact hW w2 hw2 nr2 existing (by scalar_tac) le_rfl
          | some target =>
            simp only []
            step as ⟨ be, hbe ⟩
            split
            · step as ⟨ w2, hw2 ⟩
              step as ⟨ nr2, hnr2 ⟩
              exact hW w2 hw2 nr2 existing (by scalar_tac) le_rfl
            · rename_i hbf
              have hne : 0 < target.length := by
                by_contra h; apply hbf; simp_all
              step as ⟨ t0, ht0 ⟩
              step as ⟨ t2, ht2 ⟩
              step as ⟨ e2, he2 ⟩
              exact hT b hb t0 t2 ht2 e2 (by simp [alloc.vec.Vec.length, he2])
  · have : i.val = missing.length := by scalar_tac
    rw [WP.spec_ok]; simp only [← this]; exact hinv
termination_by missing.length - i.val
decreasing_by all_goals scalar_decr_tac

theorem aliveSet_card_le (reports : List repair.Report) (n : ℕ) :
    (aliveSet reports n).card ≤ reports.length := by
  unfold aliveSet
  exact (List.toFinset_card_le _).trans (by simp; exact List.length_filter_le _ _)

theorem SortedBy.nodup_val {l : List U64} (h : SortedBy (fun x : U64 => x.val) l) : l.Nodup := by
  unfold SortedBy at h
  exact h.imp (fun hlt heq => by subst heq; exact lt_irrefl _ hlt)

/-- Property 3 at the code level: the extracted `plan` gives each missing piece exactly one
fate (one task or waiting, never two tasks), and every task's repairer is the fixed rule's
choice from `alive`, the sorted live places, which is the same on every box that has the same
live places in its reports (`repair.alive_places_agree`). -/
theorem repair.plan_one_repairer (k m : U64) (reports : Slice repair.Report)
    (places : Slice place.Place) (piece_size : U64) (reserved : Slice U64)
    (hcap : reports.length + reserved.length + 1024 ≤ Usize.max) :
    repair.plan k m reports places piece_size reserved ⦃ r => ∀ p, r = some p →
      ∃ alive : List U64, SortedBy (fun x : U64 => x.val) alive ∧
        alive.toFinset = aliveSet reports.val (k.val + m.val) ∧
        (p.tasks.val.map (·.piece)).Nodup ∧
        ∀ t ∈ p.tasks.val, t.piece.val < k.val + m.val ∧ t.piece ∉ p.waiting.val ∧
          IsRepairer alive t.piece t.repairer ⦄ := by
  unfold repair.plan
  step as ⟨ b, hb ⟩
  split
  · have hv : ValidRatio k.val m.val := hb.mp ‹_›
    unfold ValidRatio at hv
    step as ⟨ n, hn ⟩
    step as ⟨ av, hsorted, hset ⟩
    have halen : av.length ≤ reports.length := by
      have := List.toFinset_card_of_nodup hsorted.nodup_val
      rw [hset] at this
      simp only [alloc.vec.Vec.length]; rw [← this]
      exact aliveSet_card_le _ _
    step as ⟨ surviving, missing, hsm, hmnd, hmlt ⟩
    · simp
    · simp
    have hsp : (if surviving < k then ok 0#u64 else surviving - k) ⦃ _ => True ⦄ := by
      split
      · simp
      · step*
    step with hsp as ⟨ spare ⟩
    step as ⟨ wait ⟩
    step as ⟨ top ⟩
    have hg : (if top = core.num.U64.MAX then ok top else top + 1#u64) ⦃ _ => True ⦄ := by
      split
      · simp
      · step*
        have : top.val ≠ U64.max := by
          intro h; apply ‹¬top = core.num.U64.MAX›; apply UScalar.eq_of_val_eq; simp [h]; simp [U64.max, U64.rMax, U64.numBits]
        scalar_tac
    step with hg as ⟨ gen ⟩
    have hcl : alloc.vec.CloneVec.clone core.clone.CloneU64 av ⦃ e => e = av ⦄ := by
      unfold alloc.vec.CloneVec.clone
      apply WP.spec_bind (Slice.clone_spec (fun x _ => rfl))
      intro s hs; simp [← hs]
    step with hcl as ⟨ ex, hex ⟩
    subst ex
    step as ⟨ ex1, hex1 ⟩
    step as ⟨ tasks, waiting, no_room, hpl ⟩
    all_goals try (simp only [alloc.vec.Vec.length, Slice.length] at *; omega)
    all_goals try simp [PlanInv]
    step as ⟨ remove ⟩
    intro p hp
    simp only [Option.some.injEq] at hp
    subst hp
    obtain ⟨hperm, hrep⟩ := hpl
    simp only [List.take_length] at hperm
    have hnd : (tasks.val.map (·.piece) ++ waiting.val).Nodup := hperm.nodup_iff.mpr hmnd
    refine ⟨av.val, hsorted, by rw [hset, hn], (List.nodup_append.mp hnd).1, fun t ht => ?_⟩
    have htm : t.piece ∈ tasks.val.map (·.piece) := List.mem_map_of_mem ht
    refine ⟨?_, ?_, hrep t ht⟩
    · have := hmlt t.piece (hperm.subset (List.mem_append_left _ htm)); rw [hn] at this; exact this
    · intro hw
      exact (List.nodup_append.mp hnd).2.2 _ htm _ hw rfl
  · simp

end StorageCore
