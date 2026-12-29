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

/-- The two hypotheses a settled frontier needs come from the code's own answers: an
agreement counts only if `saw_all` finds its writer had seen the whole frontier, and each
batch after it only if `saw_all` finds it had seen what the one before had. `upto` is how
much of each log counts, and a frontier holds only what counts. -/
theorem agreements_settle {W : Type*} (frontier : Records.Frontier W) (isOpen : W → Prop) (ack : W → ℕ)
    (seen : Records.Batch W → Records.Frontier W) (upto : W → ℕ) (counts : ∀ x, frontier x ≤ upto x)
    (agreed : ∀ w, isOpen w → ∃ needs : Slice Need, saw_all needs = ok true ∧
      ∀ x, ∃ n ∈ needs.val, n.seen.val = seen (w, ack w) x ∧ n.need.val = frontier x ∧ n.upto.val = upto x)
    (after : ∀ w, isOpen w → ∀ k, ack w ≤ k → ∃ needs : Slice Need, saw_all needs = ok true ∧
      ∀ x, ∃ n ∈ needs.val, n.seen.val = seen (w, k + 1) x ∧ n.need.val = seen (w, k) x ∧ n.upto.val = upto x) :
    ∃ S : Records.Settled W, S.frontier = frontier ∧ S.isOpen = isOpen ∧ S.ack = ack ∧ S.seen = seen := by
  have passed : ∀ needs : Slice Need, saw_all needs = ok true → ∀ n ∈ needs.val, Saw n := by
    intro needs yes
    have h := saw_all_spec needs
    rw [yes, WP.spec_ok] at h
    exact h.mp rfl
  refine ⟨⟨frontier, isOpen, ack, seen, ?_⟩, rfl, rfl, rfl, rfl⟩
  intro w ow n hn
  induction n, hn using Nat.le_induction with
  | base =>
    intro x
    obtain ⟨needs, yes, all⟩ := agreed w ow
    obtain ⟨n, mem, a, b, c⟩ := all x
    have := passed needs yes n mem
    have := counts x
    unfold Saw at *
    omega
  | succ k hk ih =>
    intro x
    obtain ⟨needs, yes, all⟩ := after w ow k hk
    obtain ⟨n, mem, a, b, c⟩ := all x
    have := passed needs yes n mem
    have := counts x
    have := ih x
    unfold Saw at *
    omega

@[step]
theorem most_spec (a b : U64) : most a b ⦃ r => r.val = max a.val b.val ⦄ := by
  unfold most
  split_ifs <;> simp [WP.spec_ok] <;> scalar_tac

/-- Where an old log ends, exactly -/
@[step]
theorem leave_spec (l : Leaving) : leave l ⦃ r =>
    r.from.val = min l.ends.val (max l.sent.val (min l.whole.val (max l.sent.val l.tried.val))) ∧
    (r.sure = true ↔ max l.sent.val l.tried.val ≤ l.whole.val) ⦄ := by
  unfold leave
  step as ⟨gone, hg⟩
  step as ⟨i, hi⟩
  step as ⟨j, hj⟩
  step as ⟨k, hk⟩
  simp only [WP.spec_ok, hk, hj, hi, hg, decide_eq_true_eq, true_and]
  constructor <;> intro h <;> scalar_tac

/-- Nothing is left behind: each batch that stays in the old log is on a box, or is here
with none lacking before it, and so can still be sent -/
theorem what_stays_can_count (l : Leaving) (r : Left) (h : leave l = ok r) (n : ℕ) (stays : n < r.from.val) :
    n < l.sent.val ∨ n < l.whole.val := by
  have s := leave_spec l
  rw [h, WP.spec_ok] at s
  omega

/-- Nothing is counted twice: where the code is sure, a batch made again before the log's
known end never went towards a box -/
theorem made_again_never_left (l : Leaving) (r : Left) (h : leave l = ok r) (sure : r.sure = true)
    (n : ℕ) (again : r.from.val ≤ n) (open_ : n < l.ends.val) : l.sent.val ≤ n ∧ l.tried.val ≤ n := by
  have s := leave_spec l
  rw [h, WP.spec_ok] at s
  have := s.2.mp sure
  omega

/-- What one seen log adds to the greatest number a batch may carry -/
def adds (n : Need) : ℕ := min n.seen.val n.upto.val

