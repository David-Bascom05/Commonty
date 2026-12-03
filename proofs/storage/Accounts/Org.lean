import Mathlib

/-!
accounts.md "What is proved", item 8: a guest can read and never change anything; someone who
left an organisation cannot open what it writes after they left.

The organisation as `accounts-core`'s `org::act` runs it. Keys are modelled abstractly by key
epochs: whenever someone leaves or is removed the epoch moves on, and after every change the
members of that moment are given the current epoch's keys (MLS does the handing out; `got`
records every hand-out). Data written at an epoch is readable with that epoch's keys only.

Adversary: anyone may send any request, in any order, as often as they like (a run is any
list of (signer, request) pairs); a request counts as its signer's, since nobody can sign for
another key.

* `guest_changes_nothing`: a request signed by a guest, other than leaving, changes nothing.
* `guest_never_writes`: a guest may not write.
* `guest_can_read`: a guest can read.
* `left_cannot_open`: once someone has left (or been removed), the epoch is past every epoch
  they were ever given, it never goes back, and until they are added again they are given no
  keys at all: nothing written after they left opens with keys they hold.
-/

set_option linter.unusedSectionVars false
set_option linter.unusedTactic false

namespace Accounts.Organisation

inductive Role where
  | owner | admin | member | guest
  deriving DecidableEq

inductive Removers where
  | owners | ownersAndAdmins
  deriving DecidableEq

structure Settings where
  removers : Removers
  shared : Bool
  thingsGo : Bool

inductive Op (Key : Type) where
  | write
  | add (k : Key) (r : Role)
  | setRole (k : Key) (r : Role)
  | remove (k : Key)
  | leave
  | configure (st : Settings)
  | delete

structure Org (Key : Type) where
  members : List (Key × Role)
  epoch : ℕ
  settings : Settings
  /-- every key hand-out: (member, epoch) -/
  got : List (Key × ℕ)

variable {Key : Type} [DecidableEq Key]

open Classical

def Manager (r : Role) : Prop := r = .owner ∨ r = .admin

/-- `org::may`. -/
def May (r : Role) (op : Op Key) (st : Settings) : Prop :=
  match op with
  | .write => r ≠ .guest
  | .add _ _ => Manager r
  | .setRole _ _ => Manager r
  | .remove _ => match st.removers with
    | .owners => r = .owner
    | .ownersAndAdmins => Manager r
  | .leave => True
  | .configure _ => Manager r
  | .delete => r = .owner

def Mem (o : Org Key) (k : Key) : Prop := ∃ r, (k, r) ∈ o.members

def CanRead (o : Org Key) (k : Key) : Prop := Mem o k

def ownerCount (o : Org Key) : ℕ := (o.members.filter fun p => p.2 = .owner).length

def LastOwner (o : Org Key) (k : Key) : Prop := (k, .owner) ∈ o.members ∧ ownerCount o ≤ 1

def Allowed (o : Org Key) (actor : Key) (op : Op Key) : Prop :=
  ∃ r, (actor, r) ∈ o.members ∧ May r op o.settings ∧
    match op with
    | .add k _ => ¬ Mem o k
    | .setRole k r' => Mem o k ∧ (r' ≠ .owner → ¬ LastOwner o k)
    | .remove k => Mem o k ∧ ¬ LastOwner o k
    | .leave => ¬ LastOwner o actor
    | _ => True

def bumps : Op Key → Bool
  | .remove _ => true
  | .leave => true
  | _ => false

def membersAfter (o : Org Key) (actor : Key) : Op Key → List (Key × Role)
  | .add k r => o.members ++ [(k, r)]
  | .setRole k r => o.members.map fun p => if p.1 = k then (k, r) else p
  | .remove k => o.members.filter fun p => p.1 ≠ k
  | .leave => o.members.filter fun p => p.1 ≠ actor
  | _ => o.members

