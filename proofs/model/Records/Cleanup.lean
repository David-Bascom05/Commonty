import Records.Merge

/-!
# Records: clean-up (docs/design/records.md, Checkpoints and clean-up)

A log is a writer's batches, numbered from 0. A checkpoint covers each log up to its
frontier. Batches go only under a *settled* frontier, one every open writer agreed to after
folding the same batches. A later checkpoint may forget deleted and replaced things stamped
under it, once it also covers the batches that agreed.
-/

namespace Records

variable {W : Type*}

/-- Batch `n` of log `w`. -/
abbrev Batch (W : Type*) := W × ℕ

/-- A frontier: how many batches of each log it covers. -/
abbrev Frontier (W : Type*) := W → ℕ

def covers (F : Frontier W) (b : Batch W) : Prop := b.2 < F b.1

instance (F : Frontier W) : DecidablePred (covers F) := fun _ => Nat.decLt _ _

/-- Settled: every open writer agreed, in its batch `ack w`. -/
structure Settled (W : Type*) where
  frontier : Frontier W
  isOpen : W → Prop
  ack : W → ℕ
  /-- what each batch's writer had seen -/
  seen : Batch W → Frontier W
  /-- a writer that agreed had the checkpoint's batches, and keeps them: every batch of its
  log from the agreement on saw the frontier -/
  agreed : ∀ w, isOpen w → ∀ n, ack w ≤ n → ∀ x, frontier x ≤ seen (w, n) x

/-- What clean-up deletes. -/
def deletable (S : Settled W) (held : Finset (Batch W)) : Finset (Batch W) :=
  held.filter (covers S.frontier)

/-- Clean-up deletes nothing uncovered. -/
theorem deletes_only_covered (S : Settled W) (held : Finset (Batch W)) {b : Batch W}
    (h : b ∈ deletable S held) : covers S.frontier b :=
  (Finset.mem_filter.1 h).2

/-- What is left, with what the checkpoint covers, is all that was held: nothing is lost. -/
theorem covered_and_rest [DecidableEq W] (S : Settled W) (held : Finset (Batch W)) :
    deletable S held ∪ held.filter (fun b => ¬ covers S.frontier b) = held :=
  Finset.filter_union_filter_not_eq _ _

/-- Forgetting is safe: once a later frontier `G` covers every open writer's agreement, every
batch it does not cover saw the settled frontier. So nothing still to come can have been
written apart from a deletion or a replacement stamped under it. -/
theorem uncovered_saw_settled (S : Settled W) (G : Frontier W)
    (hG : ∀ w, S.isOpen w → S.ack w ≤ G w) (b : Batch W) (ho : S.isOpen b.1)
    (hb : ¬ covers G b) : ∀ x, S.frontier x ≤ S.seen b x := by
  have : S.ack b.1 ≤ b.2 := le_trans (hG _ ho) (not_lt.1 hb)
  exact S.agreed b.1 ho b.2 this

/-- Numbers are derived from what was seen: one past the greatest. -/
def number (seenNumbers : Finset ℕ) : ℕ := seenNumbers.sup id + 1

/-- So a write is numbered past everything its writer saw, and a forgotten value can never
come back over a later one. -/
theorem number_past_seen {s : Finset ℕ} {n : ℕ} (h : n ∈ s) : n < number s :=
  Nat.lt_succ_of_le (Finset.le_sup (f := id) h)

/-- Forgetting a *latest* cell's older writes changes nothing once anything newer is written:
if every write still to come (`B`) is past every forgotten one (`C`), the greatest of `B` is
the greatest of them all. -/
theorem forgotten_stays_forgotten (C B : Finset ℕ) (hB : B.Nonempty)
    (past : ∀ c ∈ C, ∀ b ∈ B, c < b) : (C ∪ B).max = B.max := by
  apply le_antisymm
  · refine Finset.max_le fun a ha => ?_
    rcases Finset.mem_union.1 ha with h | h
    · obtain ⟨b, hb⟩ := hB
      exact le_trans (WithBot.coe_le_coe.2 (le_of_lt (past a h b hb))) (Finset.le_max hb)
    · exact Finset.le_max h
  · exact Finset.max_mono Finset.subset_union_right

end Records