theorem MOST_STEP_val : MOST_STEP ⦃ r => r.val = 2 ^ 20 ⦄ := by
  unfold MOST_STEP
  step*

theorem add_seen_loop_spec (seen : Slice Need) (total : U64) (i : Usize) (_hi : i.val ≤ seen.val.length) :
    add_seen_loop seen total i ⦃ r =>
      r.val = min (total.val + ((seen.val.drop i.val).map adds).sum) U64.max ⦄ := by
  unfold add_seen_loop
  simp only [Slice.len]
  split_ifs with h
  · have hl : i.val < seen.val.length := by scalar_tac
    have eq : ((seen.val.drop i.val).map adds).sum =
        adds (seen.val[i.val]) + ((seen.val.drop (i.val + 1)).map adds).sum := by
      rw [List.drop_eq_getElem_cons hl, List.map_cons, List.sum_cons]
    step as ⟨n, hn⟩
    step as ⟨m, hm⟩
    simp only [lift, bind_tc_ok]
    step as ⟨j, hj⟩
    apply WP.spec_mono (add_seen_loop_spec seen _ j (by scalar_tac))
    intro r hr
    have same : n = seen.val[i.val] := by simp_all
    have one : m.val = adds seen.val[i.val] := by rw [hm, ← same]; rfl
    rw [hr, eq, hj, add_val, one]
    omega
  · have : seen.val.length ≤ i.val := by scalar_tac
    simp [WP.spec_ok, List.drop_eq_nil_of_le this]
    scalar_tac
termination_by seen.val.length - i.val
decreasing_by scalar_decr_tac

theorem mul_none {a b : U64} (h : U64.checked_mul a b = none) : U64.max < a.val * b.val := by
  have s := U64.checked_mul_bv_spec a b
  rw [h] at s
  simpa using s

theorem mul_some {a b v : U64} (h : U64.checked_mul a b = some v) : v.val = a.val * b.val ∧ a.val * b.val ≤ U64.max := by
  have s := U64.checked_mul_bv_spec a b
  rw [h] at s
  simp only at s
  omega

theorem top_val : core.num.U64.MAX.val = U64.max := by
  simp [core.num.U64.MAX, U64.max, U64.numBits, U64.rMax]

/-- The bound in plain numbers: `s` batches seen that count, `c` closed logs -/
def bound (n s c : ℕ) : ℕ := min (min (n + 1 + s + c * 2 ^ 20) U64.max * 2 ^ 20) U64.max

