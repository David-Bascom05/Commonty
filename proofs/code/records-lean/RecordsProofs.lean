import RecordsCode.Funs
import Records.Cleanup

open Aeneas Aeneas.Std Result

set_option linter.unusedSimpArgs false
set_option linter.unusedTactic false

/-! The rules of `core/records/rules`, as Aeneas extracted them, against what
docs/design/records.md says and against the clean-up model
(`proofs/model/Records/Cleanup`). Folding, sealing and signatures are outside
these rules. -/
namespace RecordsRules

/-- What one log asks of a writer: never more than counts -/
def Saw (n : Need) : Prop := min n.need.val n.upto.val ≤ n.seen.val

@[step]
theorem least_spec (a b : U64) : least a b ⦃ r => r.val = min a.val b.val ⦄ := by
  unfold least
  split_ifs <;> simp [WP.spec_ok] <;> scalar_tac

theorem add_val (x y : U64) :
    (core.num.U64.saturating_add x y).val = min U64.max (x.val + y.val) := by
  simp only [core.num.U64.saturating_add, UScalar.saturating_add, UScalar.val]
  simp [BitVec.toNat_ofNat]
  have : UScalar.max UScalarTy.U64 = U64.max := by simp [U64.max, U64.numBits, UScalar.max, UScalarTy.numBits]
  have : U64.max < 2 ^ 64 := by scalar_tac
  omega

/-- A loop that stops at the first element failing `P` answers for all of them -/
theorem drop_all {α} (l : List α) (i : Nat) (h : i < l.length) (P : α → Prop) :
    (∀ x ∈ l.drop i, P x) ↔ P l[i] ∧ ∀ x ∈ l.drop (i + 1), P x := by
  rw [List.drop_eq_getElem_cons h, List.forall_mem_cons]

theorem saw_all_loop_spec (needs : Slice Need) (i : Usize) (_hi : i.val ≤ needs.val.length) :
    saw_all_loop needs i ⦃ r => r = true ↔ ∀ n ∈ needs.val.drop i.val, Saw n ⦄ := by
  unfold saw_all_loop
  simp only [Slice.len]
  split_ifs with h
  · have hl : i.val < needs.val.length := by scalar_tac
    step as ⟨n, hn⟩
    step as ⟨m, hm⟩
    split_ifs with hs
    · have no : ¬Saw n := by unfold Saw; scalar_tac
      simp only [WP.spec_ok, drop_all _ _ hl]
      simp_all
    · have yes : Saw n := by unfold Saw; scalar_tac
      step as ⟨j, hj⟩
      apply WP.spec_mono (saw_all_loop_spec needs j (by scalar_tac))
      intro r hr
      rw [hr, drop_all _ _ hl, hj]
      simp_all
  · have : needs.val.length ≤ i.val := by scalar_tac
    simp [WP.spec_ok, List.drop_eq_nil_of_le this]
termination_by needs.val.length - i.val
decreasing_by scalar_decr_tac

/-- A writer's batch passes only if it had seen all it had to of every log -/
@[step]
theorem saw_all_spec (needs : Slice Need) :
    saw_all needs ⦃ r => r = true ↔ ∀ n ∈ needs.val, Saw n ⦄ := by
  unfold saw_all
  simpa using saw_all_loop_spec needs 0#usize (by simp)

theorem removed_covered_loop_spec (removed : Slice Cut) (i : Usize) (_hi : i.val ≤ removed.val.length) :
    removed_covered_loop removed i ⦃ r =>
      r = true ↔ ∀ c ∈ removed.val.drop i.val, c.counted.val ≤ c.covered.val ⦄ := by
  unfold removed_covered_loop
  simp only [Slice.len]
  split_ifs with h
  · have hl : i.val < removed.val.length := by scalar_tac
    step as ⟨c, hc⟩
    split_ifs with hs
    · have no : ¬c.counted.val ≤ c.covered.val := by scalar_tac
      simp only [WP.spec_ok, drop_all _ _ hl]
      simp_all
    · have yes : c.counted.val ≤ c.covered.val := by scalar_tac
      step as ⟨j, hj⟩
      apply WP.spec_mono (removed_covered_loop_spec removed j (by scalar_tac))
      intro r hr
      rw [hr, drop_all _ _ hl, hj]
      simp_all
  · have : removed.val.length ≤ i.val := by scalar_tac
    simp [WP.spec_ok, List.drop_eq_nil_of_le this]
