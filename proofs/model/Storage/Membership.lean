import Mathlib

/-!
Whom a box serves (storage/net/src/removed.rs `RootGate::member`, server.rs `serves`;
docs/design/storage.md, Placement).

A box serves exactly the current members: the accounts the last read of the users log, checked
whole on the box, holds with a root in force (by storage name), and the owners its own sealed
settings list, but never one it saw removed. Nothing else adds an owner: no Worker, no other box.
A read replaces what the box knows of the members; a removal, once seen, is kept whatever a later
read says.

The log is modelled by what each read gives: `live`, the storage names it holds with a root in
force (a removed account's root is no key at all, so it is not among them), and the removals it
names.

* `serves_iff`: after any run, the box serves `o` exactly when the last read held `o` or its list
  names `o`, and no read ever named `o` removed.
* `write_needs_member`: a write changes an owner's space only when the box serves that owner and
  a signer of theirs signed it.
* `member_write_taken`: and every such write is taken: the box serves all of them.
* `removed_never_served`: once seen removed, never served again, whatever later reads hold.
* `unread_serves_list`: a box that has read nothing serves its list alone (no one, with none).
-/

namespace Storage.Membership

variable {Owner Space Key : Type*} [DecidableEq Owner]

structure Box (Owner Space Key : Type*) where
  /-- the storage names the last read of the log held with a root in force -/
  live : Set Owner
  /-- the owners its sealed settings list: fixed, no step changes it -/
  listed : Set Owner
  /-- the owners a read named removed, at the box's clock when it first saw it -/
  removed : Owner → Option ℕ
  signers : Owner → Set Key
  space : Owner → Option Space

/-- The one test of whom a box serves. -/
def serves (b : Box Owner Space Key) (o : Owner) : Prop :=
  (o ∈ b.live ∨ o ∈ b.listed) ∧ b.removed o = none

inductive Step (Owner Space Key : Type*) where
  /-- a read of the log: the members it holds, and those it names removed; the clock says `t` -/
  | read (live : Set Owner) (gone : Set Owner) (t : ℕ)
  /-- a write to an owner's space, signed by `k` -/
  | write (o : Owner) (s : Space) (k : Key)

open Classical in
noncomputable def apply (b : Box Owner Space Key) : Step Owner Space Key → Box Owner Space Key
  | .read L G t =>
    { b with
      live := L
      removed := fun o =>
        match b.removed o with
        | some s => some s
        | none => if o ∈ G then some t else none }
  | .write o s k =>
    if serves b o ∧ k ∈ b.signers o then
      { b with space := fun o' => if o' = o then some s else b.space o' }
    else b

noncomputable def run (b : Box Owner Space Key) : List (Step Owner Space Key) → Box Owner Space Key
  | [] => b
  | w :: ws => run (apply b w) ws

/-- What the last read held, if any read came: `none` when the run has no read. -/
def lastLive : List (Step Owner Space Key) → Option (Set Owner)
  | [] => none
  | w :: ws =>
    match lastLive ws with
    | some L => some L
    | none =>
      match w with
      | .read L _ _ => some L
      | .write _ _ _ => none

/-- Some read in the run named `o` removed. -/
def namedRemoved (o : Owner) (ws : List (Step Owner Space Key)) : Prop :=
  ∃ L G t, Step.read L G t ∈ ws ∧ o ∈ G

theorem apply_signers (b : Box Owner Space Key) (w : Step Owner Space Key) :
    (apply b w).signers = b.signers := by
  cases w with
  | read L G t => rfl
  | write o s k =>
    simp only [apply]
    split <;> rfl

theorem apply_removed_kept (b : Box Owner Space Key) (o : Owner) (s : ℕ)
    (h : b.removed o = some s) (w : Step Owner Space Key) : (apply b w).removed o = some s := by
  cases w with
  | read L G t => simp [apply, h]
  | write o' sp k =>
    simp only [apply]
    split <;> simp_all

theorem run_removed_kept (b : Box Owner Space Key) (o : Owner) (s : ℕ)
    (h : b.removed o = some s) (ws : List (Step Owner Space Key)) :
    (run b ws).removed o = some s := by
  induction ws generalizing b with
  | nil => exact h
  | cons w ws ih => exact ih _ (apply_removed_kept b o s h w)

theorem run_listed (b : Box Owner Space Key) (ws : List (Step Owner Space Key)) :
    (run b ws).listed = b.listed := by
  induction ws generalizing b with
  | nil => rfl
  | cons w ws ih =>
    simp only [run]
    rw [ih]
    cases w with
    | read L G t => rfl
    | write o s k =>
      simp only [apply]
      split <;> rfl

theorem run_live (b : Box Owner Space Key) (ws : List (Step Owner Space Key)) :
    (run b ws).live = (lastLive ws).getD b.live := by
  induction ws generalizing b with
  | nil => rfl
  | cons w ws ih =>
    simp only [run, lastLive]
    rw [ih]
    cases h : lastLive ws with
    | some L => rfl
    | none =>
      cases w with
      | read L G t => simp [apply]
      | write o s k =>
        simp only [apply, Option.getD_none]
        split <;> rfl

omit [DecidableEq Owner] in
theorem namedRemoved_read (o : Owner) (L G : Set Owner) (t : ℕ) (ws : List (Step Owner Space Key)) :
    namedRemoved o (.read L G t :: ws) ↔ o ∈ G ∨ namedRemoved o ws := by
  constructor
  · rintro ⟨L', G', t', hm, ho⟩
    rcases List.mem_cons.mp hm with he | hm
    · cases he; exact Or.inl ho
    · exact Or.inr ⟨L', G', t', hm, ho⟩
  · rintro (ho | ⟨L', G', t', hm, ho⟩)
    · exact ⟨L, G, t, List.mem_cons_self .., ho⟩
    · exact ⟨L', G', t', List.mem_cons_of_mem _ hm, ho⟩

omit [DecidableEq Owner] in
theorem namedRemoved_write (o o' : Owner) (sp : Space) (k : Key) (ws : List (Step Owner Space Key)) :
    namedRemoved o (.write o' sp k :: ws) ↔ namedRemoved o ws := by
  constructor
  · rintro ⟨L', G', t', hm, ho⟩
    rcases List.mem_cons.mp hm with he | hm
    · cases he
    · exact ⟨L', G', t', hm, ho⟩
  · rintro ⟨L', G', t', hm, ho⟩
    exact ⟨L', G', t', List.mem_cons_of_mem _ hm, ho⟩

theorem run_removed_none (b : Box Owner Space Key) (o : Owner)
    (ws : List (Step Owner Space Key)) :
    (run b ws).removed o = none ↔ b.removed o = none ∧ ¬ namedRemoved o ws := by
  induction ws generalizing b with
  | nil =>
    simp only [run]
    constructor
    · intro h; exact ⟨h, fun ⟨_, _, _, hm, _⟩ => by simp at hm⟩
    · exact fun h => h.1
  | cons w ws ih =>
    simp only [run]
    rw [ih]
    cases w with
    | read L G t =>
      rw [namedRemoved_read]
      cases hb : b.removed o with
      | some s => simp [apply, hb]
      | none =>
        by_cases hG : o ∈ G
        · simp [apply, hb, hG]
        · simp [apply, hb, hG]
    | write o' sp k =>
      rw [namedRemoved_write]
      have hr : (apply b (.write o' sp k)).removed = b.removed := by
        simp only [apply]; split <;> rfl
      rw [hr]

/-- After any run from a box that has read nothing and seen no removal, it serves `o` exactly
when the last read held `o` or its list names `o`, and no read ever named `o` removed. -/
theorem serves_iff (b : Box Owner Space Key) (hb : b.live = ∅) (hr : ∀ o, b.removed o = none)
    (ws : List (Step Owner Space Key)) (o : Owner) :
    serves (run b ws) o ↔
      ((∃ L, lastLive ws = some L ∧ o ∈ L) ∨ o ∈ b.listed) ∧ ¬ namedRemoved o ws := by
  unfold serves
  rw [run_live, run_listed, run_removed_none]
  simp only [hr, true_and]
  cases h : lastLive ws with
  | none => simp [hb]
  | some L => simp

/-- A box that has read nothing serves its list alone: with none, no one. -/
theorem unread_serves_list (b : Box Owner Space Key) (hb : b.live = ∅)
    (ws : List (Step Owner Space Key)) (hn : lastLive ws = none) (o : Owner)
    (hs : serves (run b ws) o) : o ∈ b.listed := by
  unfold serves at hs
  rw [run_live, run_listed, hn] at hs
  simpa [hb] using hs.1

/-- A write changes a space only of an owner the box serves, signed by one of its signers. -/
theorem write_needs_member (b : Box Owner Space Key) (o o' : Owner) (s : Space) (k : Key)
    (hchg : (apply b (.write o s k)).space o' ≠ b.space o') :
    o' = o ∧ serves b o ∧ k ∈ b.signers o := by
  simp only [apply] at hchg
  split at hchg
  · rename_i hc
    by_cases ho : o' = o
    · exact ⟨ho, hc.1, hc.2⟩
    · simp [ho] at hchg
  · exact absurd rfl hchg

/-- Every member's signed write is taken: none the box serves is refused. -/
theorem member_write_taken (b : Box Owner Space Key) (o : Owner) (s : Space) (k : Key)
    (hs : serves b o) (hk : k ∈ b.signers o) :
    (apply b (.write o s k)).space o = some s := by
  simp [apply, hs, hk]

/-- Once seen removed, never served again, whatever later reads hold. -/
theorem removed_never_served (b : Box Owner Space Key) (o : Owner) (t : ℕ)
    (h : b.removed o = some t) (ws : List (Step Owner Space Key)) :
    ¬ serves (run b ws) o := by
  unfold serves
  rw [run_removed_kept b o t h ws]
  simp

end Storage.Membership

/-!
The root gate is finer grained than the account-level membership abstraction
above. Its negative `(storage, root)` facts must survive replacement of cached
or held positive tables, including a restart between individual durable writes.
This model deliberately permits arbitrary later positive tables: freshness or
honesty of the table producer is not an assumption of retired-root exclusion.
It assumes a recorded negative fact survives IO/restart; atomic files/DO storage
and signature verification are outside this model.
-/
namespace Storage.Membership.RootGate

variable {Owner Root : Type*}

structure Knowledge (Owner Root : Type*) where
  held : Owner → Option Root
  cached : Option (Owner → Option Root)
  gone : Set (Owner × Root)

def effective (k : Knowledge Owner Root) : Owner → Option Root := k.cached.getD k.held

def live (k : Knowledge Owner Root) (zero : Root) (o : Owner) (r : Root) : Prop :=
  effective k o = some r ∧ r ≠ zero ∧ (o, r) ∉ k.gone

def member (k : Knowledge Owner Root) (zero : Root) (o : Owner) : Prop :=
  ∃ r, live k zero o r

def retiredBy (k : Knowledge Owner Root) (next : Owner → Option Root) : Set (Owner × Root) :=
  { p | k.held p.1 = some p.2 ∧ ∃ r, next p.1 = some r ∧ r ≠ p.2 }

def publish (k : Knowledge Owner Root) (next : Owner → Option Root) : Knowledge Owner Root :=
  { held := next, cached := some next, gone := k.gone ∪ retiredBy k next }

inductive Event (Owner Root : Type*) where
  | table (next : Owner → Option Root)
  /-- The negative row reaches durable storage before the positive replacement. -/
  | retire (owner : Owner) (root : Root)
  | restart
  | unreadable

def step (k : Knowledge Owner Root) : Event Owner Root → Knowledge Owner Root
  | .table next => publish k next
  | .retire o r => { k with gone := insert (o, r) k.gone }
  | .restart => { k with cached := none }
  | .unreadable => k

def run (k : Knowledge Owner Root) : List (Event Owner Root) → Knowledge Owner Root
  | [] => k
  | e :: es => run (step k e) es

theorem gone_step (k : Knowledge Owner Root) (p : Owner × Root) (e : Event Owner Root)
    (h : p ∈ k.gone) : p ∈ (step k e).gone := by
  cases e <;> simp_all [step, publish]

theorem gone_run (k : Knowledge Owner Root) (p : Owner × Root) (events : List (Event Owner Root))
    (h : p ∈ k.gone) : p ∈ (run k events).gone := by
  induction events generalizing k with
  | nil => exact h
  | cons e es ih => exact ih (step k e) (gone_step k p e h)

/-- Once retired, this exact root can never confer membership again, including
    arbitrary stale tables, unreadability, and any number of restarts. -/
theorem retired_never_live (k : Knowledge Owner Root) (zero : Root) (o : Owner) (r : Root)
    (h : (o, r) ∈ k.gone) (events : List (Event Owner Root)) :
    ¬ live (run k events) zero o r := by
  intro admits
  exact admits.2.2 (gone_run k (o, r) events h)

/-- The crash boundary does not require the held positive row to have changed. -/
theorem negative_write_suffices (k : Knowledge Owner Root) (zero : Root) (o : Owner) (r : Root)
    (events : List (Event Owner Root)) :
    ¬ live (run (step k (.retire o r)) events) zero o r := by
  apply retired_never_live
  simp [step]

/-- Reading a different root records the displaced root as retired. -/
theorem replacement_retires (k : Knowledge Owner Root) (next : Owner → Option Root)
    (o : Owner) (old current : Root) (held : k.held o = some old)
    (fresh : next o = some current) (different : current ≠ old) :
    (o, old) ∈ (publish k next).gone := by
  right
  exact ⟨held, current, fresh, different⟩

/-- A cached or provisional positive root cannot override its negative fact. -/
theorem gone_current_not_member (k : Knowledge Owner Root) (zero : Root) (o : Owner) (r : Root)
    (current : effective k o = some r) (gone : (o, r) ∈ k.gone) : ¬ member k zero o := by
  rintro ⟨candidate, hc⟩
  have same : candidate = r := by simpa [current] using hc.1.symm
  subst candidate
  exact hc.2.2 gone

theorem stale_table_not_member (k : Knowledge Owner Root) (zero : Root) (o : Owner) (r : Root)
    (next : Owner → Option Root) (gone : (o, r) ∈ k.gone) (stale : next o = some r) :
    ¬ member (publish k next) zero o := by
  apply gone_current_not_member (publish k next) zero o r
  · simpa [effective, publish] using stale
  · exact Or.inl gone

theorem provisional_not_member (k : Knowledge Owner Root) (zero : Root) (o : Owner) (r : Root)
    (gone : (o, r) ∈ k.gone) (held : k.held o = some r) :
    ¬ member (step k .restart) zero o := by
  apply gone_current_not_member (step k .restart) zero o r
  · simpa [step, effective] using held
  · exact gone
end Storage.Membership.RootGate
