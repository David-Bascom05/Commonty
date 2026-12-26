/-!
Who can see a Music library (docs/design/music.md, Shape and Rights in a shared library). The
code is `core/music/core/src/access.rs` (`can_see`, `can_store`, `can_free`); every device
applies it and the boxes' gate serves a shared library only to its current reader key
(shared-content.md, Who reads and writes), whose holders are exactly these accounts.

- `personal_only_owner`: a person's own library is seen by them alone.
- `shared_iff`: an organisation's library is seen by the organisation and by accounts holding a
  rung on it now, never by a guest (`guest_never`).
- `removed_loses`: an account whose rung is taken away no longer sees it.
- `store_sees`, `free_stores`: the rungs nest: whoever may free may store, whoever may store may
  see.
-/

namespace Music.Access

set_option linter.unusedSectionVars false

inductive Rung | read | write | owner
  deriving DecidableEq

def Rung.atLeastWrite : Rung → Bool
  | .read => false
  | _ => true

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

def canStore (m : Members Account) : Library Account → Account → Bool
  | .personal o, a => decide (a = o)
  | .shared _, a => match m.has a with
    | some r => r.atLeastWrite
    | none => false

def canFree (m : Members Account) : Library Account → Account → Bool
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

theorem store_sees (m : Members Account) (L : Library Account) (a : Account) (w : canStore m L a = true) :
    canSee m L a = true := by
  cases L with
  | personal o => simpa [canStore, canSee] using w
  | shared org =>
    simp only [canStore] at w
    cases hr : m.has a with
    | none => rw [hr] at w; cases w
    | some r => simp [canSee, hr]

theorem free_stores (m : Members Account) (L : Library Account) (a : Account) (d : canFree m L a = true) :
    canStore m L a = true := by
  cases L with
  | personal o => simpa [canStore, canFree] using d
  | shared org =>
    simp only [canFree, decide_eq_true_eq] at d
    simp [canStore, d, Rung.atLeastWrite]

end Music.Access