def epochAfter (o : Org Key) (op : Op Key) : ℕ := if bumps op then o.epoch + 1 else o.epoch

/-- `org::act`, then the hand-out of the current keys to the current members. -/
def effect (o : Org Key) (actor : Key) (op : Op Key) : Org Key where
  members := membersAfter o actor op
  epoch := epochAfter o op
  settings := match op with
    | .configure st => st
    | _ => o.settings
  got := o.got ++ (membersAfter o actor op).map fun p => (p.1, epochAfter o op)

noncomputable def step (o : Org Key) (x : Key × Op Key) : Org Key :=
  if Allowed o x.1 x.2 then effect o x.1 x.2 else o

noncomputable def run (o : Org Key) (xs : List (Key × Op Key)) : Org Key := xs.foldl step o

/-- Members are listed once each, and nobody holds keys of an epoch still to come. -/
def Inv (o : Org Key) : Prop :=
  (o.members.map Prod.fst).Nodup ∧ ∀ p ∈ o.got, p.2 ≤ o.epoch

theorem role_unique {o : Org Key} (hi : Inv o) {k : Key} {r r' : Role}
    (h : (k, r) ∈ o.members) (h' : (k, r') ∈ o.members) : r = r' := by
  have := List.inj_on_of_nodup_map hi.1 h h' rfl
  simp only [Prod.mk.injEq] at this
  exact this.2

theorem mem_membersAfter {o : Org Key} {actor : Key} {op : Op Key} {p : Key × Role}
    (h : p ∈ membersAfter o actor op) :
    p ∈ o.members ∨ (∃ r, op = .add p.1 r) ∨ ∃ r, op = .setRole p.1 r := by
  cases op with
  | add k r =>
    simp only [membersAfter, List.mem_append, List.mem_singleton] at h
    rcases h with h | rfl
    · exact Or.inl h
    · exact Or.inr (Or.inl ⟨r, rfl⟩)
  | setRole k r =>
    simp only [membersAfter, List.mem_map] at h
    obtain ⟨q, hq, rfl⟩ := h
    split
    · exact Or.inr (Or.inr ⟨r, rfl⟩)
    · exact Or.inl hq
  | remove k => exact Or.inl (List.mem_of_mem_filter h)
  | leave => exact Or.inl (List.mem_of_mem_filter h)
  | write => exact Or.inl h
  | configure st => exact Or.inl h
  | delete => exact Or.inl h

theorem step_inv {o : Org Key} (hi : Inv o) (x : Key × Op Key) : Inv (step o x) := by
  unfold step
  split
  · rename_i h
    obtain ⟨-, -, -, hside⟩ := h
    refine ⟨?_, ?_⟩
    · show ((membersAfter o x.1 x.2).map Prod.fst).Nodup
      cases hop : x.2 with
      | add k r =>
        rw [hop] at hside
        simp only [membersAfter, List.map_append, List.map_cons, List.map_nil]
        refine List.Nodup.append hi.1 (List.nodup_singleton _) ?_
        simp only [List.disjoint_singleton]
        intro hk
        obtain ⟨p, hp, hpk⟩ := List.mem_map.1 hk
        exact hside ⟨p.2, by rw [← hpk]; exact hp⟩
      | setRole k r =>
        simp only [membersAfter, List.map_map]
        convert hi.1 using 1
        apply List.map_congr_left
        intro p _
        simp only [Function.comp]
        split <;> simp_all
      | remove k => exact (List.filter_sublist.map _).nodup hi.1
      | leave => exact (List.filter_sublist.map _).nodup hi.1
      | write => exact hi.1
      | configure st => exact hi.1
      | delete => exact hi.1
    · intro p hp
      simp only [effect, List.mem_append, List.mem_map] at hp
      have hle : o.epoch ≤ epochAfter o x.2 := by unfold epochAfter; split <;> omega
      rcases hp with hp | ⟨q, -, rfl⟩
      · exact (hi.2 p hp).trans hle
      · exact le_rfl
  · exact hi

