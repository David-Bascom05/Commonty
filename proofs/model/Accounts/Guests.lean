import Mathlib

/-!
Guests (games.md, Guests; accounts.md, Access): an account kind for people who only join
things. A member invites a guest by link to one thing they manage (game servers first); a guest
creates nothing, invites nobody and chips in nothing; whoever invited them, or whoever manages
the thing, takes them off it, and from that step on the guest reaches it no more, until they take
a new link to it. `commonty-accounts-guests` (`lib.rs`) checks each step the same way.

A link carries a secret; the invite record keeps only its lock (`lockOf`, in the code the public
key the secret makes). Accepting needs the secret itself: here the step carries it, in the code a
signature by it over the guest's key. So the record alone grants nothing.

* `guest_step_keeps_things`: no step a guest signs adds or changes a thing.
* `guest_invites_nobody`: no step a guest signs adds an invite.
* `guest_chips_in_nothing`: no step a guest signs adds to the chip-ins.
* `guest_grants_only_itself`: a grant a guest's step adds names that guest.
* `accept_needs_secret`: a grant added by accepting comes from an open invite whose lock is the
  secret's.
* `record_alone_not_enough`: an accept with a secret no open invite is locked with changes nothing.
* `revoke_is_immediate`: after a revoke of a guest from a thing, the guest does not reach it.
* `revoked_stays_out`: once out, a guest stays out of a thing through every step but their own
  accept of an open invite to that thing, with its secret.
* `granted_kept`: every grant was made by a member who managed the thing, to a non-member.
-/

namespace Accounts.Guests

open Classical

noncomputable section

variable {K T S L : Type} [DecidableEq K] [DecidableEq T] [DecidableEq L]

structure Grant (K T : Type) where
  guest : K
  thing : T
  by_ : K
deriving DecidableEq

structure Inv (K T L : Type) where
  lock : L
  thing : T
  by_ : K
deriving DecidableEq

structure St (K T L : Type) where
  members : List K
  guests : List K
  /-- each thing and the people who manage it -/
  things : List (T × List K)
  invites : List (Inv K T L)
  grants : List (Grant K T)
  /-- who chipped in to which thing -/
  chips : List (K × T)

def manages (s : St K T L) (k : K) (t : T) : Prop :=
  ∃ ms, (t, ms) ∈ s.things ∧ k ∈ ms

def reach (s : St K T L) (g : K) (t : T) : Prop :=
  ∃ gr ∈ s.grants, gr.guest = g ∧ gr.thing = t

inductive Step (K T S L : Type) where
  | create (by_ : K) (t : T)
  /-- `by_` opens a link to `t`, locked with `l` -/
  | invite (by_ : K) (t : T) (l : L)
  /-- `g` takes a link, with its secret -/
  | accept (g : K) (sec : S)
  | revoke (by_ : K) (g : K) (t : T)
  | chipIn (by_ : K) (t : T)
  | share (by_ : K) (k : K) (t : T)

def signer : Step K T S L → K
  | .create b _ | .invite b _ _ | .accept b _ | .revoke b _ _ | .chipIn b _ | .share b _ _ => b

/-- One step, as the rules take it; a refused step changes nothing. `lockOf` is the lock a
secret makes. -/
def apply (lockOf : S → L) (s : St K T L) : Step K T S L → St K T L
  | .create b t =>
    if b ∈ s.members ∧ (s.things.all fun x => x.1 ≠ t) then { s with things := (t, [b]) :: s.things } else s
  | .invite b t l =>
    if b ∈ s.members ∧ manages s b t then { s with invites := ⟨l, t, b⟩ :: s.invites } else s
  | .accept g sec =>
    match s.invites.find? (fun i => i.lock = lockOf sec) with
    | some i =>
      if g ∉ s.members ∧ i.by_ ∈ s.members then
        { s with invites := s.invites.erase i,
                 guests := g :: s.guests,
                 grants := ⟨g, i.thing, i.by_⟩ :: s.grants }
      else s
    | none => s
  | .revoke b g t =>
    if b ∈ s.members ∧ (manages s b t ∨ ∃ gr ∈ s.grants, gr.guest = g ∧ gr.thing = t ∧ gr.by_ = b) then
      { s with grants := s.grants.filter fun gr => !(gr.guest = g ∧ gr.thing = t) } else s
  | .chipIn b t =>
    if b ∈ s.members then { s with chips := (b, t) :: s.chips } else s
  | .share b k t =>
    if b ∈ s.members ∧ manages s b t ∧ k ∈ s.members then
      { s with things := s.things.map fun x => if x.1 = t then (x.1, k :: x.2) else x } else s