termination_by removed.val.length - i.val
decreasing_by scalar_decr_tac

theorem agreements_covered_loop_spec (opened : Slice Agreed) (i : Usize) (_hi : i.val ≤ opened.val.length) :
    agreements_covered_loop opened i ⦃ r =>
      r = true ↔ ∀ a ∈ opened.val.drop i.val, a.ack.val < a.covered.val ⦄ := by
  unfold agreements_covered_loop
  simp only [Slice.len]
  split_ifs with h
  · have hl : i.val < opened.val.length := by scalar_tac
    step as ⟨a, ha⟩
    split_ifs with hs
    · have no : ¬a.ack.val < a.covered.val := by scalar_tac
      simp only [WP.spec_ok, drop_all _ _ hl]
      simp_all
    · have yes : a.ack.val < a.covered.val := by scalar_tac
      step as ⟨j, hj⟩
      apply WP.spec_mono (agreements_covered_loop_spec opened j (by scalar_tac))
      intro r hr
      rw [hr, drop_all _ _ hl, hj]
      simp_all
  · have : opened.val.length ≤ i.val := by scalar_tac
    simp [WP.spec_ok, List.drop_eq_nil_of_le this]
termination_by opened.val.length - i.val
decreasing_by scalar_decr_tac

/-- Deleted things are forgotten only under a checkpoint that covers all that
counts of every removed log and every open writer's agreement -/
@[step]
theorem may_forget_spec (removed : Slice Cut) (opened : Slice Agreed) :
    may_forget removed opened ⦃ r => r = true ↔
      (∀ c ∈ removed.val, c.counted.val ≤ c.covered.val) ∧
      (∀ a ∈ opened.val, a.ack.val < a.covered.val) ⦄ := by
  have hr : removed_covered removed ⦃ r => r = true ↔ ∀ c ∈ removed.val, c.counted.val ≤ c.covered.val ⦄ := by
    unfold removed_covered
    simpa using removed_covered_loop_spec removed 0#usize (by simp)
  have ho : agreements_covered opened ⦃ r => r = true ↔ ∀ a ∈ opened.val, a.ack.val < a.covered.val ⦄ := by
    unfold agreements_covered
    simpa using agreements_covered_loop_spec opened 0#usize (by simp)
  unfold may_forget
  apply WP.spec_bind hr
  intro b hb
  split_ifs with h
  · apply WP.spec_mono ho
    intro r hr'
    rw [hr']
    exact ⟨fun x => ⟨hb.mp h, x⟩, fun x => x.2⟩
  · simp only [WP.spec_ok, Bool.false_eq_true, false_iff]
    intro x
    exact h (hb.mpr x.1)

/-- What the model needs to forget safely, from what the code checks: with the
slices naming every writer (`cutOf`, `coveredOf` are what the caller passes),
a `true` answer gives `uncovered_saw_settled` its two hypotheses, so every
batch still to come saw the settled frontier. -/
theorem forgetting_is_safe {W : Type*} (S : Records.Settled W) (G : Records.Frontier W) (cut : W → ℕ)
    (removed : Slice Cut) (opened : Slice Agreed)
    (hopen : ∀ w, S.isOpen w → ∃ a ∈ opened.val, a.covered.val = G w ∧ a.ack.val = S.ack w)
    (hgone : ∀ w, ¬S.isOpen w → ∃ c ∈ removed.val, c.covered.val = G w ∧ c.counted.val = cut w)
    (yes : may_forget removed opened = ok true)
    (b : Records.Batch W) (counted : S.isOpen b.1 ∨ b.2 < cut b.1) (hb : ¬Records.covers G b) :
    ∀ x, S.frontier x ≤ S.seen b x := by
  have h := may_forget_spec removed opened
  rw [yes, WP.spec_ok] at h
  obtain ⟨hr, ha⟩ := h.mp rfl
  refine Records.uncovered_saw_settled S G cut ?_ ?_ b counted hb
  · intro w ow
    obtain ⟨a, mem, covered, ack⟩ := hopen w ow
    have := ha a mem
    omega
  · intro w gone
    obtain ⟨c, mem, covered, count⟩ := hgone w gone
    have := hr c mem
    omega

/-- What one seen log adds to the greatest number a batch may carry -/
def adds (n : Need) : ℕ :=
  if n.upto.val = 0 then 0 else min n.seen.val (min (n.upto.val + 2 ^ 20) U64.max)

theorem MOST_STEP_val : MOST_STEP ⦃ r => r.val = 2 ^ 20 ⦄ := by
  unfold MOST_STEP
  step*

theorem most_num_loop_spec (seen : Slice Need) (total : U64) (i : Usize) (_hi : i.val ≤ seen.val.length) :
    most_num_loop seen total i ⦃ r =>
      r.val = min (total.val + ((seen.val.drop i.val).map adds).sum) U64.max ⦄ := by
  unfold most_num_loop
  simp only [Slice.len]
  split_ifs with h
  · have hl : i.val < seen.val.length := by scalar_tac
    have eq : ((seen.val.drop i.val).map adds).sum =
        adds (seen.val[i.val]) + ((seen.val.drop (i.val + 1)).map adds).sum := by
      rw [List.drop_eq_getElem_cons hl, List.map_cons, List.sum_cons]
    step as ⟨n, hn⟩
    have next : ∀ t : U64, t.val = min (total.val + adds n) U64.max →
        (do let i2 ← i + 1#usize; most_num_loop seen t i2) ⦃ r =>
          r.val = min (total.val + ((seen.val.drop i.val).map adds).sum) U64.max ⦄ := by
      intro t ht
      step as ⟨j, hj⟩
      apply WP.spec_mono (most_num_loop_spec seen t j (by scalar_tac))
      intro r hr
      rw [hr, eq, hj, ht]
      have : n = seen.val[i.val] := by simp_all
      subst this
      omega
    split_ifs with hz
    · step with MOST_STEP_val as ⟨step_, hs⟩
      simp [lift]
      step as ⟨m, hm⟩
      have nz : n.upto.val ≠ 0 := by scalar_tac
      have three : (core.num.U64.saturating_add n.upto step_).val = min U64.max (n.upto.val + 2 ^ 20) := by
        rw [add_val, hs]
      rw [three] at hm
      have same := next (core.num.U64.saturating_add total m) (by
        simp only [adds, nz, ite_false, add_val, hm]
        omega)
      simp [lift] at same ⊢
      exact same
    · have z : n.upto.val = 0 := by scalar_tac
      have same := next total (by simp [adds, z]; scalar_tac)
      simp [lift] at same ⊢
      exact same
  · have : seen.val.length ≤ i.val := by scalar_tac
    simp [WP.spec_ok, List.drop_eq_nil_of_le this]
    scalar_tac
termination_by seen.val.length - i.val
decreasing_by scalar_decr_tac

/-- The greatest number a batch may carry: a step of `2^20` for itself and each
batch written and counted as seen. It never fails and never wraps. -/
@[step]
theorem most_num_spec (n : U64) (seen : Slice Need) :
    most_num n seen ⦃ r => r.val =
      min (min (min (n.val + 1) U64.max + (seen.val.map adds).sum) U64.max * 2 ^ 20) U64.max ⦄ := by
  unfold most_num
  simp [lift]
  apply WP.spec_bind (most_num_loop_spec seen _ 0#usize (by simp))
  intro t ht
  apply WP.spec_bind MOST_STEP_val
  intro s hs
  have h := U64.checked_mul_bv_spec t s
  have first : (core.num.U64.saturating_add n 1#u64).val = min (n.val + 1) U64.max := by
    rw [add_val, Nat.min_comm]; rfl
  have zero : (0#usize).val = 0 := by simp
  rw [first, zero, List.drop_zero] at ht
  have step_ : s.val = 1048576 := by rw [hs]; norm_num
  rw [← ht]
  split at h
  · rename_i z heq
    rw [heq]; simp only [WP.spec_ok]
    obtain ⟨bound, equal, _⟩ := h
    rw [step_] at bound equal
    omega
  · rename_i heq
    rw [heq]; simp only [WP.spec_ok]
    rw [step_] at h
    have : core.num.U64.MAX.val = U64.max := by simp [core.num.U64.MAX, U64.max, U64.numBits, U64.rMax]
    omega

end RecordsRules
