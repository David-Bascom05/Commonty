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

Guests take usernames from the members' namespace (the names log, `commonty-accounts-core`'s
`log.rs`): a new guest's accept takes a name nobody holds, with no admin; members take names from
the same list. Names are never freed. A guest stays until it closes its account or an admin
removes it: no step closes a guest by time. A member brings in at most `cap` live guests (a fleet
setting; the code's `MAX_GUESTS`), and at most `cap` guests made in any `window` of time, closed
and removed ones counted (the code's `GUEST_WINDOW`), so churning squats no names. A removed
member's open invites go with them.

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
* `names_unique_kept`: no two holders of one name, through every step.
* `name_kept`: a name held stays held by its holder through every step.
* `name_stays_its_holders`: so once a guest holds a name, nobody else (a member's claim
  included) ever holds it.
* `guests_named_kept`: every guest holds a username.
* `guest_stays`: a guest stays a guest through every step but its own close or an admin's remove.
* `accept_needs_no_admin`: who the admins are changes nothing an accept does.
* `guests_capped_kept`: no member ever has more than `cap` live guests of their bringing.
* `removed_members_invites_gone`: removing a member drops every open invite they made.
* `accept_rate_limited`: an accept makes a new guest only while fewer than `cap` guests of that
  member were made in the `window` before it.
* `close_frees_no_slot`, `remove_frees_no_slot`: a guest's close or removal leaves that count as
  it was.
* `accept_by_members_invite`: a grant an accept adds is by a member's invite, so a removed
  member's link grants nothing.
-/

namespace Accounts.Guests

open Classical

noncomputable section

variable {K T S L N : Type} [DecidableEq K] [DecidableEq T] [DecidableEq L] [DecidableEq N]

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

structure St (K T L N : Type) where
  members : List K
  /-- who may remove any account -/
  admins : List K
  guests : List K
  /-- guests who closed their account or were removed: never guests again -/
  gone : List K
  /-- the names log: each username and the account holding it (members' and guests' alike) -/
  names : List (N × K)
  /-- each live guest and the member whose invite brought it in -/
  inviters : List (K × K)
  /-- every guest account ever made: its inviter and when; closing or removing keeps it -/
  made : List (K × ℕ)
  /-- each thing and the people who manage it -/
  things : List (T × List K)
  invites : List (Inv K T L)
  grants : List (Grant K T)
  /-- who chipped in to which thing -/
  chips : List (K × T)

def manages (s : St K T L N) (k : K) (t : T) : Prop :=
  ∃ ms, (t, ms) ∈ s.things ∧ k ∈ ms

def reach (s : St K T L N) (g : K) (t : T) : Prop :=
  ∃ gr ∈ s.grants, gr.guest = g ∧ gr.thing = t

/-- nobody holds the name -/
def nameFree (s : St K T L N) (n : N) : Prop := ∀ p ∈ s.names, p.1 ≠ n

/-- the names after `g` accepts as a guest: a new guest's username joins them, a guest already
in keeps its own -/
def withName (s : St K T L N) (g : K) (n : N) : List (N × K) :=
  if g ∈ s.guests then s.names else (n, g) :: s.names

/-- the live guests `m` brought in -/
def brought (s : St K T L N) (m : K) : ℕ := (s.inviters.filter fun p => p.2 = m).length

/-- the guests `m` brought in during the `window` before `t`, gone ones included -/
def recent (window : ℕ) (s : St K T L N) (m : K) (t : ℕ) : ℕ :=
  (s.made.filter fun p => p.1 = m ∧ t < p.2 + window).length

/-- what is made after `g` accepts `m`'s invite at `t`: a new guest is recorded -/
def withMade (s : St K T L N) (g m : K) (t : ℕ) : List (K × ℕ) :=
  if g ∈ s.guests then s.made else (m, t) :: s.made

/-- the inviters after `g` accepts `m`'s invite: a new guest is `m`'s -/
def withInviter (s : St K T L N) (g m : K) : List (K × K) :=
  if g ∈ s.guests then s.inviters else (g, m) :: s.inviters

/-- the account leaves: no longer a guest, its grants gone, its names kept -/
def drop (s : St K T L N) (g : K) : St K T L N :=
  { s with guests := s.guests.filter (· ≠ g), gone := g :: s.gone,
           inviters := s.inviters.filter fun p => p.1 ≠ g,
           grants := s.grants.filter fun gr => gr.guest ≠ g }

inductive Step (K T S L N : Type) where
  | create (by_ : K) (t : T)
  /-- `by_` opens a link to `t`, locked with `l` -/
  | invite (by_ : K) (t : T) (l : L)
  /-- `g` takes a link, with its secret, at time `t`; a new guest takes the username `n` -/
  | accept (g : K) (sec : S) (n : N) (t : ℕ)
  | revoke (by_ : K) (g : K) (t : T)
  | chipIn (by_ : K) (t : T)
  | share (by_ : K) (k : K) (t : T)
  /-- a member takes a username (a claim, a rename or an organisation's founding) -/
  | claim (k : K) (n : N)
  /-- a guest closes its own account -/
  | close (g : K)
  /-- an admin removes a guest -/
  | remove (by_ : K) (g : K)
  /-- an admin removes a member: their open invites and the grants they made go -/
  | removeMember (by_ : K) (m : K)

def signer : Step K T S L N → K
  | .create b _ | .invite b _ _ | .accept b _ _ _ | .revoke b _ _ | .chipIn b _ | .share b _ _
  | .claim b _ | .close b | .remove b _ | .removeMember b _ => b

/-- One step, as the rules take it; a refused step changes nothing. `lockOf` is the lock a
secret makes; `cap` the live guests a member may bring in, and the guests made in a `window`. -/
def apply (lockOf : S → L) (cap window : ℕ) (s : St K T L N) : Step K T S L N → St K T L N
  | .create b t =>
    if b ∈ s.members ∧ (s.things.all fun x => x.1 ≠ t) then { s with things := (t, [b]) :: s.things } else s
  | .invite b t l =>
    if b ∈ s.members ∧ manages s b t then { s with invites := ⟨l, t, b⟩ :: s.invites } else s
  | .accept g sec n t =>
    match s.invites.find? (fun i => i.lock = lockOf sec) with
    | some i =>
      -- the inviter's word is enough: no admin is asked
      if g ∉ s.members ∧ i.by_ ∈ s.members ∧ g ∉ s.gone ∧
          (g ∈ s.guests ∨ (nameFree s n ∧ brought s i.by_ < cap ∧ recent window s i.by_ t < cap)) then
        { s with invites := s.invites.erase i,
                 guests := g :: s.guests,
                 names := withName s g n,
                 inviters := withInviter s g i.by_,
                 made := withMade s g i.by_ t,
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
  | .claim k n =>
    if k ∈ s.members ∧ nameFree s n then { s with names := (n, k) :: s.names } else s
  | .close g => if g ∈ s.guests then drop s g else s
  | .remove b g => if b ∈ s.admins ∧ g ∈ s.guests then drop s g else s
  | .removeMember b m =>
    if b ∈ s.admins ∧ m ∈ s.members then
      { s with members := s.members.filter (· ≠ m),
               invites := s.invites.filter fun i => i.by_ ≠ m,
               grants := s.grants.filter fun gr => gr.by_ ≠ m } else s

/-- The kinds never overlap: nobody is both a member and a guest. -/
def wf (s : St K T L N) : Prop := ∀ k, k ∈ s.guests → k ∉ s.members

variable (lockOf : S → L) (cap window : ℕ)

@[simp] theorem drop_things (s : St K T L N) (g : K) : (drop s g).things = s.things := rfl
@[simp] theorem drop_invites (s : St K T L N) (g : K) : (drop s g).invites = s.invites := rfl
@[simp] theorem drop_chips (s : St K T L N) (g : K) : (drop s g).chips = s.chips := rfl
@[simp] theorem drop_members (s : St K T L N) (g : K) : (drop s g).members = s.members := rfl
@[simp] theorem drop_made (s : St K T L N) (g : K) : (drop s g).made = s.made := rfl
@[simp] theorem drop_names (s : St K T L N) (g : K) : (drop s g).names = s.names := rfl
@[simp] theorem drop_admins (s : St K T L N) (g : K) : (drop s g).admins = s.admins := rfl
@[simp] theorem drop_inviters (s : St K T L N) (g : K) :
    (drop s g).inviters = s.inviters.filter fun p => p.1 ≠ g := rfl
@[simp] theorem drop_grants (s : St K T L N) (g : K) :
    (drop s g).grants = s.grants.filter fun gr => gr.guest ≠ g := rfl
@[simp] theorem drop_guests (s : St K T L N) (g : K) :
    (drop s g).guests = s.guests.filter (· ≠ g) := rfl

theorem guest_step_keeps_things (s : St K T L N) (h : wf s) (st : Step K T S L N) (g : K)
    (hg : g ∈ s.guests) (hs : signer st = g) : (apply lockOf cap window s st).things = s.things := by
  have hm := h g hg
  cases st with
  | create b t => simp only [signer] at hs; subst hs; simp [apply, hm]
  | invite b t l => simp only [apply]; split_ifs <;> rfl
  | accept b sec n t =>
    simp only [apply]; split
    · split_ifs <;> rfl
    · rfl
  | revoke b g' t => simp only [apply]; split_ifs <;> rfl
  | chipIn b t => simp only [apply]; split_ifs <;> rfl
  | share b k t => simp only [signer] at hs; subst hs; simp [apply, hm]
  | claim k n => simp only [apply]; split_ifs <;> rfl
  | close g' => simp only [apply]; split_ifs <;> rfl
  | remove b g' => simp only [apply]; split_ifs <;> rfl
  | removeMember b m => simp only [apply]; split_ifs <;> rfl

theorem guest_invites_nobody (s : St K T L N) (h : wf s) (st : Step K T S L N) (g : K)
    (hg : g ∈ s.guests) (hs : signer st = g) : ∀ i ∈ (apply lockOf cap window s st).invites, i ∈ s.invites := by
  have hm := h g hg
  intro i hi
  cases st with
  | create b t => simp only [apply] at hi; split_ifs at hi <;> exact hi
  | invite b t l => simp only [signer] at hs; subst hs; simp [apply, hm] at hi; exact hi
  | accept b sec n t =>
    simp only [apply] at hi; split at hi
    · split_ifs at hi
      · exact List.mem_of_mem_erase hi
      · exact hi
    · exact hi
  | revoke b g' t => simp only [apply] at hi; split_ifs at hi <;> exact hi
  | chipIn b t => simp only [apply] at hi; split_ifs at hi <;> exact hi
  | share b k t => simp only [apply] at hi; split_ifs at hi <;> exact hi
  | claim k n => simp only [apply] at hi; split_ifs at hi <;> exact hi
  | close g' => simp only [apply] at hi; split_ifs at hi <;> simpa using hi
  | remove b g' => simp only [apply] at hi; split_ifs at hi <;> simpa using hi
  | removeMember b m =>
    simp only [apply] at hi; split_ifs at hi
    · exact (List.mem_filter.mp hi).1
    · exact hi

theorem guest_chips_in_nothing (s : St K T L N) (h : wf s) (st : Step K T S L N) (g : K)
    (hg : g ∈ s.guests) (hs : signer st = g) : (apply lockOf cap window s st).chips = s.chips := by
  have hm := h g hg
  cases st with
  | create b t => simp only [apply]; split_ifs <;> rfl
  | invite b t l => simp only [apply]; split_ifs <;> rfl
  | accept b sec n t =>
    simp only [apply]; split
    · split_ifs <;> rfl
    · rfl
  | revoke b g' t => simp only [apply]; split_ifs <;> rfl
  | chipIn b t => simp only [signer] at hs; subst hs; simp [apply, hm]
  | share b k t => simp only [apply]; split_ifs <;> rfl
  | claim k n => simp only [apply]; split_ifs <;> rfl
  | close g' => simp only [apply]; split_ifs <;> rfl
  | remove b g' => simp only [apply]; split_ifs <;> rfl
  | removeMember b m => simp only [apply]; split_ifs <;> rfl

/-- A grant added by a step is either a member's revoke-free work (none: only accepts add
grants) or the accepting signer's own. -/
theorem guest_grants_only_itself (s : St K T L N) (st : Step K T S L N) :
    ∀ gr ∈ (apply lockOf cap window s st).grants, gr ∈ s.grants ∨ gr.guest = signer st := by
  intro gr hgr
  cases st with
  | create b t => simp only [apply] at hgr; split_ifs at hgr <;> exact Or.inl hgr
  | invite b t l => simp only [apply] at hgr; split_ifs at hgr <;> exact Or.inl hgr
  | accept b sec n t =>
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
  | claim k n => simp only [apply] at hgr; split_ifs at hgr <;> exact Or.inl hgr
  | close g =>
    simp only [apply] at hgr; split_ifs at hgr
    · exact Or.inl (List.mem_filter.mp hgr).1
    · exact Or.inl hgr
  | remove b g =>
    simp only [apply] at hgr; split_ifs at hgr
    · exact Or.inl (List.mem_filter.mp hgr).1
    · exact Or.inl hgr
  | removeMember b m =>
    simp only [apply] at hgr; split_ifs at hgr
    · exact Or.inl (List.mem_filter.mp hgr).1
    · exact Or.inl hgr

theorem accept_needs_secret (s : St K T L N) (g : K) (sec : S) (n : N) (t : ℕ) :
    ∀ gr ∈ (apply lockOf cap window s (.accept g sec n t)).grants, gr ∉ s.grants →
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

theorem record_alone_not_enough (s : St K T L N) (g : K) (sec : S) (n : N) (t : ℕ)
    (no : ∀ i ∈ s.invites, i.lock ≠ lockOf sec) : apply lockOf cap window s (.accept g sec n t) = s := by
  simp only [apply]
  split
  · rename_i i hi
    exact absurd (by simpa using List.find?_some hi) (no i (List.mem_of_find?_eq_some hi))
  · rfl

theorem revoke_is_immediate (s : St K T L N) (b g : K) (t : T)
    (ok : b ∈ s.members ∧ (manages s b t ∨ ∃ gr ∈ s.grants, gr.guest = g ∧ gr.thing = t ∧ gr.by_ = b)) :
    ¬ reach (apply lockOf cap window s (.revoke b g t)) g t := by
  simp only [apply, ok, and_self, ite_true, reach]
  rintro ⟨gr, hgr, rfl, rfl⟩
  simp at hgr

/-- Out stays out: a guest who does not reach a thing reaches it after any step but their own
accept of an open invite to that thing, made with that invite's secret. -/
theorem revoked_stays_out (s : St K T L N) (g : K) (t : T) (out : ¬ reach s g t) (st : Step K T S L N)
    (notBack : ∀ sec n tm, st = .accept g sec n tm → ∀ i ∈ s.invites, i.lock = lockOf sec → i.thing ≠ t) :
    ¬ reach (apply lockOf cap window s st) g t := by
  unfold reach at *
  rintro ⟨gr, hgr, hg, ht⟩
  apply out
  cases st with
  | create b t' => simp only [apply] at hgr; split_ifs at hgr <;> exact ⟨gr, hgr, hg, ht⟩
  | invite b t' l => simp only [apply] at hgr; split_ifs at hgr <;> exact ⟨gr, hgr, hg, ht⟩
  | accept b sec n tm =>
    simp only [apply] at hgr; split at hgr
    · rename_i i hi
      split_ifs at hgr
      · rcases List.mem_cons.mp hgr with rfl | e
        · simp only at hg ht; subst hg
          exact absurd ht (notBack sec n tm rfl i (List.mem_of_find?_eq_some hi) (by simpa using List.find?_some hi))
        · exact ⟨gr, e, hg, ht⟩
      · exact ⟨gr, hgr, hg, ht⟩
    · exact ⟨gr, hgr, hg, ht⟩
  | revoke b g' t' =>
    simp only [apply] at hgr; split_ifs at hgr
    · exact ⟨gr, (List.mem_filter.mp hgr).1, hg, ht⟩
    · exact ⟨gr, hgr, hg, ht⟩
  | chipIn b t' => simp only [apply] at hgr; split_ifs at hgr <;> exact ⟨gr, hgr, hg, ht⟩
  | share b k t' => simp only [apply] at hgr; split_ifs at hgr <;> exact ⟨gr, hgr, hg, ht⟩
  | claim k n => simp only [apply] at hgr; split_ifs at hgr <;> exact ⟨gr, hgr, hg, ht⟩
  | close g' =>
    simp only [apply] at hgr; split_ifs at hgr
    · exact ⟨gr, (List.mem_filter.mp hgr).1, hg, ht⟩
    · exact ⟨gr, hgr, hg, ht⟩
  | remove b g' =>
    simp only [apply] at hgr; split_ifs at hgr
    · exact ⟨gr, (List.mem_filter.mp hgr).1, hg, ht⟩
    · exact ⟨gr, hgr, hg, ht⟩
  | removeMember b m =>
    simp only [apply] at hgr; split_ifs at hgr
    · exact ⟨gr, (List.mem_filter.mp hgr).1, hg, ht⟩
    · exact ⟨gr, hgr, hg, ht⟩

/-- Every open invite was opened by a member, and every grant names a member as its maker and a
non-member as its guest: kept by every step while members stay members. -/
def granted (s : St K T L N) : Prop :=
  (∀ i ∈ s.invites, i.by_ ∈ s.members) ∧ ∀ gr ∈ s.grants, gr.by_ ∈ s.members ∧ gr.guest ∉ s.members

theorem granted_kept (s : St K T L N) (inv : granted s) (st : Step K T S L N) :
    granted (apply lockOf cap window s st) := by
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
  | accept b sec n t =>
    simp only [apply]; split
    · rename_i i hfind
      split_ifs with c
      · refine ⟨fun x hx => hi x (List.mem_of_mem_erase hx), ?_⟩
        intro gr hgr; rcases List.mem_cons.mp hgr with rfl | e
        · exact ⟨c.2.1, c.1⟩
        · exact hg gr e
      · exact ⟨hi, hg⟩
    · exact ⟨hi, hg⟩
  | revoke b g t =>
    simp only [apply]; split_ifs
    · exact ⟨hi, fun gr h => hg gr (List.mem_filter.mp h).1⟩
    · exact ⟨hi, hg⟩
  | chipIn b t => simp only [apply]; split_ifs <;> exact ⟨hi, hg⟩
  | share b k t => simp only [apply]; split_ifs <;> exact ⟨hi, hg⟩
  | claim k n => simp only [apply]; split_ifs <;> exact ⟨hi, hg⟩
  | close g =>
    simp only [apply]; split_ifs
    · exact ⟨fun i h => by simpa using hi i h, fun gr h => by simpa using hg gr (List.mem_filter.mp h).1⟩
    · exact ⟨hi, hg⟩
  | remove b g =>
    simp only [apply]; split_ifs
    · exact ⟨fun i h => by simpa using hi i h, fun gr h => by simpa using hg gr (List.mem_filter.mp h).1⟩
    · exact ⟨hi, hg⟩
  | removeMember b m =>
    simp only [apply]; split_ifs
    · refine ⟨fun i h => ?_, fun gr h => ?_⟩
      · obtain ⟨hin, hne⟩ := List.mem_filter.mp h
        exact List.mem_filter.mpr ⟨hi i hin, by simpa using hne⟩
      · obtain ⟨hin, hne⟩ := List.mem_filter.mp h
        obtain ⟨hb, hgm⟩ := hg gr hin
        exact ⟨List.mem_filter.mpr ⟨hb, by simpa using hne⟩, fun e => hgm (List.mem_filter.mp e).1⟩
    · exact ⟨hi, hg⟩

/-! ### Usernames: one namespace, never freed -/

/-- No two holders of one name. -/
def namesUnique (s : St K T L N) : Prop := ∀ p ∈ s.names, ∀ q ∈ s.names, p.1 = q.1 → p = q

/-- The names a step leaves are the names before, and at most one new name nobody held. -/
theorem names_grow (s : St K T L N) (st : Step K T S L N) :
    (apply lockOf cap window s st).names = s.names ∨
      ∃ n k, nameFree s n ∧ (apply lockOf cap window s st).names = (n, k) :: s.names := by
  cases st with
  | create b t => simp only [apply]; split_ifs <;> exact Or.inl rfl
  | invite b t l => simp only [apply]; split_ifs <;> exact Or.inl rfl
  | accept g sec n t =>
    simp only [apply]; split
    · split_ifs with c
      · simp only [withName]; split_ifs with hg
        · exact Or.inl rfl
        · exact Or.inr ⟨n, g, (c.2.2.2.resolve_left hg).1, rfl⟩
      · exact Or.inl rfl
    · exact Or.inl rfl
  | revoke b g t => simp only [apply]; split_ifs <;> exact Or.inl rfl
  | chipIn b t => simp only [apply]; split_ifs <;> exact Or.inl rfl
  | share b k t => simp only [apply]; split_ifs <;> exact Or.inl rfl
  | claim k n =>
    simp only [apply]; split_ifs with c
    · exact Or.inr ⟨n, k, c.2, rfl⟩
    · exact Or.inl rfl
  | close g => simp only [apply]; split_ifs <;> exact Or.inl rfl
  | remove b g => simp only [apply]; split_ifs <;> exact Or.inl rfl
  | removeMember b m => simp only [apply]; split_ifs <;> exact Or.inl rfl

theorem names_unique_kept (s : St K T L N) (h : namesUnique s) (st : Step K T S L N) :
    namesUnique (apply lockOf cap window s st) := by
  unfold namesUnique at *
  rcases names_grow lockOf cap window s st with e | ⟨n, k, free, e⟩
  · rw [e]; exact h
  · rw [e]
    intro p hp q hq hpq
    rcases List.mem_cons.mp hp with rfl | hp' <;> rcases List.mem_cons.mp hq with rfl | hq'
    · rfl
    · exact absurd hpq.symm (free q hq')
    · exact absurd hpq (free p hp')
    · exact h p hp' q hq' hpq

theorem name_kept (s : St K T L N) (st : Step K T S L N) (p : N × K) (hp : p ∈ s.names) :
    p ∈ (apply lockOf cap window s st).names := by
  rcases names_grow lockOf cap window s st with e | ⟨n, k, -, e⟩
  · rw [e]; exact hp
  · rw [e]; exact List.mem_cons_of_mem _ hp

/-- Once `g` (a guest, say) holds `n`, after any step `n` is held by `g` and nobody else: a
member's claim of it is refused. -/
theorem name_stays_its_holders (s : St K T L N) (h : namesUnique s) (st : Step K T S L N)
    (n : N) (g : K) (hg : (n, g) ∈ s.names) :
    ∀ k, (n, k) ∈ (apply lockOf cap window s st).names → k = g := by
  intro k hk
  have := names_unique_kept lockOf cap window s h st (n, k) hk (n, g) (name_kept lockOf cap window s st _ hg) rfl
  simpa using this

/-- A member's claim of a name a guest holds changes nothing. -/
theorem claim_of_held_refused (s : St K T L N) (k g : K) (n : N) (hg : (n, g) ∈ s.names) :
    apply lockOf cap window s (.claim k n) = s := by
  simp only [apply]
  rw [ite_eq_right_iff]
  rintro ⟨-, free⟩
  exact absurd rfl (free _ hg)

/-- Every guest holds a username. -/
def guestsNamed (s : St K T L N) : Prop := ∀ g ∈ s.guests, ∃ n, (n, g) ∈ s.names

theorem guests_named_kept (s : St K T L N) (h : guestsNamed s) (st : Step K T S L N) :
    guestsNamed (apply lockOf cap window s st) := by
  intro g hg
  have keep : ∀ g ∈ s.guests, ∃ n, (n, g) ∈ (apply lockOf cap window s st).names := fun g hg' =>
    let ⟨n, hn⟩ := h g hg'
    ⟨n, name_kept lockOf cap window s st _ hn⟩
  cases st with
  | create b t => simp only [apply] at hg ⊢; split_ifs at hg ⊢ <;> exact h g hg
  | invite b t l => simp only [apply] at hg ⊢; split_ifs at hg ⊢ <;> exact h g hg
  | accept g' sec n =>
    clear keep
    simp only [apply] at hg ⊢
    rcases hf : s.invites.find? (fun i => i.lock = lockOf sec) with _ | i
    · simp only [hf] at hg ⊢; exact h g hg
    · simp only [hf] at hg ⊢
      split_ifs at hg ⊢ with c
      · rcases List.mem_cons.mp hg with rfl | e
        · simp only [withName]; split_ifs with hin
          · exact h _ hin
          · exact ⟨n, List.mem_cons_self⟩
        · obtain ⟨m, hm⟩ := h g e
          refine ⟨m, ?_⟩
          simp only [withName]; split_ifs
          · exact hm
          · exact List.mem_cons_of_mem _ hm
      · exact h g hg
  | revoke b g' t => simp only [apply] at hg ⊢; split_ifs at hg ⊢ <;> exact h g hg
  | chipIn b t => simp only [apply] at hg ⊢; split_ifs at hg ⊢ <;> exact h g hg
  | share b k t => simp only [apply] at hg ⊢; split_ifs at hg ⊢ <;> exact h g hg
  | claim k n => exact keep g (by simp only [apply] at hg; split_ifs at hg <;> exact hg)
  | close g' =>
    simp only [apply] at hg ⊢; split_ifs at hg ⊢
    · simpa using h g (List.mem_filter.mp hg).1
    · exact h g hg
  | remove b g' =>
    simp only [apply] at hg ⊢; split_ifs at hg ⊢
    · simpa using h g (List.mem_filter.mp hg).1
    · exact h g hg
  | removeMember b m => simp only [apply] at hg ⊢; split_ifs at hg ⊢ <;> exact h g hg

/-! ### No auto-close -/

/-- A guest stays a guest through every step but its own close or an admin's remove of it:
no step closes a guest for time unused or for reaching nothing. -/
theorem guest_stays (s : St K T L N) (st : Step K T S L N) (g : K) (hg : g ∈ s.guests)
    (notClosed : st ≠ .close g) (notRemoved : ∀ b, st ≠ .remove b g) :
    g ∈ (apply lockOf cap window s st).guests := by
  cases st with
  | create b t => simp only [apply]; split_ifs <;> exact hg
  | invite b t l => simp only [apply]; split_ifs <;> exact hg
  | accept g' sec n =>
    simp only [apply]; split
    · split_ifs
      · exact List.mem_cons_of_mem _ hg
      · exact hg
    · exact hg
  | revoke b g' t => simp only [apply]; split_ifs <;> exact hg
  | chipIn b t => simp only [apply]; split_ifs <;> exact hg
  | share b k t => simp only [apply]; split_ifs <;> exact hg
  | claim k n => simp only [apply]; split_ifs <;> exact hg
  | close g' =>
    have ne : g' ≠ g := fun e => notClosed (by rw [e])
    simp only [apply]; split_ifs
    · simp only [drop_guests, List.mem_filter, decide_eq_true_eq]
      exact ⟨hg, fun e => ne e.symm⟩
    · exact hg
  | remove b g' =>
    have ne : g' ≠ g := fun e => notRemoved b (by rw [e])
    simp only [apply]; split_ifs
    · simp only [drop_guests, List.mem_filter, decide_eq_true_eq]
      exact ⟨hg, fun e => ne e.symm⟩
    · exact hg
  | removeMember b m => simp only [apply]; split_ifs <;> exact hg

/-- A member's invite is enough: who the admins are changes nothing an accept does. -/
theorem accept_needs_no_admin (s : St K T L N) (a : List K) (g : K) (sec : S) (n : N) (t : ℕ) :
    apply lockOf cap window { s with admins := a } (.accept g sec n t) =
      { apply lockOf cap window s (.accept g sec n t) with admins := a } := by
  unfold apply
  rcases hf : s.invites.find? (fun i => i.lock = lockOf sec) with _ | i
  · simp only [hf]
  · dsimp only
    simp only [hf]
    by_cases c : g ∉ s.members ∧ i.by_ ∈ s.members ∧ g ∉ s.gone ∧
        (g ∈ s.guests ∨ (nameFree s n ∧ brought s i.by_ < cap ∧ recent window s i.by_ t < cap))
    · have c' : g ∉ s.members ∧ i.by_ ∈ s.members ∧ g ∉ s.gone ∧
          (g ∈ s.guests ∨ (nameFree { s with admins := a } n ∧ brought { s with admins := a } i.by_ < cap ∧
            recent window { s with admins := a } i.by_ t < cap)) := c
      rw [if_pos c', if_pos c]; rfl
    · have c' : ¬ (g ∉ s.members ∧ i.by_ ∈ s.members ∧ g ∉ s.gone ∧
          (g ∈ s.guests ∨ (nameFree { s with admins := a } n ∧ brought { s with admins := a } i.by_ < cap ∧
            recent window { s with admins := a } i.by_ t < cap))) := c
      rw [if_neg c', if_neg c]

/-! ### A member's guests are capped, and go no further than the member -/

theorem guests_capped_kept (s : St K T L N) (h : ∀ m, brought s m ≤ cap) (st : Step K T S L N) :
    ∀ m, brought (apply lockOf cap window s st) m ≤ cap := by
  intro m
  have sub : ∀ g, brought (drop s g) m ≤ cap := fun g => by
    unfold brought; simp only [drop_inviters]
    exact le_trans ((List.filter_sublist (l := s.inviters)).filter _).length_le (h m)
  cases st with
  | create b t => simp only [apply]; split_ifs <;> exact h m
  | invite b t l => simp only [apply]; split_ifs <;> exact h m
  | accept g sec n t =>
    simp only [apply]; split
    · rename_i i _
      split_ifs with c
      · unfold brought; simp only [withInviter]; split_ifs with hg
        · exact h m
        · have lt := (c.2.2.2.resolve_left hg).2.1
          by_cases e : i.by_ = m
          · subst e; simp only [List.filter_cons, decide_true, ite_true, List.length_cons]
            exact lt
          · simp only [List.filter_cons, e, decide_false]
            exact h m
      · exact h m
    · exact h m
  | revoke b g t => simp only [apply]; split_ifs <;> exact h m
  | chipIn b t => simp only [apply]; split_ifs <;> exact h m
  | share b k t => simp only [apply]; split_ifs <;> exact h m
  | claim k n => simp only [apply]; split_ifs <;> exact h m
  | close g => simp only [apply]; split_ifs <;> [exact sub g; exact h m]
  | remove b g => simp only [apply]; split_ifs <;> [exact sub g; exact h m]
  | removeMember b m' => simp only [apply]; split_ifs <;> exact h m

/-- An accept makes a new guest only while fewer than `cap` guests of its inviter were made in
the `window` before it, gone ones included. -/
theorem accept_rate_limited (s : St K T L N) (g : K) (sec : S) (n : N) (t : ℕ)
    (hnew : g ∉ s.guests) (hg : g ∈ (apply lockOf cap window s (.accept g sec n t)).guests) :
    ∃ i ∈ s.invites, i.lock = lockOf sec ∧ recent window s i.by_ t < cap := by
  simp only [apply] at hg; split at hg
  · rename_i i hi
    split_ifs at hg with c
    · exact ⟨i, List.mem_of_find?_eq_some hi, by simpa using List.find?_some hi,
        (c.2.2.2.resolve_left hnew).2.2⟩
    · exact absurd hg hnew
  · exact absurd hg hnew

/-- Closing a guest frees no place in its inviter's window. -/
theorem close_frees_no_slot (s : St K T L N) (g m : K) (t : ℕ) :
    recent window (apply lockOf cap window s (.close g)) m t = recent window s m t := by
  simp only [apply]; split_ifs <;> rfl

/-- Nor does an admin's removal of it. -/
theorem remove_frees_no_slot (s : St K T L N) (b g m : K) (t : ℕ) :
    recent window (apply lockOf cap window s (.remove b g)) m t = recent window s m t := by
  simp only [apply]; split_ifs <;> rfl

theorem removed_members_invites_gone (s : St K T L N) (b m : K) (ok : b ∈ s.admins ∧ m ∈ s.members) :
    ∀ i ∈ (apply lockOf cap window s (.removeMember b m)).invites, i.by_ ≠ m := by
  intro i hi
  simp only [apply, ok, and_self, ite_true] at hi
  simpa using (List.mem_filter.mp hi).2

/-- A grant an accept adds is by the invite of a member at that step: after a member is removed,
no link of theirs grants anything. -/
theorem accept_by_members_invite (s : St K T L N) (g : K) (sec : S) (n : N) (t : ℕ) :
    ∀ gr ∈ (apply lockOf cap window s (.accept g sec n t)).grants, gr ∉ s.grants → gr.by_ ∈ s.members := by
  intro gr hgr hnew
  simp only [apply] at hgr; split at hgr
  · split_ifs at hgr with c
    · rcases List.mem_cons.mp hgr with rfl | e
      · exact c.2.1
      · exact absurd e hnew
    · exact absurd hgr hnew
  · exact absurd hgr hnew

end

end Accounts.Guests
