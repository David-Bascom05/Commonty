/-!
Who can see a Movies library (docs/design/movies.md, Shared libraries). The code is
`core/movies/core/src/access.rs` (`can_see`, `can_write`, `can_delete`); every device applies it
and the boxes' gate serves a shared library only to its current reader key
(shared-content.md, Who reads and writes), whose holders are exactly these accounts.

- `personal_only_owner`: a person's own library is seen by them alone.
- `shared_iff`: an organisation's library is seen by the organisation and by accounts holding a
  rung on it now, never by a guest.
- `removed_loses`: an account whose rung is taken away no longer sees it.
- `write_sees`, `delete_writes`: the rungs nest: whoever may delete may write, whoever may write
  may see.
-/

namespace Movies.Access

set_option linter.unusedSectionVars false

inductive Rung | read | write | owner
  deriving DecidableEq

def Rung.le : Rung → Rung → Bool
  | .read, _ => true
  | .write, .read => false
  | .write, _ => true
  | .owner, .owner => true
  | .owner, _ => false

inductive Library (Account : Type) where
  | personal (owner : Account)
  | shared (org : Account)

variable {Account : Type} [DecidableEq Account]

/-- The signed access record now: each account's rung, and who is a guest. -/
structure Members (Account : Type) where
  rung : Account → Option Rung
  guest : Account → Bool

def Members.has (m : Members Account) (a : Account) : Option Rung :=
  if m.guest a then none else m.rung a

def canSee (m : Members Account) : Library Account → Account → Bool
  | .personal o, a => decide (a = o)
  | .shared org, a => decide (a = org) || (m.has a).isSome

def canWrite (m : Members Account) : Library Account → Account → Bool
  | .personal o, a => decide (a = o)
  | .shared _, a => match m.has a with
    | some r => Rung.le .write r
    | none => false

def canDelete (m : Members Account) : Library Account → Account → Bool
  | .personal o, a => decide (a = o)
  | .shared _, a => m.has a = some .owner

theorem personal_only_owner (m : Members Account) (o a : Account) :
    canSee m (.personal o) a = true ↔ a = o := by
  simp [canSee]

theorem shared_iff (m : Members Account) (org a : Account) :
    canSee m (.shared org) a = true ↔ a = org ∨ (m.guest a = false ∧ (m.rung a).isSome) := by
  unfold canSee Members.has
  by_cases g : m.guest a <;> simp [g]

theorem guest_never (m : Members Account) (org a : Account) (g : m.guest a = true) (h : a ≠ org) :
    canSee m (.shared org) a = false := by
  simp [canSee, Members.has, g, h]

theorem removed_loses (m : Members Account) (org a : Account) (gone : m.rung a = none) (h : a ≠ org) :
    canSee m (.shared org) a = false := by
  unfold canSee Members.has
  by_cases g : m.guest a <;> simp [g, gone, h]

theorem write_sees (m : Members Account) (L : Library Account) (a : Account) (w : canWrite m L a = true) :
    canSee m L a = true := by
  cases L with
  | personal o => simpa [canWrite, canSee] using w
  | shared org =>
    simp only [canWrite] at w
    cases hr : m.has a with
    | none => rw [hr] at w; cases w
    | some r => simp [canSee, hr]

theorem delete_writes (m : Members Account) (L : Library Account) (a : Account) (d : canDelete m L a = true) :
    canWrite m L a = true := by
  cases L with
  | personal o => simpa [canWrite, canDelete] using d
  | shared org =>
    simp only [canDelete, decide_eq_true_eq] at d
    simp [canWrite, d, Rung.le]

end Movies.Access
