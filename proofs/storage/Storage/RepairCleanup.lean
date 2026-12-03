import Storage.Basic

/-!
Repair and the removal of stale copies, with the copies boxes physically hold.

"Pieces a returning box still holds that were rebuilt elsewhere are removed." A piece can be
rebuilt away from a silent box and later rebuilt back onto that same box (it returned, and the
box holding the rebuilt copy fell silent). If the removal acts on a remembered "stale" record
without looking at the current sibling list, it deletes the live copy: the ABA problem.

* `checked_cleanup_keeps_live` / `step_preserves_live`: removal that first checks the current
  sibling list does not point at the copy never lowers the live count (property 2 holds).
* `unchecked_cleanup_loses_piece`: removal by remembered record alone takes a 1+1 stripe from
  two live pieces to one with no box failing (README.md, finding 3).
-/

open Finset

namespace Storage.RepairCleanup

abbrev BoxId := ℕ

structure State (n : ℕ) where
  loc : Fin n → BoxId
  up : BoxId → Bool
  /-- Copies on disk: `(b, i)` means box `b` holds a copy of piece `i`. -/
  holds : Finset (BoxId × Fin n)
  /-- Copies recorded as stale when their piece was rebuilt elsewhere. -/
  stale : List (BoxId × Fin n)

variable {n : ℕ}

def live (s : State n) (i : Fin n) : Prop := s.up (s.loc i) = true ∧ (s.loc i, i) ∈ s.holds

instance (s : State n) (i : Fin n) : Decidable (live s i) := by unfold live; infer_instance

def liveCount (s : State n) : ℕ := (univ.filter (live s)).card

inductive Step (k : ℕ) (checked : Bool) : State n → State n → Prop
  | fail (s : State n) (b : BoxId) : Step k checked s { s with up := Function.update s.up b false }
  | recover (s : State n) (b : BoxId) :
      Step k checked s { s with up := Function.update s.up b true }
  | commit (s : State n) (i : Fin n) (t : BoxId) :
      ¬ live s i → k ≤ liveCount s → s.up t = true → t ∉ Set.range s.loc →
      Step k checked s { s with loc := Function.update s.loc i t,
                                holds := insert (t, i) s.holds,
                                stale := (s.loc i, i) :: s.stale }
  /-- Remove a stale copy. When `checked`, only if the sibling list does not point at it now. -/
  | cleanup (s : State n) (x : BoxId × Fin n) :
      x ∈ s.stale → (checked = true → s.loc x.2 ≠ x.1) →
      Step k checked s { s with holds := s.holds.erase x, stale := s.stale.erase x }

theorem liveCount_mono (s s' : State n) (h : ∀ i, live s i → live s' i) :
    liveCount s ≤ liveCount s' := by
  apply card_le_card
  intro i hi
  simp only [mem_filter, mem_univ, true_and] at hi ⊢
  exact h i hi

/-- With the check, cleanup removes no live copy. -/
theorem checked_cleanup_keeps_live (s : State n) (x : BoxId × Fin n)
    (hx : s.loc x.2 ≠ x.1) (i : Fin n) (hi : live s i) :
    live { s with holds := s.holds.erase x, stale := s.stale.erase x } i := by
  refine ⟨hi.1, Finset.mem_erase.mpr ⟨fun h => ?_, hi.2⟩⟩
  rw [← h] at hx; exact hx rfl