theorem run_inv {o : Org Key} (hi : Inv o) (xs : List (Key × Op Key)) : Inv (run o xs) := by
  induction xs generalizing o with
  | nil => exact hi
  | cons x xs ih => exact ih (step_inv hi x)

/-- A guest may do nothing but read and leave. -/
theorem guest_may (st : Settings) (op : Op Key) (h : May .guest op st) : op = .leave := by
  cases op with
  | leave => rfl
  | write => exact absurd rfl h
  | add k r => rcases h with h | h <;> cases h
  | setRole k r => rcases h with h | h <;> cases h
  | remove k =>
    unfold May at h
    cases hr : st.removers <;> rw [hr] at h
    · cases h
    · rcases h with h | h <;> cases h
  | configure s => rcases h with h | h <;> cases h
  | delete => cases h

/-- Item 8: a request signed by a guest, other than leaving, changes nothing. -/
theorem guest_changes_nothing {o : Org Key} (hi : Inv o) {k : Key} (hg : (k, .guest) ∈ o.members)
    (op : Op Key) (hop : op ≠ .leave) : step o (k, op) = o := by
  have hno : ¬ Allowed o k op := by
    rintro ⟨r, hr, hmay, -⟩
    rw [role_unique hi hr hg] at hmay
    exact hop (guest_may _ _ hmay)
  simp only [step, hno, ↓reduceIte]

theorem guest_never_writes {o : Org Key} (hi : Inv o) {k : Key}
    (hg : (k, .guest) ∈ o.members) : ¬ Allowed o k .write := by
  rintro ⟨r, hr, hmay, -⟩
  rw [role_unique hi hr hg] at hmay
  exact hmay rfl

theorem guest_can_read {o : Org Key} {k : Key} (hg : (k, .guest) ∈ o.members) : CanRead o k :=
  ⟨_, hg⟩

theorem step_epoch_le (o : Org Key) (x : Key × Op Key) : o.epoch ≤ (step o x).epoch := by
  unfold step; split
  · show o.epoch ≤ epochAfter o x.2
    unfold epochAfter; split <;> omega
  · exact le_rfl

theorem run_epoch_le (o : Org Key) (xs : List (Key × Op Key)) : o.epoch ≤ (run o xs).epoch := by
  induction xs generalizing o with
  | nil => exact le_rfl
  | cons x xs ih => exact (step_epoch_le o x).trans (ih _)

def NotAdded (k : Key) (xs : List (Key × Op Key)) : Prop := ∀ x ∈ xs, ∀ r, x.2 ≠ .add k r

/-- A non-member stays one, and is handed no keys, while nobody adds it. -/
theorem step_outsider {o : Org Key} {k : Key} (hk : ¬ Mem o k) {x : Key × Op Key}
    (hx : ∀ r, x.2 ≠ .add k r) :
    ¬ Mem (step o x) k ∧ ∀ e, (k, e) ∈ (step o x).got → (k, e) ∈ o.got := by
  unfold step; split
  · have hm : ¬ ∃ r, (k, r) ∈ membersAfter o x.1 x.2 := by
      rintro ⟨r, hr⟩
      rcases mem_membersAfter hr with h | ⟨r', h⟩ | ⟨r', h⟩
      · exact hk ⟨r, h⟩
      · exact hx r' h
      · rw [h] at hr
        simp only [membersAfter, List.mem_map] at hr
        obtain ⟨q, hq, hqe⟩ := hr
        split at hqe
        · rename_i hq1; exact hk ⟨q.2, by rw [← hq1]; exact hq⟩
        · exact hk ⟨r, hqe ▸ hq⟩
    refine ⟨hm, fun e he => ?_⟩
    simp only [effect, List.mem_append, List.mem_map] at he
    rcases he with he | ⟨q, hq, hqe⟩
    · exact he
    · simp only [Prod.mk.injEq] at hqe
      exact absurd ⟨q.2, hqe.1 ▸ hq⟩ hm
  · exact ⟨hk, fun e he => he⟩

