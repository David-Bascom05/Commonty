import Mathlib

/-!
Boxes with no fixed owner (storage/net/src/server.rs): owners isolated.

A box keeps many owners' records, each owner's in its own space. A write names the owner whose
space it is for and is signed; the box takes it only if the signer is one of that owner's signers
(its root, or a device its account lists), and only an owner's signer changes who its signers
are (an account link). Join requests, outside every space, are not records of any owner.

* `isolated`: whatever any run of writes and account changes signed by keys that are not owner
  A's signers does, owner A's records and signers are exactly as they were. In particular
  nothing owner B (its root, its devices) signs changes a record of A, as long as B's keys are
  not among A's signers.
-/

namespace Storage.Owners

variable {Owner Name Rec Key : Type*} [DecidableEq Owner] [DecidableEq Name]

structure Box (Owner Name Rec Key : Type*) where
  records : Owner → Name → Option Rec
  signers : Owner → Set Key

inductive Write (Owner Name Rec Key : Type*) where
  /-- a record put (or removed, `none`) in an owner's space -/
  | put (owner : Owner) (name : Name) (rec : Option Rec) (by_ : Key)
  /-- the owner's account moved on: its signers are now `s` -/
  | account (owner : Owner) (s : Set Key) (by_ : Key)

def Write.signer : Write Owner Name Rec Key → Key
  | .put _ _ _ k => k
  | .account _ _ k => k

open Classical in
noncomputable def apply (b : Box Owner Name Rec Key) : Write Owner Name Rec Key → Box Owner Name Rec Key
  | .put o n r k =>
    if k ∈ b.signers o then
      { b with records := fun o' n' => if o' = o ∧ n' = n then r else b.records o' n' }
    else b
  | .account o s k =>
    if k ∈ b.signers o then { b with signers := fun o' => if o' = o then s else b.signers o' }
    else b

noncomputable def runAll (b : Box Owner Name Rec Key) : List (Write Owner Name Rec Key) → Box Owner Name Rec Key
  | [] => b
  | w :: ws => runAll (apply b w) ws

theorem apply_isolated (b : Box Owner Name Rec Key) (a : Owner) (w : Write Owner Name Rec Key)
    (hw : w.signer ∉ b.signers a) :
    (apply b w).records a = b.records a ∧ (apply b w).signers a = b.signers a := by
  cases w with
  | put o n r k =>
    simp only [Write.signer] at hw
    by_cases hk : k ∈ b.signers o
    · have hoa : o ≠ a := by rintro rfl; exact hw hk
      simp only [apply, hk, ite_true]
      refine ⟨?_, by trivial⟩
      funext n'
      simp [Ne.symm hoa]
    · simp [apply, hk]
  | account o s k =>
    simp only [Write.signer] at hw
    by_cases hk : k ∈ b.signers o
    · have hoa : o ≠ a := by rintro rfl; exact hw hk
      simp [apply, hk, Ne.symm hoa]
    · simp [apply, hk]

/-- Owners isolated: writes signed by keys that are not among owner A's signers leave A's
records and A's signers as they were, in any order and any number. -/
theorem isolated (b : Box Owner Name Rec Key) (a : Owner) (ws : List (Write Owner Name Rec Key))
    (hws : ∀ w ∈ ws, w.signer ∉ b.signers a) :
    (runAll b ws).records a = b.records a ∧ (runAll b ws).signers a = b.signers a := by
  induction ws generalizing b with
  | nil => exact ⟨rfl, rfl⟩
  | cons w ws ih =>
    have h1 := apply_isolated b a w (hws w (by simp))
    have h2 := ih (apply b w) (by
      intro w' hw'
      rw [h1.2]
      exact hws w' (by simp [hw']))
    exact ⟨h2.1.trans h1.1, h2.2.trans h1.2⟩

/-- The same for one other owner: B's root and devices are not A's signers, so nothing B signs
changes A's records. -/
theorem other_owner_changes_nothing (b : Box Owner Name Rec Key) (a : Owner) (bKeys : Set Key)
    (disjoint : ∀ k ∈ bKeys, k ∉ b.signers a) (ws : List (Write Owner Name Rec Key))
    (signedByB : ∀ w ∈ ws, w.signer ∈ bKeys) :
    (runAll b ws).records a = b.records a :=
  (isolated b a ws (fun w hw => disjoint _ (signedByB w hw))).1

end Storage.Owners
