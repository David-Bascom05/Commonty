import Music.Access
/-!
Who may add, edit and delete in a shared library (docs/design/music.md, Rights in a shared
library; Threats, T4). The code is `core/music/core/src/rights.rs` (`holds`, `may`, `actions`,
`fold`): every device folds a track's signed versions by the same rule, taking a version only
from a writer who held every right its change needs at the record position it names.

- `fold_taken_wrote`: whatever version the fold ends on is one of those given, and its writer
  stood with Write and a role (never a guest) at its position.
- `revoked_at_ingest_no_change`, `misplaced_no_change`: rights are checked at the position the
  version names and at the one storage recorded when it took the version in; a writer whose right
  was gone by then, or a named position after that one or before the last version taken, changes
  nothing, so naming an old position does not help a revoked writer.
- `no_write_no_change`: a version from a writer without Write, without a role, or a guest,
  changes nothing.
- `managers_may`: owners and admins with Write may every change, whatever the rights say.
- `default_member`: under the default rights, a member with Write may add and nothing else.
- `named_only`: a right given to named members is held by a member only if named.
-/

namespace Music.Rights

set_option linter.unusedSectionVars false

open Music.Access

inductive Role | owner | admin | member | guest
  deriving DecidableEq

inductive Holders (Account : Type) where
  | managers
  | everyone
  | named (who : Account → Bool)

structure Rights (Account : Type) where
  add : Holders Account
  edit : Holders Account
  delete : Holders Account

def Rights.default {Account : Type} : Rights Account := ⟨.everyone, .managers, .managers⟩

inductive Action | add | edit | trash | restore
  deriving DecidableEq

structure Standing (Account : Type) where
  role : Option Role
  rung : Option Rung
  rights : Rights Account

variable {Account Body : Type}

def writes : Option Rung → Bool
  | some r => r.atLeastWrite
  | none => false

def holds (h : Holders Account) (who : Account) : Role → Bool
  | .owner => true
  | .admin => true
  | .guest => false
  | .member => match h with
    | .managers => false
    | .everyone => true
    | .named s => s who

def Rights.of (r : Rights Account) : Action → Holders Account
  | .add => r.add
  | .edit => r.edit
  | .trash => r.delete
  | .restore => r.delete

def may (a : Action) (who : Account) (s : Standing Account) : Bool :=
  match s.role with
  | none => false
  | some role => writes s.rung && holds (s.rights.of a) who role

/-- The changes a version makes after the one before it (none: no version yet). -/
def actions : Option Bool → Bool → List Action
  | none, false => [.add]
  | none, true => [.add, .trash]
  | some false, false => [.edit]
  | some true, true => [.edit]
  | some false, true => [.trash]
  | some true, false => [.restore]

structure Version (Account Body : Type) where
  writer : Account
  position : Nat
  /-- the record position storage recorded when it took the version in, not the writer's claim -/
  ingested : Nat
  trashed : Bool
  body : Body

/-- The named position is not after the ingest one, nor before the last version taken. -/
def placed (cur : Option (Version Account Body)) (v : Version Account Body) : Bool :=
  decide (v.position ≤ v.ingested) && decide ((cur.map (·.position)).getD 0 ≤ v.position)

def allowed (st : Account → Nat → Standing Account) (cur : Option (Version Account Body))
    (v : Version Account Body) : Bool :=
  placed cur v && (actions (cur.map (·.trashed)) v.trashed).all
    (fun a => may a v.writer (st v.writer v.position) && may a v.writer (st v.writer v.ingested))

def step (st : Account → Nat → Standing Account) (cur : Option (Version Account Body))
    (v : Version Account Body) : Option (Version Account Body) :=
  if allowed st cur v then some v else cur

def fold (st : Account → Nat → Standing Account) (vs : List (Version Account Body)) :
    Option (Version Account Body) :=
  vs.foldl (step st) none

/-- A writer who could write at all: a role that is not a guest's, and Write. -/
def CanWrite (s : Standing Account) : Prop :=
  writes s.rung = true ∧ ∃ r, s.role = some r ∧ r ≠ .guest

theorem actions_ne_nil (p : Option Bool) (t : Bool) : actions p t ≠ [] := by
  cases p with
  | none => cases t <;> simp [actions]
  | some b => cases b <;> cases t <;> simp [actions]

theorem may_can_write (a : Action) (who : Account) (s : Standing Account)
    (h : may a who s = true) : CanWrite s := by
  unfold may at h
  cases hr : s.role with
  | none => rw [hr] at h; cases h
  | some role =>
    rw [hr] at h
    simp only [Bool.and_eq_true] at h
    refine ⟨h.1, role, hr, ?_⟩
    intro hg
    subst hg
    simp [holds] at h