theorem run_outsider {o : Org Key} {k : Key} (hk : ¬ Mem o k) (xs : List (Key × Op Key))
    (hn : NotAdded k xs) : ∀ e, (k, e) ∈ (run o xs).got → (k, e) ∈ o.got := by
  induction xs generalizing o with
  | nil => exact fun e he => he
  | cons x xs ih =>
    have h1 := step_outsider hk (hn x List.mem_cons_self)
    intro e he
    exact h1.2 e (ih h1.1 (fun y hy => hn y (List.mem_cons_of_mem _ hy)) e he)

/-- Leaving moves the epoch on: whoever stops being a member in a step, the step was their
removal or their leaving. -/
theorem step_leaving {o : Org Key} {k : Key} {x : Key × Op Key} (hk : Mem o k)
    (hk' : ¬ Mem (step o x) k) : (step o x).epoch = o.epoch + 1 := by
  unfold step at hk' ⊢
  split at hk' <;> rename_i h
  · simp only [h, ↓reduceIte]
    show epochAfter o x.2 = o.epoch + 1
    unfold epochAfter
    obtain ⟨r, hr⟩ := hk
    have keep : ∀ (op : Op Key), ¬ (∃ r, (k, r) ∈ membersAfter o x.1 op) → bumps op = true := by
      intro op hnot
      cases op with
      | add j r' => exact absurd ⟨r, List.mem_append_left _ hr⟩ hnot
      | setRole j r' =>
        apply hnot.elim
        simp only [membersAfter]
        by_cases hkj : k = j
        · subst hkj; exact ⟨r', List.mem_map.2 ⟨(k, r), hr, by simp⟩⟩
        · exact ⟨r, List.mem_map.2 ⟨(k, r), hr, by simp [hkj]⟩⟩
      | remove j => rfl
      | leave => rfl
      | write => exact absurd ⟨r, hr⟩ hnot
      | configure st => exact absurd ⟨r, hr⟩ hnot
      | delete => exact absurd ⟨r, hr⟩ hnot
    simp only [keep x.2 hk', ↓reduceIte]
  · exact absurd hk hk'

/-- Item 8: someone who left cannot open what is written after they left. After the step in
which `k` stops being a member, every epoch `k` was ever given is below the current one, the
epoch never goes back, and while nobody adds `k` again `k` is given no keys: whatever is
written later, at the current epoch or after, uses keys `k` never had. -/
theorem left_cannot_open {o : Org Key} (hi : Inv o) {k : Key} (x : Key × Op Key)
    (hk : Mem o k) (hk' : ¬ Mem (step o x) k) (xs : List (Key × Op Key)) (hn : NotAdded k xs) :
    (step o x).epoch ≤ (run (step o x) xs).epoch ∧
      ∀ e, (k, e) ∈ (run (step o x) xs).got → e < (step o x).epoch := by
  refine ⟨run_epoch_le _ _, fun e he => ?_⟩
  have he1 := run_outsider hk' xs hn e he
  rw [step_leaving hk hk']
  have hsx : step o x = effect o x.1 x.2 := by
    unfold step; split
    · rfl
    · exfalso; apply hk'; simp only [step, ‹¬ Allowed o x.1 x.2›, ↓reduceIte]; exact hk
  rw [hsx] at he1
  simp only [effect, List.mem_append, List.mem_map] at he1
  rcases he1 with he1 | ⟨q, hq, hqe⟩
  · exact Nat.lt_succ_of_le (hi.2 _ he1)
  · simp only [Prod.mk.injEq] at hqe
    exact absurd ⟨q.2, hqe.1 ▸ hq⟩ (hsx ▸ hk')

end Accounts.Organisation