/-- Property 2 with physical copies and checked cleanup: no step but a failure lowers the
live count. -/
theorem step_preserves_live {k : ℕ} {s s' : State n} (hs : Step k true s s')
    (hnf : ∀ b, s' ≠ { s with up := Function.update s.up b false }) :
    ∀ i, live s i → live s' i := by
  intro i hi
  cases hs with
  | fail b => exact absurd rfl (hnf b)
  | recover b =>
      refine ⟨?_, hi.2⟩
      simp only
      by_cases hb : s.loc i = b
      · rw [hb]; simp
      · rw [Function.update_of_ne hb]; exact hi.1
  | commit j t hj _ hup hfree =>
      by_cases hij : i = j
      · subst hij; exact absurd hi hj
      · refine ⟨?_, ?_⟩
        · simp only [Function.update_of_ne hij]; exact hi.1
        · simp only [Function.update_of_ne hij]; exact Finset.mem_insert_of_mem hi.2
  | cleanup x _ hchk => exact checked_cleanup_keeps_live s x (hchk rfl) i hi

/-- With checked removal, the live count never drops except by a box failing, including after a
piece was rebuilt back onto a box that holds a stale record for it. -/
theorem checked_step_liveCount_mono {k : ℕ} {s s' : State n} (hs : Step k true s s')
    (hnf : ∀ b, s' ≠ { s with up := Function.update s.up b false }) :
    liveCount s ≤ liveCount s' :=
  liveCount_mono s s' (step_preserves_live hs hnf)

/-! ### Without the check -/

def s0 : State 2 :=
  { loc := ![1, 3], up := (fun b => b == 1 || b == 2 || b == 3), holds := {(1, 0), (3, 1)},
    stale := [] }

/-- Box 1 falls silent; piece 0 is rebuilt on box 2; box 1 returns; box 2 falls silent; piece
0 is rebuilt back on box 1; the remembered stale record `(1, 0)` is then removed without a
check, deleting the live copy. Two live pieces before, one after, and the last step was not a
failure. -/
theorem unchecked_cleanup_loses_piece :
    ∃ s₁ s₂ : State 2, Step 1 false s₁ s₂ ∧ liveCount s₂ < liveCount s₁ ∧ liveCount s₁ = 2 := by
  let a : State 2 := { s0 with up := Function.update s0.up 1 false }
  let b : State 2 := { a with loc := Function.update a.loc 0 2, holds := insert (2, 0) a.holds,
                              stale := (a.loc 0, 0) :: a.stale }
  let c : State 2 := { b with up := Function.update b.up 1 true }
  let d : State 2 := { c with up := Function.update c.up 2 false }
  let e : State 2 := { d with loc := Function.update d.loc 0 1, holds := insert (1, 0) d.holds,
                              stale := (d.loc 0, 0) :: d.stale }
  let f : State 2 := { e with holds := e.holds.erase (1, 0), stale := e.stale.erase (1, 0) }
  refine ⟨e, f, Step.cleanup e (1, 0) (by decide) (by simp), by decide, by decide⟩

/-- And `e` is reached from `s0` by steps of the system (with or without the check). -/
theorem unchecked_run_reachable (checked : Bool) :
    let a : State 2 := { s0 with up := Function.update s0.up 1 false }
    let b : State 2 := { a with loc := Function.update a.loc 0 2, holds := insert (2, 0) a.holds,
                                stale := (a.loc 0, 0) :: a.stale }
    let c : State 2 := { b with up := Function.update b.up 1 true }
    let d : State 2 := { c with up := Function.update c.up 2 false }
    let e : State 2 := { d with loc := Function.update d.loc 0 1, holds := insert (1, 0) d.holds,
                                stale := (d.loc 0, 0) :: d.stale }
    Step 1 checked s0 a ∧ Step 1 checked a b ∧ Step 1 checked b c ∧ Step 1 checked c d ∧
      Step 1 checked d e := by
  intro a b c d e
  refine ⟨Step.fail _ _, Step.commit _ _ _ (by decide) (by decide) (by decide) ?_,
    Step.recover _ _, Step.fail _ _, Step.commit _ _ _ (by decide) (by decide) (by decide) ?_⟩
  · rintro ⟨j, hj⟩; fin_cases j <;> simp_all [a, s0]
  · rintro ⟨j, hj⟩; fin_cases j <;> simp_all [d, c, b, a, s0]

end Storage.RepairCleanup
