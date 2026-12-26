import Music.Access
/-!
A person's playlists, history, stars and ratings, podcast subscriptions, saved stations and
settings are their own (docs/design/music.md, The library; Threats, T3). The code is
`core/music/core/src/names.rs` (`Personal`, the only maker of those names, and `Library`, whose
names are never under `music/p/`) and the store, which writes a `Personal` name only to the
person's own storage, whichever library the songs are in.

Storage is modelled as the objects each space holds, each with its writer and kind. The device's
operations write to the space their target names: a personal record to the writer's own space,
a library change to the library's space.

- `run_inv`: any run of operations keeps every personal record in its writer's own space.
- `shared_has_none`: a shared library holds no personal record, so no read of a family library,
  by anyone, returns one.
- `read_only_own`: a personal record read from a personal space was written by that space's
  owner, and only that owner can read that space.
-/

namespace Music.Private

set_option linter.unusedSectionVars false

open Music.Access

variable {Account : Type} [DecidableEq Account]

/-- What a record is: one of the person's own, or part of a library. -/
inductive Kind | playlist | history | marks | podcasts | stations | settings | queue | library
  deriving DecidableEq

def Kind.personal : Kind → Bool
  | .library => false
  | _ => true

structure Obj (Account : Type) where
  writer : Account
  kind : Kind

/-- The device's operations. -/
inductive Op (Account : Type) where
  /-- a person saves one of their own records while using library `L` -/
  | own (who : Account) (L : Library Account) (k : Kind) (hk : k.personal = true)
  /-- a person adds, edits or trashes something in library `L` -/
  | change (who : Account) (L : Library Account)

/-- Where an operation writes, and what. -/
def target : Op Account → Library Account × Obj Account
  | .own who _ k _ => (.personal who, ⟨who, k⟩)
  | .change who L => (L, ⟨who, .library⟩)

abbrev Store (Account : Type) := List (Library Account × Obj Account)

def step (s : Store Account) (op : Op Account) : Store Account := target op :: s

def run (s : Store Account) (ops : List (Op Account)) : Store Account := ops.foldl step s

/-- Every personal record is in its writer's own space. -/
def Inv (s : Store Account) : Prop :=
  ∀ p ∈ s, p.2.kind.personal = true → p.1 = .personal p.2.writer

theorem step_inv (s : Store Account) (op : Op Account) (h : Inv s) : Inv (step s op) := by
  intro p hp hk
  rcases List.mem_cons.1 hp with rfl | hp
  · cases op with
    | own who L k _ => rfl
    | change who L => simp [target, Kind.personal] at hk
  · exact h p hp hk

theorem run_inv (s : Store Account) (ops : List (Op Account)) (h : Inv s) : Inv (run s ops) := by
  induction ops generalizing s with
  | nil => exact h
  | cons op ops ih => exact ih _ (step_inv s op h)

theorem shared_has_none (s : Store Account) (h : Inv s) (org : Account) (o : Obj Account)
    (mem : (Library.shared org, o) ∈ s) : o.kind.personal = false := by
  cases hk : o.kind.personal with
  | false => rfl
  | true =>
    have := h _ mem hk
    cases this

theorem read_only_own (m : Members Account) (s : Store Account) (h : Inv s) (owner reader : Account)
    (o : Obj Account) (mem : (Library.personal owner, o) ∈ s) (hk : o.kind.personal = true)
    (reads : canSee m (.personal owner) reader = true) :
    o.writer = owner ∧ reader = owner := by
  have := h _ mem hk
  simp only [Library.personal.injEq] at this
  exact ⟨this.symm, (personal_only_owner m owner reader).1 reads⟩

/-- From the empty store, the whole claim at once. -/
theorem private_from_start (ops : List (Op Account)) : Inv (run ([] : Store Account) ops) :=
  run_inv _ ops (by intro p hp; cases hp)

end Music.Private
