import Movies.Access
/-!
Progress is private to each person (docs/design/movies.md, Progress, ratings and Continue
watching). The code is `core/movies/core/src/progress.rs` (`personal`, the only maker of a
progress record's name) and the store, which writes such a name only to the person's own
storage, whatever library the title is in.

Storage is modelled as the objects each space holds, each with its writer and kind. The device's
operations write to the space their target names: a progress save to the saver's own space, a
library change to the library's space.

- `run_inv`: any run of operations keeps every progress record in its writer's own space.
- `shared_has_none`: a shared library holds no progress record, so no read of it, by anyone,
  returns one.
- `read_only_own`: a progress record read from a personal space was written by that space's
  owner, and only that owner can read that space: no one reads another person's progress.
-/

namespace Movies.Progress

set_option linter.unusedSectionVars false

open Movies.Access

variable {Account Title : Type} [DecidableEq Account]

inductive Kind | progress | entry
  deriving DecidableEq

structure Obj (Account : Type) where
  writer : Account
  kind : Kind

/-- The device's operations. -/
inductive Op (Account Title : Type) where
  /-- a person saves where they stopped in a title of library `L` -/
  | save (who : Account) (L : Library Account) (t : Title)
  /-- a person adds, fixes or removes something in library `L` -/
  | change (who : Account) (L : Library Account)

/-- Where an operation writes, and what. -/
def target : Op Account Title → Library Account × Obj Account
  | .save who _ _ => (.personal who, ⟨who, .progress⟩)
  | .change who L => (L, ⟨who, .entry⟩)

abbrev Store (Account : Type) := List (Library Account × Obj Account)

def step (s : Store Account) (op : Op Account Title) : Store Account := target op :: s

def run (s : Store Account) (ops : List (Op Account Title)) : Store Account := ops.foldl step s

/-- Every progress record is in its writer's own space. -/
def Inv (s : Store Account) : Prop :=
  ∀ p ∈ s, p.2.kind = .progress → p.1 = .personal p.2.writer

theorem step_inv (s : Store Account) (op : Op Account Title) (h : Inv s) : Inv (step s op) := by
  intro p hp hk
  rcases List.mem_cons.1 hp with rfl | hp
  · cases op with
    | save who L t => rfl
    | change who L => simp [target] at hk
  · exact h p hp hk

theorem run_inv (s : Store Account) (ops : List (Op Account Title)) (h : Inv s) : Inv (run s ops) := by
  induction ops generalizing s with
  | nil => exact h
  | cons op ops ih => exact ih _ (step_inv s op h)

theorem shared_has_none (s : Store Account) (h : Inv s) (org : Account) (o : Obj Account)
    (mem : (Library.shared org, o) ∈ s) : o.kind ≠ .progress := by
  intro hk
  have := h _ mem hk
  cases this

theorem read_only_own (m : Members Account) (s : Store Account) (h : Inv s) (owner reader : Account)
    (o : Obj Account) (mem : (Library.personal owner, o) ∈ s) (hk : o.kind = .progress)
    (reads : canSee m (.personal owner) reader = true) :
    o.writer = owner ∧ reader = owner := by
  have := h _ mem hk
  simp only [Library.personal.injEq] at this
  exact ⟨this.symm, (personal_only_owner m owner reader).1 reads⟩

/-- From the empty store, the whole claim at once. -/
theorem private_from_start (ops : List (Op Account Title)) : Inv (run ([] : Store Account) ops) :=
  run_inv _ ops (by intro p hp; cases hp)

end Movies.Progress