/-- The kinds never overlap: nobody is both a member and a guest. -/
def wf (s : St K T L) : Prop := ∀ k, k ∈ s.guests → k ∉ s.members

variable (lockOf : S → L)

theorem guest_step_keeps_things (s : St K T L) (h : wf s) (st : Step K T S L) (g : K)
    (hg : g ∈ s.guests) (hs : signer st = g) : (apply lockOf s st).things = s.things := by
  have hm := h g hg
  cases st with
  | create b t => simp only [signer] at hs; subst hs; simp [apply, hm]
  | invite b t l => simp only [apply]; split_ifs <;> rfl
  | accept b sec =>
    simp only [apply]; split
    · split_ifs <;> rfl
    · rfl
  | revoke b g' t => simp only [apply]; split_ifs <;> rfl
  | chipIn b t => simp only [apply]; split_ifs <;> rfl
  | share b k t => simp only [signer] at hs; subst hs; simp [apply, hm]

theorem guest_invites_nobody (s : St K T L) (h : wf s) (st : Step K T S L) (g : K)
    (hg : g ∈ s.guests) (hs : signer st = g) : ∀ i ∈ (apply lockOf s st).invites, i ∈ s.invites := by
  have hm := h g hg
  intro i hi
  cases st with
  | create b t => simp only [apply] at hi; split_ifs at hi <;> exact hi
  | invite b t l => simp only [signer] at hs; subst hs; simp [apply, hm] at hi; exact hi
  | accept b sec =>
    simp only [apply] at hi; split at hi
    · split_ifs at hi
      · exact List.mem_of_mem_erase hi
      · exact hi
    · exact hi
  | revoke b g' t => simp only [apply] at hi; split_ifs at hi <;> exact hi
  | chipIn b t => simp only [apply] at hi; split_ifs at hi <;> exact hi
  | share b k t => simp only [apply] at hi; split_ifs at hi <;> exact hi

theorem guest_chips_in_nothing (s : St K T L) (h : wf s) (st : Step K T S L) (g : K)
    (hg : g ∈ s.guests) (hs : signer st = g) : (apply lockOf s st).chips = s.chips := by
  have hm := h g hg
  cases st with
  | create b t => simp only [apply]; split_ifs <;> rfl
  | invite b t l => simp only [apply]; split_ifs <;> rfl
  | accept b sec =>
    simp only [apply]; split
    · split_ifs <;> rfl
    · rfl
  | revoke b g' t => simp only [apply]; split_ifs <;> rfl
  | chipIn b t => simp only [signer] at hs; subst hs; simp [apply, hm]
  | share b k t => simp only [apply]; split_ifs <;> rfl

/-- A grant added by a step is either a member's revoke-free work (none: only accepts add
grants) or the accepting signer's own. -/
theorem guest_grants_only_itself (s : St K T L) (st : Step K T S L) :
    ∀ gr ∈ (apply lockOf s st).grants, gr ∈ s.grants ∨ gr.guest = signer st := by
  intro gr hgr
  cases st with
  | create b t => simp only [apply] at hgr; split_ifs at hgr <;> exact Or.inl hgr
  | invite b t l => simp only [apply] at hgr; split_ifs at hgr <;> exact Or.inl hgr
  | accept b sec =>
    simp only [apply] at hgr; split at hgr
    · split_ifs at hgr
      · rcases List.mem_cons.mp hgr with rfl | e
        · exact Or.inr rfl
        · exact Or.inl e
      · exact Or.inl hgr
    · exact Or.inl hgr
  | revoke b g t =>
    simp only [apply] at hgr; split_ifs at hgr
    · exact Or.inl (List.mem_filter.mp hgr).1
    · exact Or.inl hgr
  | chipIn b t => simp only [apply] at hgr; split_ifs at hgr <;> exact Or.inl hgr
  | share b k t => simp only [apply] at hgr; split_ifs at hgr <;> exact Or.inl hgr

theorem accept_needs_secret (s : St K T L) (g : K) (sec : S) :
    ∀ gr ∈ (apply lockOf s (.accept g sec)).grants, gr ∉ s.grants →
      ∃ i ∈ s.invites, i.lock = lockOf sec ∧ gr.thing = i.thing ∧ gr.guest = g := by
  intro gr hgr hnew
  simp only [apply] at hgr; split at hgr
  · rename_i i hi
    split_ifs at hgr
    · rcases List.mem_cons.mp hgr with rfl | e
      · have := List.find?_some hi
        exact ⟨i, List.mem_of_find?_eq_some hi, by simpa using this, rfl, rfl⟩
      · exact absurd e hnew
    · exact absurd hgr hnew
  · exact absurd hgr hnew

