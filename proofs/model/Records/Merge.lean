import Git.Collab

/-!
# Records: merging (docs/design/records.md)

A cell's writes are ordered by Git's key (`Git.Collab.key`: the number, then a fixed tie-break),
where the number is derived from the batches, never stated by the writer. What a device
shows is a function of which writes it holds, so devices that hold the same writes agree.

A *latest* cell shows the write with the greatest key. A *both* cell (and a set member, and
*newest*) shows the writes no held write replaces.
-/

namespace Records

variable {R A : Type*}

/-- The writes of `S` that count: at or under their writer's cut-off. `judged` is the batch's
place in its writer's log, and `cut` the access list's: the writer picks neither the line nor
how far past it an earlier batch lies. -/
def counted (cut : A → ℕ) (S : Finset (Git.Collab.W R A)) : Finset (Git.Collab.W R A) :=
  S.filter fun w => w.judged ≤ cut w.author

/-- A removed writer has no effect after removal: whatever writes past their cut-off are
held, and whatever numbers those carry, what counts is the same. -/
theorem removed_no_effect [DecidableEq (Git.Collab.W R A)] (cut : A → ℕ) (S U : Finset (Git.Collab.W R A))
    (hU : ∀ u ∈ U, cut u.author < u.judged) : counted cut (S ∪ U) = counted cut S := by
  unfold counted
  rw [Finset.filter_union]
  have : (U.filter fun w => w.judged ≤ cut w.author) = ∅ :=
    Finset.filter_eq_empty_iff.2 fun u hu => not_le.2 (hU u hu)
  simp [this]

/-- What the remover had seen stays. -/
theorem accepted_stays (cut : A → ℕ) (S : Finset (Git.Collab.W R A)) {w : Git.Collab.W R A} (h : w ∈ S)
    (hc : w.judged ≤ cut w.author) : w ∈ counted cut S :=
  Finset.mem_filter.2 ⟨h, hc⟩

/-- A *both* cell: the writes no held write replaces. `repl x r`: `x`'s writer saw `r` and
wrote over it. -/
def live (repl : Git.Collab.W R A → Git.Collab.W R A → Prop) [DecidableRel repl] (S : Finset (Git.Collab.W R A)) :
    Finset (Git.Collab.W R A) :=
  S.filter fun r => ∀ x ∈ S, ¬ repl x r

/-- Merging is the same in any order, and repeats change nothing: what shows depends only on
which writes are held. -/
theorem merge_any_order [DecidableEq (Git.Collab.W R A)] (repl : Git.Collab.W R A → Git.Collab.W R A → Prop)
    [DecidableRel repl] (S T : Finset (Git.Collab.W R A)) :
    live repl (S ∪ T) = live repl (T ∪ S) ∧ live repl (S ∪ S) = live repl S := by
  rw [Finset.union_comm, Finset.union_self]; exact ⟨rfl, rfl⟩

/-- A checkpoint equals its batches (*both* cells): keeping only the live writes of `A`, then
taking the rest `B`, shows the same as holding all of `A`. It needs the two things the
frontier gives: nothing in `A` replaces anything that comes after (`closed`: what a covered
write saw is covered too). -/
theorem checkpoint_eq_live [DecidableEq (Git.Collab.W R A)] (repl : Git.Collab.W R A → Git.Collab.W R A → Prop)
    [DecidableRel repl] (C B : Finset (Git.Collab.W R A)) (closed : ∀ a ∈ C, ∀ b ∈ B, ¬ repl a b) :
    live repl (live repl C ∪ B) = live repl (C ∪ B) := by
  have mem : ∀ (S : Finset (Git.Collab.W R A)) r,
      r ∈ live repl S ↔ r ∈ S ∧ ∀ x ∈ S, ¬ repl x r := fun S r => Finset.mem_filter
  ext r
  rw [mem, mem]
  constructor
  · rintro ⟨hr, hno⟩
    rcases Finset.mem_union.1 hr with hrC | hrB
    · obtain ⟨hrC, hrlive⟩ := (mem C r).1 hrC
      refine ⟨Finset.mem_union_left _ hrC, fun x hx => ?_⟩
      rcases Finset.mem_union.1 hx with hxC | hxB
      · exact hrlive x hxC
      · exact hno x (Finset.mem_union_right _ hxB)
    · refine ⟨Finset.mem_union_right _ hrB, fun x hx => ?_⟩
      rcases Finset.mem_union.1 hx with hxC | hxB
      · exact closed x hxC r hrB
      · exact hno x (Finset.mem_union_right _ hxB)
  · rintro ⟨hr, hno⟩
    refine ⟨?_, fun x hx => ?_⟩
    · rcases Finset.mem_union.1 hr with hrC | hrB
      · exact Finset.mem_union_left _
          ((mem C r).2 ⟨hrC, fun x hx => hno x (Finset.mem_union_left _ hx)⟩)
      · exact Finset.mem_union_right _ hrB
    · rcases Finset.mem_union.1 hx with hxC | hxB
      · exact hno x (Finset.mem_union_left _ ((mem C x).1 hxC).1)
      · exact hno x (Finset.mem_union_right _ hxB)

/-- A checkpoint equals its batches (*latest* cells): the greatest key of `C` stands for all
of `C`. -/
theorem checkpoint_eq_latest {K : Type*} [LinearOrder K] (C B : Finset K) (hC : C.Nonempty) :
    (insert (C.max' hC) B).max = (C ∪ B).max := by
  apply le_antisymm
  · exact Finset.max_mono (Finset.insert_subset
      (Finset.mem_union_left _ (C.max'_mem hC)) Finset.subset_union_right)
  · refine Finset.max_le fun a ha => ?_
    rcases Finset.mem_union.1 ha with h | h
    · exact le_trans (WithBot.coe_le_coe.2 (C.le_max' a h))
        (Finset.le_max (Finset.mem_insert_self _ _))
    · exact Finset.le_max (Finset.mem_insert_of_mem h)

/-- Git's order, unchanged: one value for one set of writes. -/
theorem latest_one [LinearOrder R] {S : Finset (Git.Collab.W R A)} {a b : Git.Collab.W R A}
    (ha : a ∈ S) (hb : b ∈ S) (hma : ∀ v ∈ S, Git.Collab.key v ≤ Git.Collab.key a)
    (hmb : ∀ v ∈ S, Git.Collab.key v ≤ Git.Collab.key b) : Git.Collab.key a = Git.Collab.key b :=
  le_antisymm (hmb a ha) (hma b hb)

end Records
