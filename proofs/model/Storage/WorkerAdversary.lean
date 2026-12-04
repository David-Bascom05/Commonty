import Storage.Basic

/-!
A Worker that lies cannot lose data: only the owner's signed record lets a box drop a copy,
and a copy only gives way to a higher place (README.md, finding 10).

The model is every copy of every piece of one stripe, on the boxes holding them.

* `holds` are the whole copies on disk; `up` which boxes answer.
* `receipts` is everything the Worker has signed. It may sign any receipt at any time: any
  piece, any place, any generation. Leases are its to grant, so a copy may be written anywhere
  at any time (`write`): that is all a lease can cause.
* `keeps` is every keep record any of the owner's devices has signed: the places it keeps each
  piece at. A device may sign any record (`ownerSign` takes any set): this covers whatever its
  choice rests on, a receipt, a box's list or a stale view, and devices signing at once.
  Nothing here assumes the records are right or agree.
* `shown b` are the records box `b` has been given. Any record ever signed can be given to any
  box at any time, again and again (`deliver`): old records put back, late or out of order. The
  code refuses records older than one it has seen; the proof does not need that.
* `pending` are checks done whose delete has not happened: `(x, i, y)` means box `x` checked
  the copy of piece `i` at `y` and will delete its own. Check and delete are separate steps,
  and steps of all boxes interleave in any order.

Steps: a box fails or returns, a box loses or damages a copy, the Worker signs, a copy is
written, a device signs a record, a box checks, a box deletes. Which checks are allowed is the
rule, a parameter:

* `ownerRule` (the code since this finding, `repair::give_way_to` in storage/core): some signed
  record leaves `(x, i)` out and keeps `i` at `y`, and `x < y`.
* `receiptRule` (the code before): the newest receipt for `i` names `y ≠ x`.

Both also need `y`'s copy whole and answering at the check.

* `step_inv`, `step_keeps_copy`, `keeps_copy`: with `ownerRule`, a piece with a copy keeps one
  unless a box holding it fails or loses it, whatever the Worker and the devices sign.
* `step_spare_mono`: no step but a failure lowers the number of pieces with a copy, so the
  spare count (as in `Repair.step_spare_mono`).
* `receipt_rule_loses_piece`: with `receiptRule` a lying Worker loses a piece with two copies,
  no box failing.
* `unordered_keeps_lose_piece`: owner records without the order lose it too, with two devices
  signing opposite records.
-/

open Finset

namespace Storage.WorkerAdversary

abbrev BoxId := ℕ

/-- What the Worker signs: piece `piece` now lives at `place`, generation `gen`. -/
structure Receipt (n : ℕ) where
  piece : Fin n
  place : BoxId
  gen : ℕ
deriving DecidableEq

structure State (n : ℕ) where
  holds : Finset (BoxId × Fin n)
  up : BoxId → Bool
  receipts : Finset (Receipt n)
  keeps : Finset (Finset (BoxId × Fin n))
  shown : BoxId → Finset (Finset (BoxId × Fin n))
  pending : Finset (BoxId × Fin n × BoxId)

variable {n : ℕ}

/-- Box `b` holds a whole copy of piece `i` and answers. -/
def live (s : State n) (b : BoxId) (i : Fin n) : Prop := s.up b = true ∧ (b, i) ∈ s.holds

def HasCopy (s : State n) (i : Fin n) : Prop := ∃ b, live s b i

inductive Label (n : ℕ) where
  | fail (b : BoxId)
  | lose (b : BoxId) (i : Fin n)
  | recover (b : BoxId)
  | sign (r : Receipt n)
  | write (b : BoxId) (i : Fin n)
  | ownerSign (K : Finset (BoxId × Fin n))
  | deliver (b : BoxId) (K : Finset (BoxId × Fin n))
  | check (x : BoxId) (i : Fin n) (y : BoxId)
  | delete (x : BoxId) (i : Fin n) (y : BoxId)

def Label.isFail : Label n → Prop
  | .fail _ => True
  | .lose _ _ => True
  | _ => False