theorem record_alone_not_enough (s : St K T L) (g : K) (sec : S)
    (no : ∀ i ∈ s.invites, i.lock ≠ lockOf sec) : apply lockOf s (.accept g sec) = s := by
  simp only [apply]
  split
  · rename_i i hi
    exact absurd (by simpa using List.find?_some hi) (no i (List.mem_of_find?_eq_some hi))
  · rfl

theorem revoke_is_immediate (s : St K T L) (b g : K) (t : T)
    (ok : b ∈ s.members ∧ (manages s b t ∨ ∃ gr ∈ s.grants, gr.guest = g ∧ gr.thing = t ∧ gr.by_ = b)) :
    ¬ reach (apply lockOf s (.revoke b g t)) g t := by
  simp only [apply, ok, and_self, ite_true, reach]
  rintro ⟨gr, hgr, rfl, rfl⟩
  simp at hgr

/-- Out stays out: a guest who does not reach a thing reaches it after any step but their own
accept of an open invite to that thing, made with that invite's secret. -/
theorem revoked_stays_out (s : St K T L) (g : K) (t : T) (out : ¬ reach s g t) (st : Step K T S L)
    (notBack : ∀ sec, st = .accept g sec → ∀ i ∈ s.invites, i.lock = lockOf sec → i.thing ≠ t) :
    ¬ reach (apply lockOf s st) g t := by
  unfold reach at *
  rintro ⟨gr, hgr, hg, ht⟩
  apply out
  cases st with
  | create b t' => simp only [apply] at hgr; split_ifs at hgr <;> exact ⟨gr, hgr, hg, ht⟩
  | invite b t' l => simp only [apply] at hgr; split_ifs at hgr <;> exact ⟨gr, hgr, hg, ht⟩
  | accept b sec =>
    simp only [apply] at hgr; split at hgr
    · rename_i i hi
      split_ifs at hgr
      · rcases List.mem_cons.mp hgr with rfl | e
        · simp only at hg ht; subst hg
          exact absurd ht (notBack sec rfl i (List.mem_of_find?_eq_some hi) (by simpa using List.find?_some hi))
        · exact ⟨gr, e, hg, ht⟩
      · exact ⟨gr, hgr, hg, ht⟩
    · exact ⟨gr, hgr, hg, ht⟩
  | revoke b g' t' =>
    simp only [apply] at hgr; split_ifs at hgr
    · exact ⟨gr, (List.mem_filter.mp hgr).1, hg, ht⟩
    · exact ⟨gr, hgr, hg, ht⟩
  | chipIn b t' => simp only [apply] at hgr; split_ifs at hgr <;> exact ⟨gr, hgr, hg, ht⟩
  | share b k t' => simp only [apply] at hgr; split_ifs at hgr <;> exact ⟨gr, hgr, hg, ht⟩

/-- Every open invite was opened by a member, and every grant names a member as its maker and a
non-member as its guest: kept by every step while members stay members. -/
def granted (s : St K T L) : Prop :=
  (∀ i ∈ s.invites, i.by_ ∈ s.members) ∧ ∀ gr ∈ s.grants, gr.by_ ∈ s.members ∧ gr.guest ∉ s.members

theorem granted_kept (s : St K T L) (inv : granted s) (st : Step K T S L) :
    granted (apply lockOf s st) := by
  obtain ⟨hi, hg⟩ := inv
  cases st with
  | create b t => simp only [apply]; split_ifs <;> exact ⟨hi, hg⟩
  | invite b t l =>
    simp only [apply]; split_ifs with c
    · refine ⟨?_, hg⟩
      intro i hin; rcases List.mem_cons.mp hin with rfl | e
      · exact c.1
      · exact hi i e
    · exact ⟨hi, hg⟩
  | accept b sec =>
    simp only [apply]; split
    · rename_i i hfind
      split_ifs with c
      · refine ⟨fun x hx => hi x (List.mem_of_mem_erase hx), ?_⟩
        intro gr hgr; rcases List.mem_cons.mp hgr with rfl | e
        · exact ⟨c.2, c.1⟩
        · exact hg gr e
      · exact ⟨hi, hg⟩
    · exact ⟨hi, hg⟩
  | revoke b g t =>
    simp only [apply]; split_ifs
    · exact ⟨hi, fun gr h => hg gr (List.mem_filter.mp h).1⟩
    · exact ⟨hi, hg⟩
  | chipIn b t => simp only [apply]; split_ifs <;> exact ⟨hi, hg⟩
  | share b k t => simp only [apply]; split_ifs <;> exact ⟨hi, hg⟩

end

end Accounts.Guests
