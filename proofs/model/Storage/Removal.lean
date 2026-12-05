import Mathlib

/-!
A member an admin removed (storage/net/src/removed.rs; docs/design/storage.md, Removing a member).

A box serves owners on its list. It reads the users log, checked whole, and takes as removed the
owners the log names (the roots of removed accounts): it notes each the first time, at its own
clock, and never forgets one. From then on nothing is written to that owner's space; once the
grace has passed since the box first saw the removal, the box erases the owner's space, and
nothing else.

The log is modelled by what it names at each read (`learn L t`): a checked log only grows and
never takes a removal back, but the box does not rely on that, it keeps what it saw. A member is
an owner no read ever names.

* `removed_kept`: once removed at `s`, still removed at `s` after any run of steps.
* `removed_refuses`: a removed owner's space changes only by its erasure.
* `erase_needs_grace`: a space is erased only for an owner removed at `s`, at `t ≥ s + grace`.
* `member_untouched`: an owner no read names: every step leaves its space as a write signed by
  one of its signers leaves it; a run with no such write leaves it exactly as it was, whatever
  other owners were removed or erased.
-/

namespace Storage.Removal

variable {Owner Space Key : Type*} [DecidableEq Owner]

structure Box (Owner Space Key : Type*) where
  served : Owner → Prop
  signers : Owner → Set Key
  /-- when the box first saw the owner removed -/
  removed : Owner → Option ℕ
  /-- the owner's space; `none` once erased -/
  space : Owner → Option Space

inductive Step (Owner Space Key : Type*) where
  /-- the box read the log: it names these owners removed; its clock says `t` -/
  | learn (named : Set Owner) (t : ℕ)
  /-- the box erases this owner's space if its grace has passed at `t` -/
  | erase (o : Owner) (t : ℕ)
  /-- a write to an owner's space, signed by `k` -/
  | write (o : Owner) (s : Space) (k : Key)

open Classical in
noncomputable def apply (grace : ℕ) (b : Box Owner Space Key) : Step Owner Space Key → Box Owner Space Key
  | .learn L t =>
    { b with removed := fun o =>
        match b.removed o with
        | some s => some s
        | none => if o ∈ L ∧ b.served o then some t else none }
  | .erase o t =>
    match b.removed o with
    | some s =>
      if s + grace ≤ t then { b with space := fun o' => if o' = o then none else b.space o' } else b
    | none => b
  | .write o s k =>
    if b.served o ∧ b.removed o = none ∧ k ∈ b.signers o then
      { b with space := fun o' => if o' = o then some s else b.space o' }
    else b

noncomputable def run (grace : ℕ) (b : Box Owner Space Key) : List (Step Owner Space Key) → Box Owner Space Key
  | [] => b
  | w :: ws => run grace (apply grace b w) ws

theorem apply_removed_kept (grace : ℕ) (b : Box Owner Space Key) (o : Owner) (s : ℕ)
    (h : b.removed o = some s) (w : Step Owner Space Key) : (apply grace b w).removed o = some s := by
  cases w with
  | learn L t => simp [apply, h]
  | erase o' t =>
    simp only [apply]
    split <;> (try split) <;> simp_all
  | write o' sp k =>
    simp only [apply]
    split <;> simp_all

/-- A removal, once seen, stays, with the time it was first seen. -/
theorem removed_kept (grace : ℕ) (b : Box Owner Space Key) (o : Owner) (s : ℕ)
    (h : b.removed o = some s) (ws : List (Step Owner Space Key)) :
    (run grace b ws).removed o = some s := by
  induction ws generalizing b with
  | nil => exact h
  | cons w ws ih => exact ih _ (apply_removed_kept grace b o s h w)

/-- A removed owner's space is changed by no write: only an erasure touches it. -/
theorem removed_refuses (grace : ℕ) (b : Box Owner Space Key) (o : Owner) (s : ℕ)
    (h : b.removed o = some s) (sp : Space) (k : Key) :
    (apply grace b (.write o sp k)).space = b.space := by
  simp [apply, h]

/-- An erasure changes a space only of an owner removed at `s`, and only at `t ≥ s + grace`. -/
theorem erase_needs_grace (grace : ℕ) (b : Box Owner Space Key) (o o' : Owner) (t : ℕ)
    (hchg : (apply grace b (.erase o t)).space o' ≠ b.space o') :
    o' = o ∧ ∃ s, b.removed o = some s ∧ s + grace ≤ t := by
  simp only [apply] at hchg
  split at hchg
  · rename_i s hs
    split at hchg
    · rename_i hg
      by_cases ho : o' = o
      · exact ⟨ho, s, hs, hg⟩
      · simp [ho] at hchg
    · exact absurd rfl hchg
  · exact absurd rfl hchg

/-- No read names `a`: one step leaves `a` unremoved, and its space as it was unless the step
is a write to `a`'s space signed by one of `a`'s signers. -/
theorem apply_member (grace : ℕ) (b : Box Owner Space Key) (a : Owner) (ha : b.removed a = none)
    (w : Step Owner Space Key) (hw : ∀ L t, w = .learn L t → a ∉ L)
    (hsig : ∀ sp k, w = .write a sp k → k ∉ b.signers a) :
    (apply grace b w).removed a = none ∧ (apply grace b w).space a = b.space a ∧
      (apply grace b w).signers = b.signers := by
  cases w with
  | learn L t =>
    have := hw L t rfl
    simp [apply, ha, this]
  | erase o t =>
    simp only [apply]
    split
    · rename_i s hs
      split
      · have hoa : a ≠ o := by rintro rfl; simp [ha] at hs
        simp [ha, hoa]
      · exact ⟨ha, rfl, rfl⟩
    · exact ⟨ha, rfl, rfl⟩
  | write o sp k =>
    simp only [apply]
    split
    · rename_i hc
      have hoa : a ≠ o := by
        rintro rfl
        exact hsig sp k rfl hc.2.2
      simp [ha, hoa]
    · exact ⟨ha, rfl, rfl⟩

/-- A member stays whole: when no read of the log names owner `a` and no write to `a`'s space
is signed by one of `a`'s signers, any run of steps (other owners learned removed, their spaces
erased, any writes) leaves `a` unremoved and its space exactly as it was. -/
theorem member_untouched (grace : ℕ) (b : Box Owner Space Key) (a : Owner)
    (ha : b.removed a = none) (ws : List (Step Owner Space Key))
    (hlearn : ∀ w ∈ ws, ∀ L t, w = .learn L t → a ∉ L)
    (hwrite : ∀ w ∈ ws, ∀ sp k, w = .write a sp k → k ∉ b.signers a) :
    (run grace b ws).removed a = none ∧ (run grace b ws).space a = b.space a := by
  induction ws generalizing b with
  | nil => exact ⟨ha, rfl⟩
  | cons w ws ih =>
    obtain ⟨h1, h2, h3⟩ := apply_member grace b a ha w (hlearn w (by simp))
      (hwrite w (by simp))
    have := ih (apply grace b w) h1 (fun w' hw' => hlearn w' (by simp [hw']))
      (fun w' hw' sp k he => by rw [h3]; exact hwrite w' (by simp [hw']) sp k he)
    exact ⟨this.1, this.2.trans h2⟩

end Storage.Removal