/-- The step is a box holding piece `i` failing, or a copy of `i` being lost. -/
def Label.hits (s : State n) (i : Fin n) : Label n → Prop
  | .fail b => (b, i) ∈ s.holds
  | .lose _ j => j = i
  | _ => False

theorem Label.isFail_of_hits {s : State n} {i : Fin n} {l : Label n} (h : l.hits s i) :
    l.isFail := by
  cases l <;> simp_all [Label.hits, Label.isFail]

/-- The rule since finding 10: some owner record box `x` was given, however old, leaves `x` out
for `i`, keeps `i` at `y`, and `y` is above `x`. (`repair.give_way_to_spec` in proofs/code/ proves the code checks exactly this,
with `y` the highest place the record keeps.) -/
def ownerRule (s : State n) (x : BoxId) (i : Fin n) (y : BoxId) : Prop :=
  ∃ K ∈ s.shown x, (x, i) ∉ K ∧ (y, i) ∈ K ∧ x < y

/-- The rule before: the newest receipt for `i` names `y`, another place. -/
def receiptRule (s : State n) (x : BoxId) (i : Fin n) (y : BoxId) : Prop :=
  y ≠ x ∧ ∃ r ∈ s.receipts, r.piece = i ∧ r.place = y ∧
    ∀ r' ∈ s.receipts, r'.piece = i → r' = r ∨ r'.gen < r.gen

/-- Owner records with no order between places. -/
def unorderedRule (s : State n) (x : BoxId) (i : Fin n) (y : BoxId) : Prop :=
  ∃ K ∈ s.shown x, (x, i) ∉ K ∧ (y, i) ∈ K

inductive Step (rule : State n → BoxId → Fin n → BoxId → Prop) :
    State n → Label n → State n → Prop
  | fail (s : State n) (b : BoxId) :
      Step rule s (.fail b) { s with up := Function.update s.up b false }
  | lose (s : State n) (b : BoxId) (i : Fin n) :
      Step rule s (.lose b i) { s with holds := s.holds.erase (b, i) }
  | recover (s : State n) (b : BoxId) :
      Step rule s (.recover b) { s with up := Function.update s.up b true }
  | sign (s : State n) (r : Receipt n) :
      Step rule s (.sign r) { s with receipts := insert r s.receipts }
  | write (s : State n) (b : BoxId) (i : Fin n) :
      Step rule s (.write b i) { s with holds := insert (b, i) s.holds }
  | ownerSign (s : State n) (K : Finset (BoxId × Fin n)) :
      Step rule s (.ownerSign K) { s with keeps := insert K s.keeps }
  | deliver (s : State n) (b : BoxId) (K : Finset (BoxId × Fin n)) :
      K ∈ s.keeps →
      Step rule s (.deliver b K) { s with shown := Function.update s.shown b (insert K (s.shown b)) }
  | check (s : State n) (x : BoxId) (i : Fin n) (y : BoxId) :
      rule s x i y → live s y i →
      Step rule s (.check x i y) { s with pending := insert (x, i, y) s.pending }
  | delete (s : State n) (x : BoxId) (i : Fin n) (y : BoxId) :
      (x, i, y) ∈ s.pending →
      Step rule s (.delete x i y)
        { s with holds := s.holds.erase (x, i), pending := s.pending.erase (x, i, y) }

/-- Every check in flight for piece `i` relied on a higher place, and some copy at or above it
still answers. -/
def Inv (s : State n) (i : Fin n) : Prop :=
  ∀ x y, (x, i, y) ∈ s.pending → x < y ∧ ∃ w, y ≤ w ∧ live s w i

theorem inv_of_no_pending (s : State n) (h : s.pending = ∅) (i : Fin n) : Inv s i := by
  intro x y hp; simp [h] at hp