theorem allowed_can_write (st : Account → Nat → Standing Account) (cur : Option (Version Account Body))
    (v : Version Account Body) (h : allowed st cur v = true) :
    CanWrite (st v.writer v.position) ∧ CanWrite (st v.writer v.ingested) := by
  unfold allowed at h
  have hne := actions_ne_nil (cur.map (·.trashed)) v.trashed
  obtain ⟨a, as, he⟩ := List.exists_cons_of_ne_nil hne
  rw [he] at h
  simp only [List.all_cons, Bool.and_eq_true] at h
  exact ⟨may_can_write a v.writer _ h.2.1.1, may_can_write a v.writer _ h.2.1.2⟩

theorem allowed_placed (st : Account → Nat → Standing Account) (cur : Option (Version Account Body))
    (v : Version Account Body) (h : allowed st cur v = true) : placed cur v = true := by
  unfold allowed at h
  simp only [Bool.and_eq_true] at h
  exact h.1

/-- The invariant of the fold: none yet, or one of the versions seen, whose writer could write. -/
def Good (st : Account → Nat → Standing Account) (seen : List (Version Account Body))
    (cur : Option (Version Account Body)) : Prop :=
  ∀ v, cur = some v → v ∈ seen ∧ CanWrite (st v.writer v.position)

theorem foldl_good (st : Account → Nat → Standing Account) (seen vs : List (Version Account Body))
    (cur : Option (Version Account Body)) (h : Good st seen cur) :
    Good st (seen ++ vs) (vs.foldl (step st) cur) := by
  induction vs generalizing seen cur with
  | nil => simpa using h
  | cons v vs ih =>
    have h' : Good st (seen ++ [v]) (step st cur v) := by
      intro w hw
      unfold step at hw
      split at hw
      · rename_i ha
        cases hw
        exact ⟨by simp, (allowed_can_write st cur v ha).1⟩
      · obtain ⟨m, c⟩ := h w hw
        exact ⟨by simp [m], c⟩
    have := ih (seen ++ [v]) (step st cur v) h'
    simpa using this

theorem fold_taken_wrote (st : Account → Nat → Standing Account) (vs : List (Version Account Body))
    (v : Version Account Body) (h : fold st vs = some v) :
    v ∈ vs ∧ CanWrite (st v.writer v.position) := by
  have := foldl_good st [] vs none (by intro w hw; cases hw)
  simpa using this v h

theorem no_write_no_change (st : Account → Nat → Standing Account) (cur : Option (Version Account Body))
    (v : Version Account Body) (h : ¬ CanWrite (st v.writer v.position)) : step st cur v = cur := by
  unfold step
  split
  · rename_i ha
    exact absurd (allowed_can_write st cur v ha).1 h
  · rfl

theorem guest_no_change (st : Account → Nat → Standing Account) (cur : Option (Version Account Body))
    (v : Version Account Body) (g : (st v.writer v.position).role = some .guest) : step st cur v = cur := by
  apply no_write_no_change
  rintro ⟨_, r, hr, hne⟩
  rw [g] at hr
  cases hr
  exact hne rfl

/-- A writer whose right was gone when storage took the version in changes nothing, whatever
older position they name. -/
theorem revoked_at_ingest_no_change (st : Account → Nat → Standing Account)
    (cur : Option (Version Account Body)) (v : Version Account Body)
    (h : ¬ CanWrite (st v.writer v.ingested)) : step st cur v = cur := by
  unfold step
  split
  · rename_i ha
    exact absurd (allowed_can_write st cur v ha).2 h
  · rfl

/-- A version naming a position after its ingest one, or before the last version taken,
changes nothing. -/
theorem misplaced_no_change (st : Account → Nat → Standing Account)
    (cur : Option (Version Account Body)) (v : Version Account Body)
    (h : v.ingested < v.position ∨ v.position < (cur.map (·.position)).getD 0) : step st cur v = cur := by
  unfold step
  split
  · rename_i ha
    have hp := allowed_placed st cur v ha
    simp only [placed, Bool.and_eq_true, decide_eq_true_eq] at hp
    omega
  · rfl

theorem managers_may (a : Action) (who : Account) (s : Standing Account)
    (hw : writes s.rung = true) (hr : s.role = some .owner ∨ s.role = some .admin) :
    may a who s = true := by
  unfold may
  rcases hr with hr | hr <;> rw [hr] <;> simp [hw, holds]

theorem default_member (who : Account) (rung : Option Rung) (hw : writes rung = true) (a : Action) :
    may a who ⟨some .member, rung, Rights.default⟩ = true ↔ a = .add := by
  cases a <;> simp [may, hw, holds, Rights.of, Rights.default]

theorem named_only (a : Action) (who : Account) (s : Standing Account) (sel : Account → Bool)
    (hm : s.role = some .member) (hn : s.rights.of a = .named sel) :
    may a who s = true → sel who = true := by
  unfold may
  rw [hm, hn]
  simp only [holds, Bool.and_eq_true]
  exact fun h => h.2

end Music.Rights