/-- The greatest number a batch may carry. It never fails and never wraps. -/
@[step]
theorem most_num_spec (n : U64) (seen : Slice Need) (closed : U64) :
    most_num n seen closed ⦃ r => r.val = bound n.val (seen.val.map adds).sum closed.val ⦄ := by
  unfold most_num
  apply WP.spec_bind MOST_STEP_val
  intro s hs
  have size : s.val = 1048576 := by rw [hs]; norm_num
  have first : (core.num.U64.saturating_add n 1#u64).val = min (n.val + 1) U64.max := by
    rw [add_val, Nat.min_comm]; rfl
  have zero : (0#usize).val = 0 := by simp
  cases one : U64.checked_mul closed s with
  | none =>
    have hm := mul_none one
    rw [size] at hm
    simp [lift, one]
    apply WP.spec_bind (add_seen_loop_spec seen _ 0#usize (by simp))
    intro t ht
    rw [first, zero, List.drop_zero] at ht
    have all := add_val t core.num.U64.MAX
    rw [top_val] at all
    cases two : U64.checked_mul (core.num.U64.saturating_add t core.num.U64.MAX) s with
    | none =>
      have := mul_none two
      rw [size] at this
      simp only [two, WP.spec_ok, top_val]
      unfold bound
      omega
    | some v =>
      have := mul_some two
      rw [size] at this
      simp only [two, WP.spec_ok]
      unfold bound
      omega
  | some more =>
    have hm := mul_some one
    rw [size] at hm
    simp [lift, one]
    apply WP.spec_bind (add_seen_loop_spec seen _ 0#usize (by simp))
    intro t ht
    rw [first, zero, List.drop_zero] at ht
    have all := add_val t more
    cases two : U64.checked_mul (core.num.U64.saturating_add t more) s with
    | none =>
      have := mul_none two
      rw [size] at this
      simp only [two, WP.spec_ok, top_val]
      unfold bound
      omega
    | some v =>
      have := mul_some two
      rw [size] at this
      simp only [two, WP.spec_ok]
      unfold bound
      omega

/-- Whoever has read a batch may write past it, whatever that batch claimed: the reader
has seen at least what counts of all it had seen, and it. -/
theorem a_reader_goes_on (n₁ s₁ n₂ s₂ c num : ℕ) (more : n₁ + 1 + s₁ ≤ n₂ + s₂)
    (taken : num ≤ bound n₁ s₁ c) (room : num < U64.max) : num + 1 ≤ bound n₂ s₂ c := by
  unfold bound at *
  omega

/-- The hypothesis of `a_reader_goes_on`, log by log: writer `l`'s batch `n₁`, read by `r`
before its batch `n₂`. `s₁` and `s₂` are what each had seen of a log, as far as it counts;
each counts its own log by its batch's number. -/
theorem a_reader_has_seen_more {W : Type*} [Fintype W] [DecidableEq W] (l r : W) (apart : l ≠ r)
    (s₁ s₂ : W → ℕ) (n₁ n₂ : ℕ) (rest : ∀ x, x ≠ l → x ≠ r → s₁ x ≤ s₂ x)
    (read : n₁ + 1 ≤ s₂ l) (own : s₁ r ≤ n₂) :
    n₁ + 1 + ∑ x ∈ Finset.univ.erase l, s₁ x ≤ n₂ + ∑ x ∈ Finset.univ.erase r, s₂ x := by
  have hr : r ∈ (Finset.univ : Finset W).erase l := by simp [apart.symm]
  have hl : l ∈ (Finset.univ : Finset W).erase r := by simp [apart]
  rw [← Finset.add_sum_erase _ s₁ hr, ← Finset.add_sum_erase _ s₂ hl, Finset.erase_right_comm]
  have : ∑ x ∈ (Finset.univ.erase r).erase l, s₁ x ≤ ∑ x ∈ (Finset.univ.erase r).erase l, s₂ x := by
    apply Finset.sum_le_sum
    intro x hx
    simp only [Finset.mem_erase, Finset.mem_univ, and_true] at hx
    exact rest x hx.1 hx.2
  omega

theorem may_switch_loop_spec (votes : Slice Vote) (i : Usize) (_hi : i.val ≤ votes.val.length) :
    may_switch_loop votes i ⦃ r => r = true ↔ ∃ v ∈ votes.val.drop i.val, v.other = true ∧ v.held = false ⦄ := by
  unfold may_switch_loop
  simp only [Slice.len]
  split_ifs with h
  · have hl : i.val < votes.val.length := by scalar_tac
    have ex : (∃ v ∈ votes.val.drop i.val, v.other = true ∧ v.held = false) ↔
        (votes.val[i.val].other = true ∧ votes.val[i.val].held = false) ∨
        ∃ v ∈ votes.val.drop (i.val + 1), v.other = true ∧ v.held = false := by
      rw [List.drop_eq_getElem_cons hl]; simp only [List.mem_cons, exists_eq_or_imp]
    step as ⟨v, hv⟩
    have same : v = votes.val[i.val] := by simp_all
    rw [ex, ← same]
    split_ifs with ho hh
    · step as ⟨j, hj⟩
      apply WP.spec_mono (may_switch_loop_spec votes j (by scalar_tac))
      intro r hr
      rw [hr, hj]
      simp [hh]
    · simp only [WP.spec_ok]
      simp_all
    · step as ⟨j, hj⟩
      apply WP.spec_mono (may_switch_loop_spec votes j (by scalar_tac))
      intro r hr
      rw [hr, hj]
      simp [ho]
  · have : votes.val.length ≤ i.val := by scalar_tac
    simp [WP.spec_ok, List.drop_eq_nil_of_le this]
termination_by votes.val.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem may_switch_spec (lower : Bool) (votes : Slice Vote) :
    may_switch lower votes ⦃ r => r = true ↔
      lower = true ∧ ∃ v ∈ votes.val, v.other = true ∧ v.held = false ⦄ := by
  unfold may_switch
  split_ifs with h
  · apply WP.spec_mono (may_switch_loop_spec votes 0#usize (by simp))
    intro r hr
    simpa [h] using hr
  · simp [WP.spec_ok, h]

/-- Two checkpoints are never both agreed by every open writer. `vote w t` is what `w`
agreed to at moment `t`, if it did. `switch` is what the code asks of an agreement after an
earlier one (`may_switch`): it goes to a lower one, which some open writer had agreed to
before, and not to the first. That a writer asks this of itself, and sees agreements only
after they were made, is what the hypothesis takes from the code around the rule. -/
theorem never_two {W C : Type*} [LinearOrder C] (isOpen : W → Prop) (vote : W → ℕ → Option C)
    (switch : ∀ w s t x y, isOpen w → s < t → vote w s = some x → vote w t = some y →
      y < x ∧ ∃ v, isOpen v ∧ (∃ t', t' < t ∧ vote v t' = some y) ∧ ∀ t', t' < t → vote v t' ≠ some x)
    (x y : C) (apart : y < x) (w₀ : W) (some_open : isOpen w₀)
    (allx : ∀ w, isOpen w → ∃ t, vote w t = some x) (ally : ∀ w, isOpen w → ∃ t, vote w t = some y) : False := by
  -- each writer went from x to y; the first to do so had seen one that agreed to y before x
  have order : ∀ w, isOpen w → ∀ s t, vote w s = some x → vote w t = some y → s < t := by
    intro w ow s t hs ht
    rcases lt_trichotomy s t with h | h | h
    · exact h
    · subst h; rw [hs] at ht; exact absurd (Option.some.inj ht) (ne_of_gt apart)
    · exact absurd (switch w t s y x ow h ht hs).1 (not_lt.2 (le_of_lt apart))
  have none_first : ∀ t, ∀ w, isOpen w → vote w t ≠ some y := by
    intro t
    induction t using Nat.strong_induction_on with
    | _ t ih =>
      intro w ow ht
      obtain ⟨s, hs⟩ := allx w ow
      obtain ⟨_, v, ov, ⟨t', lt, hv⟩, _⟩ := switch w s t x y ow (order w ow s t hs ht) hs ht
      exact ih t' lt v ov hv
  obtain ⟨t, ht⟩ := ally w₀ some_open
  exact none_first t w₀ some_open ht

/-- What a list of words must say for a vouched checkpoint to be taken -/
def Stands (l : List Word) (stands : Bool) : Prop :=
  (∀ w ∈ l, w.then = true → w.agreed = true) ∧
  (∀ w ∈ l, w.then = false → w.now = true → w.covered.val = 0) ∧
  (stands = true ∨ ∃ w ∈ l, w.then = true ∧ w.now = true)

theorem stands_cons (w : Word) (l : List Word) (s : Bool) :
    Stands (w :: l) s ↔ (w.then = true → w.agreed = true) ∧
      (w.then = false → w.now = true → w.covered.val = 0) ∧ Stands l (s || (w.then && w.now)) := by
  simp only [Stands, List.forall_mem_cons, List.exists_mem_cons_iff, Bool.or_eq_true, Bool.and_eq_true]
  tauto

theorem vouched_loop_spec (writers : Slice Word) (stands : Bool) (i : Usize) (_hi : i.val ≤ writers.val.length) :
    vouched_loop writers stands i ⦃ r => r = true ↔ Stands (writers.val.drop i.val) stands ⦄ := by
  unfold vouched_loop
  simp only [Slice.len]
  split_ifs with h
  · have hl : i.val < writers.val.length := by scalar_tac
    rw [List.drop_eq_getElem_cons hl]
    step as ⟨w, hw⟩
    have same : w = writers.val[i.val] := by simp_all
    rw [← same]
    simp only [stands_cons]
    split_ifs with ht ha hn hn hc
    · step as ⟨j, hj⟩
      apply WP.spec_mono (vouched_loop_spec writers true j (by scalar_tac))
      intro r hr
      rw [hr, hj]; simp [ht, ha, hn]
    · step as ⟨j, hj⟩
      apply WP.spec_mono (vouched_loop_spec writers stands j (by scalar_tac))
      intro r hr
      rw [hr, hj]; simp [ht, ha, hn]
    · simp [WP.spec_ok, ht, ha]
    · have : w.covered.val ≠ 0 := by scalar_tac
      simp [WP.spec_ok, ht, hn, this]
    · step as ⟨j, hj⟩
      apply WP.spec_mono (vouched_loop_spec writers stands j (by scalar_tac))
      intro r hr
      have : w.covered.val = 0 := by scalar_tac
      rw [hr, hj]; simp [ht, this]
    · step as ⟨j, hj⟩
      apply WP.spec_mono (vouched_loop_spec writers stands j (by scalar_tac))
      intro r hr
      rw [hr, hj]; simp [ht, hn]
  · have : writers.val.length ≤ i.val := by scalar_tac
    simp [WP.spec_ok, List.drop_eq_nil_of_le this, Stands]
termination_by writers.val.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- What a device asks of a vouched checkpoint, exactly -/
@[step]
theorem vouched_spec (writers : Slice Word) :
    vouched writers ⦃ r => r = true ↔ Stands writers.val false ⦄ := by
  unfold vouched
  simpa using vouched_loop_spec writers false 0#usize (by simp)

/-- A vouched checkpoint that is taken did settle: each who could write when it was made
signed for it. `couldWrite` and `signed` are what is true, `word w` what the device was told
of `w`. Two things are assumed: a signature is its writer's own (`real`), and **the link names
all who could write then** (`all_named`). The second is the word of the listed device that
made the link, and nothing else can be asked in its place: the list it is about is lost. -/
theorem vouched_did_settle {W : Type*} (writers : Slice Word) (word : W → Word) (couldWrite signed : W → Prop)
    (told : ∀ w, couldWrite w → word w ∈ writers.val)
    (real : ∀ w, (word w).agreed = true → signed w)
    (all_named : ∀ w, couldWrite w → (word w).then = true)
    (taken : vouched writers = ok true) : ∀ w, couldWrite w → signed w := by
  have spec := vouched_spec writers
  rw [taken] at spec
  have all := (WP.spec_ok _ |>.mp spec).mp rfl
  exact fun w can => real w (all.1 _ (told w can) (all_named w can))

/-- Where the link leaves someone out all the same: whoever writes now and has anything
under the checkpoint signed for it, and somebody who writes now did. So a lie about the list
cannot have a device take a checkpoint that some writer it can still hear wrote into and
never agreed to. -/
theorem a_lie_names_no_writer_away {W : Type*} (writers : Slice Word) (word : W → Word) (signed : W → Prop)
    (writes : W → Prop) (under : W → ℕ)
    (told : ∀ w, writes w → word w ∈ writers.val ∧ (word w).now = true ∧ (word w).covered.val = under w)
    (real : ∀ w, (word w).agreed = true → signed w)
    (taken : vouched writers = ok true) :
    (∀ w, writes w → under w ≠ 0 → signed w) ∧ ∃ x ∈ writers.val, x.agreed = true ∧ x.now = true := by
  have spec := vouched_spec writers
  rw [taken] at spec
  obtain ⟨agreed, bare, one⟩ := (WP.spec_ok _ |>.mp spec).mp rfl
  constructor
  · intro w wr has
    obtain ⟨here, now, cov⟩ := told w wr
    apply real
    cases named : (word w).then
    · exact absurd (cov ▸ bare _ here named now) has
    · exact agreed _ here named
  · obtain h | ⟨x, here, named, now⟩ := one
    · cases h
    · exact ⟨x, here, agreed x here named, now⟩

theorem place_eq (a b : Place) : a = b ↔ a.log = b.log ∧ a.n = b.n ∧ a.index = b.index := by
  cases a; cases b; simp

theorem replaces_again_loop_spec (p : Place) (before : Slice Place) (i : Usize)
    (_hi : i.val ≤ before.val.length) :
    replaces_again_loop p.log p.n p.index before i ⦃ r => r = true ↔ p ∈ before.val.drop i.val ⦄ := by
  unfold replaces_again_loop
  simp only [Slice.len]
  split_ifs with h
  · have hl : i.val < before.val.length := by scalar_tac
    rw [List.drop_eq_getElem_cons hl]
    step as ⟨q, hq⟩
    have same : q = before.val[i.val] := by simp_all
    rw [← same]
    simp only [List.mem_cons]
    split_ifs with h1 h2 h3
    · have : p = q := (place_eq p q).2 ⟨h1.symm, h2.symm, h3.symm⟩
      simp [WP.spec_ok, this]
    all_goals
      have no : p ≠ q := by
        intro e
        subst e
        simp_all
      step as ⟨j, hj⟩
      apply WP.spec_mono (replaces_again_loop_spec p before j (by scalar_tac))
      intro r hr
      rw [hr, hj]
      simp [no]
  · have : before.val.length ≤ i.val := by scalar_tac
    simp [WP.spec_ok, List.drop_eq_nil_of_le this]
termination_by before.val.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- What a change written again replaces, exactly -/
@[step]
theorem replaces_again_spec (own : U128) (p : Place) (before : Slice Place) :
    replaces_again own p before ⦃ r => r = true ↔ p.log = own ∨ p ∈ before.val ⦄ := by
  unfold replaces_again
  split_ifs with h
  · simp [WP.spec_ok, h]
  · apply WP.spec_mono (replaces_again_loop_spec p before 0#usize (by simp))
    intro r hr
    simpa [h] using hr

/-- A change written again, however often, replaces only what its first version's writer had
seen. `version k` is what the change replaces as written for the `k`th time, `cell k` the
values that show as it is written once more. Taken from the code around the rule: the first
version replaces only what its writer saw (`first`), a value of the writer's own log that
shows then was written before this change (`mine`), and each version replaces only values
that show and that the rule says yes to (`step`). -/
theorem made_again_replaces_only_seen (own : U128) (version : ℕ → Slice Place) (cell : ℕ → List Place)
    (saw : Place → Prop)
    (first : ∀ p ∈ (version 0).val, saw p)
    (mine : ∀ k, ∀ p ∈ cell k, p.log = own → saw p)
    (step : ∀ k, ∀ p ∈ (version (k + 1)).val, p ∈ cell k ∧ replaces_again own p (version k) = ok true) :
    ∀ k, ∀ p ∈ (version k).val, saw p := by
  intro k
  induction k with
  | zero => exact first
  | succ k ih =>
    intro p hp
    obtain ⟨here, yes⟩ := step k p hp
    have spec := replaces_again_spec own p (version k)
    rw [yes] at spec
    rcases (WP.spec_ok _ |>.mp spec).mp rfl with h | h
    · exact mine k p here h
    · exact ih p h

/-- And nothing it replaced comes back by its being written again: the rule says yes to
whatever its version before replaced. -/
theorem made_again_replaces_all_it_did (own : U128) (before : Slice Place) :
    ∀ p ∈ before.val, replaces_again own p before = ok true := by
  intro p hp
  have spec := replaces_again_spec own p before
  cases e : replaces_again own p before with
  | ret r =>
    rw [e] at spec
    have yes : r = true := (WP.spec_ok _ |>.mp spec).mpr (Or.inr hp)
    rw [yes]
  | vis x k =>
    rw [e] at spec
    exact (WP.spec_vis x k |>.mp spec).elim
  | div =>
    rw [e] at spec
    exact (WP.spec_div |>.mp spec).elim

/-! ### The order of writes, and of those a record brought back repeats -/

/-- A stamp in the order of its parts: the number, then the fixed tie-break -/
def key (s : Stamp) : ℕ ×ₗ ℕ ×ₗ ℕ ×ₗ ℕ :=
  toLex (s.num.val, toLex (s.log.val, toLex (s.n.val, s.index.val)))

theorem key_inj {a b : Stamp} (h : key a = key b) : a = b := by
  cases a; cases b
  simp only [key, EmbeddingLike.apply_eq_iff_eq, Prod.mk.injEq] at h
  obtain ⟨h1, h2, h3, h4⟩ := h
  congr <;> scalar_tac

theorem stamp_before_eq (a b : Stamp) : stamp_before a b = ok (decide (key a < key b)) := by
  unfold stamp_before
  simp only [key, Prod.Lex.toLex_lt_toLex]
  split_ifs with h1 h2 h3 <;> simp only [bne_iff_ne, ne_eq, not_not] at * <;> congr 1 <;>
    simp only [decide_eq_decide] <;> simp_all

/-- The stamp a write counts by -/
def counted (w : Ranked) : Stamp :=
  if w.repeats = true ∧ w.first.num.val < w.own.num.val then w.first else w.own

theorem counts_as_eq (w : Ranked) : counts_as w = ok (counted w) := by
  unfold counts_as counted
  split_ifs <;> simp_all

/-- The place of a write among all -/
def rank (w : Ranked) := toLex (key (counted w), key w.own)

/-- The rule is a strict order by `rank`, the same on every device -/
theorem gives_way_eq (a b : Ranked) : gives_way a b = ok (decide (rank a < rank b)) := by
  unfold gives_way
  simp only [counts_as_eq, stamp_before_eq, rank, Prod.Lex.toLex_lt_toLex]
  rcases lt_trichotomy (key (counted a)) (key (counted b)) with h | h | h
  · simp [h]
  · simp [h]
  · simp [h, h.not_gt, h.ne']

/-- Bringing back never beats a newer write: `back` repeats a write of a deleted record, and
`w` is a person's own write (it repeats nothing) that stood after the repeated one. Then
`back` gives way to `w`, whatever number the batch that brought the record back has. -/
theorem back_gives_way_to_newer (back w : Ranked) (rep : back.repeats = true)
    (older : back.first.num.val < back.own.num.val) (own : w.repeats = false)
    (newer : key back.first < key w.own) :
    gives_way back w = ok true ∧ gives_way w back = ok false := by
  have c1 : counted back = back.first := by simp [counted, rep, older]
  have c2 : counted w = w.own := by simp [counted, own]
  have lt : rank back < rank w := by
    simp only [rank, Prod.Lex.toLex_lt_toLex, c1, c2]; exact Or.inl newer
  simp [gives_way_eq, lt, lt.le]

/-- So to every write whose writer had seen the repeated one: its number is higher. -/
theorem back_gives_way_to_who_saw (back w : Ranked) (rep : back.repeats = true)
    (older : back.first.num.val < back.own.num.val) (own : w.repeats = false)
    (saw : back.first.num.val < w.own.num.val) : gives_way back w = ok true :=
  (back_gives_way_to_newer back w rep older own
    (by simp only [key, Prod.Lex.toLex_lt_toLex]; exact Or.inl saw)).1

/-- And it changes nothing against the older ones: it stands wherever the write it repeats
stood, before and after the same others. -/
theorem back_stands_where_first_stood (back orig w : Ranked) (rep : back.repeats = true)
    (older : back.first.num.val < back.own.num.val) (is : orig.own = back.first)
    (plain : orig.repeats = false) (own : w.repeats = false) (other : w.own ≠ orig.own) :
    gives_way back w = gives_way orig w ∧ gives_way w back = gives_way w orig := by
  have c1 : counted back = back.first := by simp [counted, rep, older]
  have c2 : counted w = w.own := by simp [counted, own]
  have c3 : counted orig = back.first := by simp [counted, plain, is]
  have ne : key back.first ≠ key w.own := fun e => other (by rw [is]; exact (key_inj e).symm)
  simp [gives_way_eq, rank, Prod.Lex.toLex_lt_toLex, c1, c2, c3, ne, ne.symm]

open Classical in
/-- One write taken in, as `Cells::apply` does for a cell that shows the latest: the one there
stays unless it gives way. -/
noncomputable def take (there : Option Ranked) (new : Ranked) : Option Ranked :=
  match there with
  | none => some new
  | some old => if gives_way old new = ok true then some new else some old

theorem take_greatest (l : List Ranked) (z : Ranked) :
    ∃ m, l.foldl take (some z) = some m ∧ m ∈ z :: l ∧ ∀ x ∈ z :: l, rank x ≤ rank m := by
  induction l generalizing z with
  | nil => exact ⟨z, rfl, by simp, by simp⟩
  | cons a l ih =>
    by_cases h : rank z < rank a
    · obtain ⟨m, e, hm, top⟩ := ih a
      refine ⟨m, by simpa [take, gives_way_eq, h] using e, List.mem_cons_of_mem _ hm, ?_⟩
      intro x hx
      rcases List.mem_cons.1 hx with rfl | hx
      · exact h.le.trans (top a (by simp))
      · exact top x hx
    · obtain ⟨m, e, hm, top⟩ := ih z
      refine ⟨m, by simpa [take, gives_way_eq, h] using e, ?_, ?_⟩
      · rcases List.mem_cons.1 hm with rfl | hm
        · simp
        · simp [hm]
      · intro x hx
        rcases List.mem_cons.1 hx with rfl | hx
        · exact top x (by simp)
        rcases List.mem_cons.1 hx with rfl | hx
        · exact (not_lt.1 h).trans (top z (by simp))
        · exact top x (by simp [hx])

/-- All devices agree: the same writes to a cell, repeated ones among them, taken in in any
order, leave the same one showing. `one`: no two writes have one place (B3). -/
theorem any_order_same (l m : List Ranked) (perm : l.Perm m)
    (one : ∀ a ∈ l, ∀ b ∈ l, a.own = b.own → a = b) : l.foldl take none = m.foldl take none := by
  cases l with
  | nil => simp [List.nil_perm.1 perm]
  | cons a l =>
    cases m with
    | nil => simp at perm
    | cons b m =>
      obtain ⟨x, ex, hx, tx⟩ := take_greatest l a
      obtain ⟨y, ey, hy, ty⟩ := take_greatest m b
      have same : rank x = rank y := le_antisymm (ty x (perm.mem_iff.1 hx)) (tx y (perm.mem_iff.2 hy))
      have own : x.own = y.own := by
        have := congrArg (fun r => (ofLex r).2) same
        exact key_inj this
      have : x = y := one x hx y (perm.mem_iff.2 hy) own
      simp only [List.foldl_cons, take, ex, ey, this]

/-! ### What of an earlier log is made again -/

theorem make_again_eq (p : Past) (n : U64) :
    make_again p n = ok (decide (p.counts.val ≤ n.val ∧ n.val < p.made.val)) := by
  unfold make_again
  by_cases h : p.counts ≤ n
  · have : p.counts.val ≤ n.val := h
    simp [h, this]
  · have : ¬ p.counts.val ≤ n.val := h
    simp [h, this]

theorem made_now_eq (p : Past) : ∃ m, made_now p = ok m ∧ m.val = min p.counts.val p.made.val := by
  unfold made_now
  by_cases h : p.counts < p.made
  · have : p.counts.val < p.made.val := h
    exact ⟨p.counts, by simp [h], by omega⟩
  · have : ¬ p.counts.val < p.made.val := h
    exact ⟨p.made, by simp [h], by omega⟩

/-- One sync after another over a log its writer moved on from. At the `k`th the first
`counts k` of its batches count, and those from `made k` on had been made again before it. -/
structure Syncs (counts made : ℕ → U64) : Prop where
  goes_on : ∀ k, made_now ⟨counts k, made k⟩ = ok (made (k + 1))

variable {counts made : ℕ → U64}

theorem Syncs.falls (s : Syncs counts made) (k : ℕ) :
    (made (k + 1)).val = min (counts k).val (made k).val := by
  obtain ⟨m, e, h⟩ := made_now_eq ⟨counts k, made k⟩
  rw [s.goes_on k] at e
  have : made (k + 1) = m := by simpa using e
  rw [this]
  exact h

theorem Syncs.stays (s : Syncs counts made) {i j : ℕ} (h : i ≤ j) : (made j).val ≤ (made i).val := by
  induction j, h using Nat.le_induction with
  | base => exact le_rfl
  | succ j _ ih => rw [s.falls j]; exact (min_le_right _ _).trans ih

/-- No confirmed change of an earlier log is left behind, whatever checkpoints settle and
whenever: once a sync finds that a batch does not count, it was made again, or asked about, in
that sync or in one before it. -/
theorem counts_or_made_again (s : Syncs counts made) (n : U64) (start : n.val < (made 0).val)
    (k : ℕ) (out : (counts k).val ≤ n.val) :
    ∃ j ≤ k, make_again ⟨counts j, made j⟩ n = ok true := by
  by_contra none
  push Not at none
  have still : ∀ j ≤ k, n.val < (made j).val := by
    intro j
    induction j with
    | zero => exact fun _ => start
    | succ j ih =>
      intro h
      have before := ih (by omega)
      have := none j (by omega)
      rw [make_again_eq] at this
      have low : ¬ (counts j).val ≤ n.val := fun c => this (by simp [c, before])
      rw [s.falls j]
      omega
  apply none k le_rfl
  rw [make_again_eq]
  simp [out, still k le_rfl]

/-- And no batch is made again twice, so nothing counted in it counts double. -/
theorem made_again_once (s : Syncs counts made) (n : U64) {i j : ℕ} (h : i < j)
    (first : make_again ⟨counts i, made i⟩ n = ok true) :
    make_again ⟨counts j, made j⟩ n = ok false := by
  rw [make_again_eq] at first ⊢
  have out : (counts i).val ≤ n.val := by simp at first; exact first.1
  have low := s.stays (show i + 1 ≤ j from h)
  rw [s.falls i] at low
  simp
  intro _
  omega

/-- What counts at a sync is not made again in it. -/
theorem what_counts_stays (p : Past) (n : U64) (h : n.val < p.counts.val) : make_again p n = ok false := by
  rw [make_again_eq]
  simp
  omega

end RecordsRules