/-- A live copy stays live through a step that does not delete it, fail its box or lose it. -/
theorem live_after {rule : State n → BoxId → Fin n → BoxId → Prop} {s s' : State n}
    {l : Label n} (hs : Step rule s l s') {i : Fin n} (hl : ¬ l.hits s i) {w : BoxId}
    (hw : live s w i) (hdel : ∀ x y, l = .delete x i y → x ≠ w) : live s' w i := by
  cases hs with
  | fail b =>
      refine ⟨?_, hw.2⟩
      have hb : w ≠ b := fun h => hl (by subst h; exact hw.2)
      simp [Function.update_of_ne hb, hw.1]
  | lose b j =>
      have hj : j ≠ i := hl
      exact ⟨hw.1, Finset.mem_erase.mpr ⟨fun h => hj (Prod.ext_iff.mp h).2.symm, hw.2⟩⟩
  | recover b =>
      refine ⟨?_, hw.2⟩
      by_cases hb : w = b
      · subst hb; simp
      · simp [Function.update_of_ne hb, hw.1]
  | sign => exact hw
  | write b j => exact ⟨hw.1, Finset.mem_insert_of_mem hw.2⟩
  | ownerSign => exact hw
  | deliver => exact hw
  | check => exact hw
  | delete x j y _ =>
      refine ⟨hw.1, Finset.mem_erase.mpr ⟨fun h => ?_, hw.2⟩⟩
      obtain ⟨hx, hj⟩ := Prod.ext_iff.mp h
      simp only at hx hj
      subst hx; subst hj
      exact hdel _ _ rfl rfl

theorem delete_pending {rule : State n → BoxId → Fin n → BoxId → Prop} {s s' : State n}
    {x : BoxId} {i : Fin n} {y : BoxId} (hs : Step rule s (.delete x i y) s') :
    (x, i, y) ∈ s.pending := by
  cases hs; assumption

/-- The invariant survives every step that does not hit piece `i`, whatever the Worker and
the devices sign. -/
theorem step_inv {s s' : State n} {l : Label n} (hs : Step ownerRule s l s') {i : Fin n}
    (hinv : Inv s i) (hl : ¬ l.hits s i) : Inv s' i := by
  -- a copy that was live stays live unless this step deletes it, and a deleted copy had
  -- a live witness above it
  have keep : ∀ w, live s w i → (∀ x y, l = .delete x i y → x ≠ w) → live s' w i :=
    fun w hw hd => live_after hs hl hw hd
  have pend : ∀ x y, (x, i, y) ∈ s'.pending →
      (x, i, y) ∈ s.pending ∨ (l = .check x i y ∧ ownerRule s x i y ∧ live s y i) := by
    intro x y hp
    cases hs with
    | check x' j y' hr hy =>
        rcases Finset.mem_insert.mp hp with h | h
        · simp only [Prod.mk.injEq] at h
          obtain ⟨rfl, rfl, rfl⟩ := h
          exact Or.inr ⟨rfl, hr, hy⟩
        · exact Or.inl h
    | delete => exact Or.inl (Finset.mem_of_mem_erase hp)
    | fail => exact Or.inl hp
    | lose => exact Or.inl hp
    | recover => exact Or.inl hp
    | sign => exact Or.inl hp
    | write => exact Or.inl hp
    | ownerSign => exact Or.inl hp
    | deliver => exact Or.inl hp
  intro x y hp
  rcases pend x y hp with hp0 | ⟨rfl, ⟨K, _, _, _, hxy⟩, hy⟩
  · obtain ⟨hxy, w, hyw, hw⟩ := hinv x y hp0
    refine ⟨hxy, ?_⟩
    by_cases hd : ∃ y', l = .delete w i y'
    · -- this step deletes the witness: the check it rests on has a witness higher still
      obtain ⟨y', rfl⟩ := hd
      obtain ⟨hwy', w', hy'w', hw'⟩ := hinv w y' (delete_pending hs)
      refine ⟨w', le_trans hyw (le_trans (le_of_lt hwy') hy'w'), keep w' hw' ?_⟩
      intro x'' y'' h
      simp only [Label.delete.injEq] at h
      obtain ⟨rfl, -⟩ := h
      exact Nat.ne_of_lt (Nat.lt_of_lt_of_le hwy' hy'w')
    · refine ⟨w, hyw, keep w hw ?_⟩
      rintro x' y' h rfl; exact hd ⟨y', h⟩
  · refine ⟨hxy, y, le_refl _, keep y hy ?_⟩
    rintro x' y' h; cases h

/-- No step that does not hit piece `i` takes away its last copy, with check and delete
apart and every box, the Worker and every device acting in any order. -/
theorem step_keeps_copy {s s' : State n} {l : Label n} (hs : Step ownerRule s l s')
    {i : Fin n} (hinv : Inv s i) (hl : ¬ l.hits s i) (hc : HasCopy s i) : HasCopy s' i := by
  obtain ⟨b, hb⟩ := hc
  by_cases hd : ∃ y, l = .delete b i y
  · obtain ⟨y, rfl⟩ := hd
    obtain ⟨hby, w, hyw, hw⟩ := hinv b y (delete_pending hs)
    refine ⟨w, live_after hs hl hw ?_⟩
    intro x' y' h
    simp only [Label.delete.injEq] at h
    obtain ⟨rfl, -⟩ := h
    exact Nat.ne_of_lt (Nat.lt_of_lt_of_le hby hyw)
  · refine ⟨b, live_after hs hl hb ?_⟩
    rintro x y h rfl; exact hd ⟨y, h⟩

/-- In any run, a piece with a copy keeps one until a box holding it fails or loses it,
whatever the Worker signs, whichever leases it grants and whatever the owner's devices sign. -/
theorem keeps_copy (σ : ℕ → State n) (ℓ : ℕ → Label n)
    (hrun : ∀ t, Step ownerRule (σ t) (ℓ t) (σ (t + 1))) (i : Fin n)
    (h0 : (σ 0).pending = ∅) (hc : HasCopy (σ 0) i) (T : ℕ)
    (hnf : ∀ t < T, ¬ (ℓ t).hits (σ t) i) : HasCopy (σ T) i := by
  have : Inv (σ T) i ∧ HasCopy (σ T) i := by
    induction T with
    | zero => exact ⟨inv_of_no_pending _ h0 i, hc⟩
    | succ T ih =>
        obtain ⟨hi, hcT⟩ := ih (fun t ht => hnf t (by omega))
        have hl := hnf T (by omega)
        exact ⟨step_inv (hrun T) hi hl, step_keeps_copy (hrun T) hi hl hcT⟩
  exact this.2

/-! ### The spare count -/

/-- The pieces with a copy that answers. -/
def copied (s : State n) : Finset (Fin n) :=
  (s.holds.filter (fun p => s.up p.1 = true)).image Prod.snd

theorem mem_copied (s : State n) (i : Fin n) : i ∈ copied s ↔ HasCopy s i := by
  simp only [copied, Finset.mem_image, Finset.mem_filter]
  constructor
  · rintro ⟨⟨b, j⟩, ⟨hh, hu⟩, rfl⟩; exact ⟨b, hu, hh⟩
  · rintro ⟨b, hu, hh⟩; exact ⟨(b, i), ⟨hh, hu⟩, rfl⟩

def spare (k : ℕ) (s : State n) : ℕ := (copied s).card - k

/-- No step but a failure lowers the spare count, whatever the Worker and devices sign. -/
theorem step_spare_mono {k : ℕ} {s s' : State n} {l : Label n} (hs : Step ownerRule s l s')
    (hinv : ∀ i, Inv s i) (hl : ¬ l.isFail) : spare k s ≤ spare k s' := by
  have : (copied s).card ≤ (copied s').card := by
    apply Finset.card_le_card
    intro i hi
    rw [mem_copied] at hi ⊢
    exact step_keeps_copy hs (hinv i) (fun h => hl (Label.isFail_of_hits h)) hi
  unfold spare; omega

/-- And the invariant for every piece is kept by every step that is not a failure. -/
theorem step_inv_all {s s' : State n} {l : Label n} (hs : Step ownerRule s l s')
    (hinv : ∀ i, Inv s i) (hl : ¬ l.isFail) : ∀ i, Inv s' i :=
  fun i => step_inv hs (hinv i) (fun h => hl (Label.isFail_of_hits h))

/-! ### The rules that lose data -/

/-- Runs of labelled steps. -/
inductive Run (rule : State n → BoxId → Fin n → BoxId → Prop) :
    State n → List (Label n) → State n → Prop
  | nil (s : State n) : Run rule s [] s
  | cons {s s' s'' : State n} {l : Label n} {ls : List (Label n)} :
      Step rule s l s' → Run rule s' ls s'' → Run rule s (l :: ls) s''

/-- Two boxes, 1 and 2, each with a whole copy of piece 0; nothing signed yet. -/
def s0 : State 1 :=
  { holds := {(1, 0), (2, 0)}, up := fun _ => true, receipts := ∅, keeps := ∅,
    shown := fun _ => ∅, pending := ∅ }

/-- The Worker signs a receipt naming box 2; box 1 checks box 2's copy against it. The Worker
signs a newer one naming box 1; box 2 checks box 1's copy against it. Both delete. No box
failed and no copy was lost, yet piece 0 has no copy. -/
theorem receipt_rule_loses_piece :
    ∃ s', Run receiptRule s0
      [.sign ⟨0, 2, 1⟩, .check 1 0 2, .sign ⟨0, 1, 2⟩, .check 2 0 1, .delete 1 0 2,
        .delete 2 0 1] s' ∧
      HasCopy s0 0 ∧ ¬ HasCopy s' 0 := by
  refine ⟨_, Run.cons (Step.sign _ _) (Run.cons (Step.check _ 1 0 2 ?_ ?_)
    (Run.cons (Step.sign _ _) (Run.cons (Step.check _ 2 0 1 ?_ ?_)
    (Run.cons (Step.delete _ 1 0 2 ?_) (Run.cons (Step.delete _ 2 0 1 ?_) (Run.nil _)))))),
    ⟨1, rfl, by decide⟩, ?_⟩
  · refine ⟨by decide, ⟨0, 2, 1⟩, by simp [s0], rfl, rfl, ?_⟩
    intro r' hr' _; simp [s0] at hr'; exact Or.inl hr'
  · exact ⟨rfl, by decide⟩
  · refine ⟨by decide, ⟨0, 1, 2⟩, by simp, rfl, rfl, ?_⟩
    intro r' hr' _
    simp [s0] at hr'
    rcases hr' with rfl | rfl
    · exact Or.inl rfl
    · exact Or.inr (by decide)
  · exact ⟨rfl, by decide⟩
  · simp
  · simp
  · rintro ⟨b, -, hb⟩; revert hb; simp [s0]

/-- Owner records with no order: two devices sign at once, one keeping piece 0 on box 2 and
one keeping it on box 1. Each box is given the record that drops it, checks the other's copy,
and deletes. -/
theorem unordered_keeps_lose_piece :
    ∃ s', Run unorderedRule s0
      [.ownerSign {(2, 0)}, .ownerSign {(1, 0)}, .deliver 1 {(2, 0)}, .deliver 2 {(1, 0)},
        .check 1 0 2, .check 2 0 1, .delete 1 0 2, .delete 2 0 1] s' ∧
      HasCopy s0 0 ∧ ¬ HasCopy s' 0 := by
  refine ⟨_, Run.cons (Step.ownerSign _ _) (Run.cons (Step.ownerSign _ _)
    (Run.cons (Step.deliver _ 1 _ ?_) (Run.cons (Step.deliver _ 2 _ ?_)
    (Run.cons (Step.check _ 1 0 2 ?_ ?_) (Run.cons (Step.check _ 2 0 1 ?_ ?_)
    (Run.cons (Step.delete _ 1 0 2 ?_) (Run.cons (Step.delete _ 2 0 1 ?_) (Run.nil _)))))))),
    ⟨1, rfl, by decide⟩, ?_⟩
  · simp
  · simp
  · exact ⟨{(2, 0)}, by simp [Function.update], by decide, by decide⟩
  · exact ⟨rfl, by decide⟩
  · exact ⟨{(1, 0)}, by simp [Function.update], by decide, by decide⟩
  · exact ⟨rfl, by decide⟩
  · simp
  · simp
  · rintro ⟨b, -, hb⟩; revert hb; simp [s0]

/-- With the order, the same two records delete at most one copy: box 2 may not drop for
box 1. -/
theorem ordered_refuses_the_second (s : State 1) : ¬ ownerRule s 2 0 1 := by
  rintro ⟨_, _, _, _, h⟩; exact absurd h (by decide)

end Storage.WorkerAdversary
