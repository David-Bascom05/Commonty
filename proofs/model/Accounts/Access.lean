import Accounts.Org

/-!
accounts.md "What is proved", items 9 to 12: the access ladder, grants, teams and the key sets
that follow them, as `accounts-core`'s `access::act` runs them.

The record is roles (`Accounts.Organisation`'s rules, reused as they are), teams, grants, key
sets (one per service, and one per thing while a grant on it is there) and one epoch counter
that only goes up. A change is checked (`Allowed`: the checks of `access::change`, and
`org::act`'s for role changes) and applied as `act` does (`after`): the change itself, then
every key set someone in `affected` stopped reaching takes a fresh epoch from the counter
(`bump`), thing sets whose last grant went are dropped (`freeUnused`), and thing sets someone
now needs are made at fresh epochs (`makeSets`). After every change everyone is handed
`keysFor`, the sets they reach; `got` records every hand-out.

Adversary: anyone sends any change, in any order, as often as they like (a run is any list of
(signer, change) pairs); a change counts as its signer's. Refusals for room (`Full`) and for
the counter running out (`Exhausted`) are left out of `step`: the model takes every change
the rules allow, a superset of what the code takes, so every safety theorem holds of the code
too; `revocation_never_full` and `revocation_fits` show they never refuse a taking back.
`Succeed` (ownership passing on) is a fixed function of the names log in the code; here its
outcome is any new roles for the same people, which covers it.

* `holds_iff`, `keysFor_spec`, `given_reached`, `keys_inside_service` (item 9).
* `lost_in_affected`, `stop_step`, `stopped_cannot_open`, `counter_mono` (item 10).
* `no_self_raise` (item 11).
* `last_owner_stays` (item 12).
* `keys_le`, `revocation_never_full`, `revocation_fits`: sets never outnumber services plus
  grants; a taking back the rules allow is never refused for room, nor for the counter while
  it is below its bound by the record's sets and grants.
-/

set_option linter.unusedSectionVars false
set_option linter.unusedTactic false
set_option linter.unusedSimpArgs false
set_option linter.dupNamespace false

noncomputable section

namespace Accounts.Access

open Classical
open Accounts.Organisation (Role Mem)

inductive Rung where
  | read | comment | write | manage | owner
  deriving DecidableEq

def level : Rung → ℕ
  | .read => 1
  | .comment => 2
  | .write => 3
  | .manage => 4
  | .owner => 5

/-- `access::default_rung`. -/
def defaultRung : Role → Rung
  | .owner => .owner
  | .admin => .manage
  | .member => .write
  | .guest => .read

def roleLevel (r : Role) : ℕ := level (defaultRung r)

theorem level_pos (r : Rung) : 1 ≤ level r := by cases r <;> decide

theorem roleLevel_mono {r r' : Role} (h : Organisation.rank r ≤ Organisation.rank r') :
    roleLevel r ≤ roleLevel r' := by
  cases r <;> cases r' <;> simp_all [roleLevel, level, defaultRung, Organisation.rank]

inductive Where (Svc Thing : Type) where
  | everything
  | service (s : Svc)
  | thing (s : Svc) (t : Thing)
  deriving DecidableEq

variable {Key Svc Thing : Type} [DecidableEq Key]

/-- `access::covers`: whether `outer` reaches all of `inner`. -/
def covers : Where Svc Thing → Where Svc Thing → Prop
  | .everything, _ => True
  | .service s, .service t => s = t
  | .service s, .thing t _ => s = t
  | .service _, .everything => False
  | .thing s a, .thing t b => s = t ∧ a = b
  | .thing _ _, _ => False

def IsThing : Where Svc Thing → Prop
  | .thing _ _ => True
  | _ => False

inductive Who (Key : Type) where
  | person (k : Key)
  | team (t : ℕ)
  deriving DecidableEq

structure Grant (Key Svc Thing : Type) where
  who : Who Key
  rung : Rung
  place : Where Svc Thing

structure Team (Key : Type) where
  id : ℕ
  people : List Key

structure KeySet (Svc Thing : Type) where
  place : Where Svc Thing
  epoch : ℕ

structure Record (Key Svc Thing : Type) where
  org : Organisation.Org Key
  teams : List (Team Key)
  grants : List (Grant Key Svc Thing)
  keys : List (KeySet Svc Thing)
  /-- the next epoch handed to any key set (`next_epoch`) -/
  nextEpoch : ℕ
  nextTeam : ℕ
  closed : Bool
  /-- every key hand-out: (person, set, epoch) -/
  got : Key → Where Svc Thing → ℕ → Prop

inductive Op (Key Svc Thing : Type) where
  | add (k : Key) (r : Role)
  | setRole (k : Key) (r : Role)
  | remove (k : Key)
  | leave
  | configure (st : Organisation.Settings)
  | grant (g : Grant Key Svc Thing)
  | ungrant (who : Who Key) (w : Where Svc Thing)
  | addTeam
  | dropTeam (t : ℕ)
  | join (t : ℕ) (k : Key)
  | part (t : ℕ) (k : Key)
  | succeed (rs : List Role)
  | close

/-- `access::in_team`. -/
def InTeam (teams : List (Team Key)) (t : ℕ) (k : Key) : Prop :=
  ∃ T ∈ teams, T.id = t ∧ k ∈ T.people

/-- `access::reaches_person`: whether a grant to `who` is to `k`, itself or through a team. -/
def Reaches (teams : List (Team Key)) : Who Key → Key → Prop
  | .person p, k => p = k
  | .team t, k => InTeam teams t k

def fmax (l : List ℕ) : ℕ := l.foldr max 0

/-- Every rung `k` has over all of `w`: its role's default and every grant reaching it there. -/
def levels (s : Record Key Svc Thing) (k : Key) (w : Where Svc Thing) : List ℕ :=
  (s.org.members.filter fun p => decide (p.1 = k)).map (fun p => roleLevel p.2) ++
  (s.grants.filter fun g => decide (covers g.place w ∧ Reaches s.teams g.who k)).map
    (fun g => level g.rung)

/-- `access::rung_level` (0: nothing reaches). -/
def rungLevel (s : Record Key Svc Thing) (k : Key) (w : Where Svc Thing) : ℕ :=
  fmax (levels s k w)

/-- `access::holds`. -/
def Holds (s : Record Key Svc Thing) (k : Key) (w : Where Svc Thing) : Prop :=
  s.closed = false ∧ 1 ≤ rungLevel s k w

/-- `access::keys_for`: the key sets `k` is given. -/
def keysFor (s : Record Key Svc Thing) (k : Key) : List (KeySet Svc Thing) :=
  s.keys.filter fun ks => decide (Holds s k ks.place)

def MayManage (s : Record Key Svc Thing) (a : Key) (w : Where Svc Thing) : Prop :=
  level .manage ≤ rungLevel s a w

/-- `access::belongs`. -/
def Belongs (s : Record Key Svc Thing) (k : Key) : Prop :=
  Mem s.org k ∨ (∃ g ∈ s.grants, g.who = .person k) ∨ ∃ T ∈ s.teams, k ∈ T.people

def SameGrant (g : Grant Key Svc Thing) (who : Who Key) (w : Where Svc Thing) : Prop :=
  g.who = who ∧ g.place = w

/-- The checks of `access::change` (and `org::act` for role changes). -/
def Allowed (s : Record Key Svc Thing) (a : Key) : Op Key Svc Thing → Prop
  | .add k r => k ≠ a ∧ Organisation.Allowed s.org a (.add k r)
  | .setRole k r => Organisation.Allowed s.org a (.setRole k r)
  | .configure st => Organisation.Allowed s.org a (.configure st)
  | .remove k => k ≠ a ∧
      (if Mem s.org k then Organisation.Allowed s.org a (.remove k)
       else Belongs s k ∧ (∀ g ∈ s.grants, g.who = .person k → MayManage s a g.place) ∧
         ((∃ T ∈ s.teams, k ∈ T.people) → MayManage s a .everything))
  | .leave => Belongs s a ∧ (Mem s.org a → Organisation.Allowed s.org a .leave)
  | .grant g => ¬ Reaches s.teams g.who a ∧ (∀ t, g.who = .team t → ∃ T ∈ s.teams, T.id = t) ∧
      MayManage s a g.place ∧ level g.rung ≤ rungLevel s a g.place ∧
      level g.rung ≤ level .manage ∧
      ∀ g' ∈ s.grants, SameGrant g' g.who g.place → level g'.rung ≤ rungLevel s a g.place
  | .ungrant who w => ∃ g ∈ s.grants, SameGrant g who w ∧
      (who = .person a ∨ (MayManage s a w ∧ level g.rung ≤ rungLevel s a w))
  | .addTeam => MayManage s a .everything
  | .dropTeam t => MayManage s a .everything ∧ ∃ T ∈ s.teams, T.id = t
  | .join t k => k ≠ a ∧ MayManage s a .everything ∧ (∃ T ∈ s.teams, T.id = t) ∧
      ¬ InTeam s.teams t k
  | .part t k => (k = a ∨ MayManage s a .everything) ∧ InTeam s.teams t k
  | .succeed rs => Belongs s a ∧ rs.length = s.org.members.length
  | .close => (a, .owner) ∈ s.org.members

/-- `drop_person`: out of every grant of its own and every team. -/
def dropPerson (s : Record Key Svc Thing) (k : Key) : Record Key Svc Thing :=
  { s with
    grants := s.grants.filter fun g => decide (g.who ≠ .person k)
    teams := s.teams.map fun T => { T with people := T.people.filter fun p => decide (p ≠ k) } }

def roleOp (s : Record Key Svc Thing) (a : Key) (op : Organisation.Op Key) :
    Record Key Svc Thing :=
  { s with org := Organisation.effect s.org a op }

/-- `access::change`, the change itself (it touches no key set). -/
def change (s : Record Key Svc Thing) (a : Key) : Op Key Svc Thing → Record Key Svc Thing
  | .add k r => roleOp s a (.add k r)
  | .setRole k r => roleOp s a (.setRole k r)
  | .configure st => roleOp s a (.configure st)
  | .remove k => dropPerson (if Mem s.org k then roleOp s a (.remove k) else s) k
  | .leave => dropPerson (if Mem s.org a then roleOp s a .leave else s) a
  | .grant g =>
      if ∃ g' ∈ s.grants, SameGrant g' g.who g.place then
        { s with grants := s.grants.map fun g' =>
            if SameGrant g' g.who g.place then { g' with rung := g.rung } else g' }
      else { s with grants := s.grants ++ [g] }
  | .ungrant who w => { s with grants := s.grants.filter fun g => decide (¬ SameGrant g who w) }
  | .addTeam => { s with teams := s.teams ++ [⟨s.nextTeam, []⟩], nextTeam := s.nextTeam + 1 }
  | .dropTeam t => { s with grants := s.grants.filter (fun g => decide (g.who ≠ .team t)),
                            teams := s.teams.filter fun T => decide (T.id ≠ t) }
  | .join t k => { s with teams := s.teams.map fun T =>
      if T.id = t then { T with people := T.people ++ [k] } else T }
  | .part t k => { s with teams := s.teams.map fun T =>
      if T.id = t then { T with people := T.people.filter fun p => decide (p ≠ k) } else T }
  | .succeed rs => { s with org := { s.org with members := (s.org.members.map Prod.fst).zip rs } }
  | .close => { s with closed := true }

def teamPeople (teams : List (Team Key)) (t : ℕ) : List Key :=
  (teams.filter fun T => decide (T.id = t)).flatMap (·.people)

/-- `access::affected`: the people whose reach a change can take away. -/
def affected (s : Record Key Svc Thing) (a : Key) : Op Key Svc Thing → List Key
  | .remove k => [k]
  | .leave => [a]
  | .part _ k => [k]
  | .ungrant (.person p) _ => [p]
  | .ungrant (.team t) _ => teamPeople s.teams t
  | .dropTeam t => teamPeople s.teams t
  | _ => []

/-- `access::gaining`. -/
def gaining (s : Record Key Svc Thing) : Op Key Svc Thing → List Key
  | .join _ k => [k]
  | .grant ⟨.person p, _, _⟩ => [p]
  | .grant ⟨.team t, _, _⟩ => teamPeople s.teams t
  | _ => []

def placesOf (grants : List (Grant Key Svc Thing)) (who : Who Key) : List (Where Svc Thing) :=
  (grants.filter fun g => decide (g.who = who)).map (·.place)

/-- `access::emptied`. -/
def emptied (s : Record Key Svc Thing) (a : Key) : Op Key Svc Thing → List (Where Svc Thing)
  | .ungrant _ w => [w]
  | .remove k => placesOf s.grants (.person k)
  | .leave => placesOf s.grants (.person a)
  | .dropTeam t => placesOf s.grants (.team t)
  | _ => []

/-- Someone in `ps` reached `w` before and does not after. -/
def Lost (s s1 : Record Key Svc Thing) (ps : List Key) (w : Where Svc Thing) : Prop :=
  ∃ p ∈ ps, Holds s p w ∧ ¬ Holds s1 p w

/-- `move_epochs`: each set some `L` marks takes the counter's next epoch, in order. -/
def bump (L : Where Svc Thing → Prop) : ℕ → List (KeySet Svc Thing) → List (KeySet Svc Thing) × ℕ
  | n, [] => ([], n)
  | n, ks :: rest =>
    if L ks.place then (⟨ks.place, n⟩ :: (bump L (n + 1) rest).1, (bump L (n + 1) rest).2)
    else (ks :: (bump L n rest).1, (bump L n rest).2)

/-- `free_unused`: the set of a thing whose last grant went is dropped. -/
def freeUnused (grants : List (Grant Key Svc Thing)) (places : List (Where Svc Thing))
    (keys : List (KeySet Svc Thing)) : List (KeySet Svc Thing) :=
  keys.filter fun ks =>
    decide (¬ (ks.place ∈ places ∧ IsThing ks.place ∧ ¬ ∃ g ∈ grants, g.place = ks.place))

/-- `needed_by`: thing grants reaching `p` where its service's keys do not. -/
def Needs (s : Record Key Svc Thing) (p : Key) (g : Grant Key Svc Thing) : Prop :=
  Reaches s.teams g.who p ∧ ∃ sv t, g.place = .thing sv t ∧ ¬ Holds s p (.service sv)

def needed (s : Record Key Svc Thing) (ps : List Key) : List (Where Svc Thing) :=
  ps.flatMap fun p => (s.grants.filter fun g => decide (Needs s p g)).map (·.place)

/-- `make_sets`: every needed thing without a set gets one, at a fresh epoch. -/
def makeSets : List (Where Svc Thing) → List (KeySet Svc Thing) → ℕ → List (KeySet Svc Thing) × ℕ
  | [], keys, n => (keys, n)
  | w :: ws, keys, n =>
    if IsThing w ∧ ¬ ∃ ks ∈ keys, ks.place = w then makeSets ws (keys ++ [⟨w, n⟩]) (n + 1)
    else makeSets ws keys n

/-- `access::act` once accepted, then the hand-out of `keysFor` to everyone. -/
def after (s : Record Key Svc Thing) (a : Key) (op : Op Key Svc Thing) : Record Key Svc Thing :=
  let s1 := change s a op
  let b := bump (Lost s s1 (affected s a op)) s.nextEpoch s1.keys
  let k2 := freeUnused s1.grants (emptied s a op) b.1
  let m1 := makeSets (needed s1 (affected s a op)) k2 b.2
  let m2 := makeSets (needed s1 (gaining s op)) m1.1 m1.2
  { s1 with keys := m2.1, nextEpoch := m2.2,
            got := fun k w e => s.got k w e ∨
              ∃ ks ∈ m2.1, ks.place = w ∧ ks.epoch = e ∧ Holds s1 k w }

def Accepts (s : Record Key Svc Thing) (a : Key) (op : Op Key Svc Thing) : Prop :=
  s.closed = false ∧ Allowed s a op

def step (s : Record Key Svc Thing) (x : Key × Op Key Svc Thing) : Record Key Svc Thing :=
  if Accepts s x.1 x.2 then after s x.1 x.2 else s

def run (s : Record Key Svc Thing) (xs : List (Key × Op Key Svc Thing)) : Record Key Svc Thing :=
  xs.foldl step s

/-- The invariant: roles listed once each (`Organisation.Inv`), one key set per place, every
epoch handed out or held below the counter, grants at or below Manage, and every set a
service's (one of `svcs`) or a thing's with a grant on it. -/
def Inv (svcs : List Svc) (s : Record Key Svc Thing) : Prop :=
  Organisation.Inv s.org ∧ (s.keys.map (·.place)).Nodup ∧
  (∀ k w e, s.got k w e → e < s.nextEpoch) ∧ (∀ ks ∈ s.keys, ks.epoch < s.nextEpoch) ∧
  (∀ g ∈ s.grants, level g.rung ≤ level .manage) ∧
  ∀ ks ∈ s.keys, (∃ sv ∈ svcs, ks.place = .service sv) ∨
    (IsThing ks.place ∧ ∃ g ∈ s.grants, g.place = ks.place)

/-! ## Rungs -/

theorem le_fmax {l : List ℕ} {n : ℕ} (h : n ∈ l) : n ≤ fmax l := by
  induction l with
  | nil => cases h
  | cons x l ih =>
    simp only [fmax, List.foldr_cons] at *
    rcases List.mem_cons.1 h with rfl | h
    · exact le_max_left _ _
    · exact (ih h).trans (le_max_right _ _)

theorem fmax_le {l : List ℕ} {b : ℕ} (h : ∀ n ∈ l, n ≤ b) : fmax l ≤ b := by
  induction l with
  | nil => exact Nat.zero_le _
  | cons x l ih =>
    simp only [fmax, List.foldr_cons] at *
    exact max_le (h x List.mem_cons_self) (ih fun n hn => h n (List.mem_cons_of_mem _ hn))

theorem fmax_mem_or_zero (l : List ℕ) : fmax l = 0 ∨ fmax l ∈ l := by
  induction l with
  | nil => exact Or.inl rfl
  | cons x l ih =>
    simp only [fmax, List.foldr_cons] at *
    rcases le_total x (List.foldr max 0 l) with h | h
    · rw [max_eq_right h]
      rcases ih with h0 | h0
      · rw [h0]; rw [h0] at h; right; rw [Nat.le_zero.1 h]; exact List.mem_cons_self
      · exact Or.inr (List.mem_cons_of_mem _ h0)
    · rw [max_eq_left h]; exact Or.inr List.mem_cons_self

theorem mem_levels {s : Record Key Svc Thing} {k : Key} {w : Where Svc Thing} {n : ℕ} :
    n ∈ levels s k w ↔ (∃ r, (k, r) ∈ s.org.members ∧ n = roleLevel r) ∨
      ∃ g ∈ s.grants, covers g.place w ∧ Reaches s.teams g.who k ∧ n = level g.rung := by
  simp only [levels, List.mem_append, List.mem_map, List.mem_filter, decide_eq_true_eq]
  constructor
  · rintro (⟨p, ⟨hp, rfl⟩, rfl⟩ | ⟨g, ⟨hg, hc, hr⟩, rfl⟩)
    · exact Or.inl ⟨p.2, hp, rfl⟩
    · exact Or.inr ⟨g, hg, hc, hr, rfl⟩
  · rintro (⟨r, hr, rfl⟩ | ⟨g, hg, hc, hr, rfl⟩)
    · exact Or.inl ⟨(k, r), ⟨hr, rfl⟩, rfl⟩
    · exact Or.inr ⟨g, ⟨hg, hc, hr⟩, rfl⟩

theorem one_le_rungLevel {s : Record Key Svc Thing} {k : Key} {w : Where Svc Thing} :
    1 ≤ rungLevel s k w ↔ Mem s.org k ∨
      ∃ g ∈ s.grants, covers g.place w ∧ Reaches s.teams g.who k := by
  constructor
  · intro h
    rcases fmax_mem_or_zero (levels s k w) with h0 | h0
    · unfold rungLevel at h; omega
    · rcases mem_levels.1 h0 with ⟨r, hr, -⟩ | ⟨g, hg, hc, hr, -⟩
      · exact Or.inl ⟨r, hr⟩
      · exact Or.inr ⟨g, hg, hc, hr⟩
  · rintro (⟨r, hr⟩ | ⟨g, hg, hc, hr⟩)
    · exact (level_pos _).trans (le_fmax (mem_levels.2 (Or.inl ⟨r, hr, rfl⟩)))
    · exact (level_pos _).trans (le_fmax (mem_levels.2 (Or.inr ⟨g, hg, hc, hr, rfl⟩)))

/-- Item 9, the rule: `k` holds a set exactly when the record is open and its role, or a grant
to it or to a team it is in, covers all of the set. -/
theorem holds_iff {s : Record Key Svc Thing} {k : Key} {w : Where Svc Thing} :
    Holds s k w ↔ s.closed = false ∧ (Mem s.org k ∨
      ∃ g ∈ s.grants, covers g.place w ∧ Reaches s.teams g.who k) := by
  unfold Holds; rw [one_le_rungLevel]

/-- Item 9: `keys_for` gives `k` exactly the sets it holds. -/
theorem keysFor_spec (s : Record Key Svc Thing) (k : Key) (ks : KeySet Svc Thing) :
    ks ∈ keysFor s k ↔ ks ∈ s.keys ∧ Holds s k ks.place := by
  simp [keysFor]

theorem rungLevel_congr {s t : Record Key Svc Thing} (ho : s.org.members = t.org.members)
    (ht : s.teams = t.teams) (hg : s.grants = t.grants) (k : Key) (w : Where Svc Thing) :
    rungLevel s k w = rungLevel t k w := by
  simp only [rungLevel, levels, ho, ht, hg]

theorem holds_congr {s t : Record Key Svc Thing} (ho : s.org.members = t.org.members)
    (ht : s.teams = t.teams) (hg : s.grants = t.grants) (hc : s.closed = t.closed) (k : Key)
    (w : Where Svc Thing) : Holds s k w ↔ Holds t k w := by
  simp only [Holds, rungLevel_congr ho ht hg, hc]

theorem holds_after {s : Record Key Svc Thing} {a : Key} {op : Op Key Svc Thing} {k : Key}
    {w : Where Svc Thing} : Holds (after s a op) k w ↔ Holds (change s a op) k w :=
  holds_congr rfl rfl rfl rfl k w

theorem rungLevel_after (s : Record Key Svc Thing) (a : Key) (op : Op Key Svc Thing) (k : Key)
    (w : Where Svc Thing) : rungLevel (after s a op) k w = rungLevel (change s a op) k w :=
  rungLevel_congr rfl rfl rfl k w

theorem change_keys (s : Record Key Svc Thing) (a : Key) (op : Op Key Svc Thing) :
    (change s a op).keys = s.keys ∧ (change s a op).nextEpoch = s.nextEpoch ∧
      (change s a op).got = s.got := by
  cases op with
  | grant g => simp only [change]; split_ifs <;> exact ⟨rfl, rfl, rfl⟩
  | remove k => simp only [change, dropPerson]; split_ifs <;> exact ⟨rfl, rfl, rfl⟩
  | leave => simp only [change, dropPerson]; split_ifs <;> exact ⟨rfl, rfl, rfl⟩
  | _ => exact ⟨rfl, rfl, rfl⟩

/-! ## The epoch counter and the key sets -/

theorem bump_places (L : Where Svc Thing → Prop) (n : ℕ) (l : List (KeySet Svc Thing)) :
    (bump L n l).1.map (·.place) = l.map (·.place) := by
  induction l generalizing n with
  | nil => rfl
  | cons ks l ih => simp only [bump]; split_ifs <;> simp [ih]

theorem bump_counter (L : Where Svc Thing → Prop) (n : ℕ) (l : List (KeySet Svc Thing)) :
    n ≤ (bump L n l).2 ∧ (bump L n l).2 ≤ n + l.length := by
  induction l generalizing n with
  | nil => simp [bump]
  | cons ks l ih =>
    simp only [bump]; split_ifs
    · have := ih (n + 1); simp only [List.length_cons]; omega
    · have := ih n; simp only [List.length_cons]; omega

/-- A set after `bump` is one from before, untouched and not marked, or a marked one at a
fresh epoch, at or above the counter before and below it after. -/
theorem bump_mem {L : Where Svc Thing → Prop} {n : ℕ} {l : List (KeySet Svc Thing)}
    {ks' : KeySet Svc Thing} (h : ks' ∈ (bump L n l).1) :
    (ks' ∈ l ∧ ¬ L ks'.place) ∨
      ((∃ ks ∈ l, ks.place = ks'.place) ∧ L ks'.place ∧ n ≤ ks'.epoch ∧
        ks'.epoch < (bump L n l).2) := by
  induction l generalizing n with
  | nil => cases h
  | cons ks l ih =>
    simp only [bump] at h ⊢
    split_ifs at h ⊢ with hL
    · rcases List.mem_cons.1 h with rfl | h
      · exact Or.inr ⟨⟨ks, List.mem_cons_self, rfl⟩, hL, le_rfl,
          by have := bump_counter L (n + 1) l; simp only at this ⊢; omega⟩
      · rcases ih h with ⟨h1, h2⟩ | ⟨⟨k0, hk0, hp⟩, h2, h3, h4⟩
        · exact Or.inl ⟨List.mem_cons_of_mem _ h1, h2⟩
        · exact Or.inr ⟨⟨k0, List.mem_cons_of_mem _ hk0, hp⟩, h2, by omega, h4⟩
    · rcases List.mem_cons.1 h with rfl | h
      · exact Or.inl ⟨List.mem_cons_self, hL⟩
      · rcases ih h with ⟨h1, h2⟩ | ⟨⟨k0, hk0, hp⟩, h2, h3, h4⟩
        · exact Or.inl ⟨List.mem_cons_of_mem _ h1, h2⟩
        · exact Or.inr ⟨⟨k0, List.mem_cons_of_mem _ hk0, hp⟩, h2, h3, h4⟩

theorem makeSets_spec (ws : List (Where Svc Thing)) (keys : List (KeySet Svc Thing)) (n : ℕ) :
    ∃ news, (makeSets ws keys n).1 = keys ++ news ∧ (makeSets ws keys n).2 = n + news.length ∧
      (∀ ks ∈ news, ks.place ∈ ws ∧ IsThing ks.place ∧ (¬ ∃ k ∈ keys, k.place = ks.place) ∧
        n ≤ ks.epoch ∧ ks.epoch < n + news.length) ∧
      (news.map (·.place)).Nodup := by
  induction ws generalizing keys n with
  | nil => exact ⟨[], by simp [makeSets], by simp [makeSets], by simp, by simp⟩
  | cons w ws ih =>
    simp only [makeSets]
    split_ifs with hw
    · obtain ⟨news, h1, h2, h3, h4⟩ := ih (keys ++ [⟨w, n⟩]) (n + 1)
      refine ⟨⟨w, n⟩ :: news, by simp [h1], by simp [h2]; omega, ?_, ?_⟩
      · intro ks hks
        rcases List.mem_cons.1 hks with rfl | hks
        · exact ⟨List.mem_cons_self, hw.1, hw.2, le_rfl, by simp⟩
        · obtain ⟨a1, a2, a3, a4, a5⟩ := h3 ks hks
          refine ⟨List.mem_cons_of_mem _ a1, a2, fun ⟨k, hk, hp⟩ => a3 ⟨k, List.mem_append_left _ hk, hp⟩,
            by omega, by simp; omega⟩
      · simp only [List.map_cons, List.nodup_cons]
        refine ⟨?_, h4⟩
        intro hm
        obtain ⟨ks, hks, hp⟩ := List.mem_map.1 hm
        exact (h3 ks hks).2.2.1 ⟨⟨w, n⟩, by simp, hp.symm⟩
    · obtain ⟨news, h1, h2, h3, h4⟩ := ih keys n
      exact ⟨news, h1, h2, fun ks hks => let a := h3 ks hks;
        ⟨List.mem_cons_of_mem _ a.1, a.2⟩, h4⟩

theorem makeSets_counter (ws : List (Where Svc Thing)) (keys : List (KeySet Svc Thing)) (n : ℕ) :
    n ≤ (makeSets ws keys n).2 := by
  obtain ⟨news, -, h2, -⟩ := makeSets_spec ws keys n; omega

theorem makeSets_nodup {ws : List (Where Svc Thing)} {keys : List (KeySet Svc Thing)} {n : ℕ}
    (h : (keys.map (·.place)).Nodup) : ((makeSets ws keys n).1.map (·.place)).Nodup := by
  obtain ⟨news, h1, -, h3, h4⟩ := makeSets_spec ws keys n
  rw [h1, List.map_append]
  refine List.Nodup.append h h4 ?_
  intro w hw1 hw2
  obtain ⟨k1, hk1, rfl⟩ := List.mem_map.1 hw1
  obtain ⟨k2, hk2, hp⟩ := List.mem_map.1 hw2
  exact (h3 k2 hk2).2.2.1 ⟨k1, hk1, hp.symm⟩

theorem pipe_mem {L : Where Svc Thing → Prop} {n : ℕ} {keys : List (KeySet Svc Thing)}
    {G : List (Grant Key Svc Thing)} {P w1 w2 : List (Where Svc Thing)} {ks' : KeySet Svc Thing}
    (h : ks' ∈ (makeSets w2 (makeSets w1 (freeUnused G P (bump L n keys).1) (bump L n keys).2).1
      (makeSets w1 (freeUnused G P (bump L n keys).1) (bump L n keys).2).2).1) :
    (ks' ∈ keys ∧ ¬ L ks'.place) ∨
      (n ≤ ks'.epoch ∧ ks'.epoch < (makeSets w2 (makeSets w1 (freeUnused G P (bump L n keys).1)
        (bump L n keys).2).1 (makeSets w1 (freeUnused G P (bump L n keys).1)
        (bump L n keys).2).2).2 ∧
       (((∃ ks ∈ keys, ks.place = ks'.place) ∧ L ks'.place) ∨
         (IsThing ks'.place ∧ ks'.place ∈ w1 ++ w2))) := by
  obtain ⟨n1, e1, e2, e3, -⟩ := makeSets_spec w1 (freeUnused G P (bump L n keys).1) (bump L n keys).2
  obtain ⟨n2, f1, f2, f3, -⟩ := makeSets_spec w2
    (makeSets w1 (freeUnused G P (bump L n keys).1) (bump L n keys).2).1
    (makeSets w1 (freeUnused G P (bump L n keys).1) (bump L n keys).2).2
  have hb := bump_counter L n keys
  rw [f1, e1] at h
  rw [f2, e2]
  rcases List.mem_append.1 h with h | h
  · rcases List.mem_append.1 h with h | h
    · rcases bump_mem (List.mem_of_mem_filter h) with hb' | ⟨h1, h2, h3, h4⟩
      · exact Or.inl hb'
      · exact Or.inr ⟨h3, by omega, Or.inl ⟨h1, h2⟩⟩
    · obtain ⟨a1, a2, -, a4, a5⟩ := e3 ks' h
      exact Or.inr ⟨by omega, by omega, Or.inr ⟨a2, List.mem_append_left _ a1⟩⟩
  · obtain ⟨a1, a2, -, a4, a5⟩ := f3 ks' h
    rw [e2] at a4 a5
    exact Or.inr ⟨by omega, by omega, Or.inr ⟨a2, List.mem_append_right _ a1⟩⟩

/-- Where every set of `after` comes from: a set of `s`, at its epoch, that nobody in
`affected` stopped reaching; or a set at a fresh epoch, between the counters before and after:
one of `s`'s that someone stopped reaching, or a new one at a thing someone needs. -/
theorem after_mem {s : Record Key Svc Thing} {a : Key} {op : Op Key Svc Thing}
    {ks' : KeySet Svc Thing} (h : ks' ∈ (after s a op).keys) :
    (ks' ∈ s.keys ∧ ¬ Lost s (change s a op) (affected s a op) ks'.place) ∨
      (s.nextEpoch ≤ ks'.epoch ∧ ks'.epoch < (after s a op).nextEpoch ∧
        (((∃ ks ∈ s.keys, ks.place = ks'.place) ∧
            Lost s (change s a op) (affected s a op) ks'.place) ∨
          (IsThing ks'.place ∧ ks'.place ∈ needed (change s a op) (affected s a op) ++
              needed (change s a op) (gaining s op)))) := by
  have hck := change_keys s a op
  simp only [after, hck.1] at h ⊢
  exact pipe_mem h

theorem after_counter (s : Record Key Svc Thing) (a : Key) (op : Op Key Svc Thing) :
    s.nextEpoch ≤ (after s a op).nextEpoch := by
  simp only [after]
  exact (bump_counter _ _ _).1.trans ((makeSets_counter _ _ _).trans (makeSets_counter _ _ _))

/-- Item 10: the counter never goes back. -/
theorem counter_mono (s : Record Key Svc Thing) (x : Key × Op Key Svc Thing) :
    s.nextEpoch ≤ (step s x).nextEpoch := by
  unfold step; split
  · exact after_counter _ _ _
  · exact le_rfl

theorem run_counter_mono (s : Record Key Svc Thing) (xs : List (Key × Op Key Svc Thing)) :
    s.nextEpoch ≤ (run s xs).nextEpoch := by
  induction xs generalizing s with
  | nil => exact le_rfl
  | cons x xs ih => exact (counter_mono s x).trans (ih _)

/-! ## The invariant -/

theorem org_step_eq {o : Organisation.Org Key} {a : Key} {op : Organisation.Op Key}
    (h : Organisation.Allowed o a op) : Organisation.step o (a, op) = Organisation.effect o a op := by
  unfold Organisation.step; simp only [h, ↓reduceIte]

theorem org_inv_effect {o : Organisation.Org Key} (hi : Organisation.Inv o) {a : Key}
    {op : Organisation.Op Key} (h : Organisation.Allowed o a op) :
    Organisation.Inv (Organisation.effect o a op) := by
  rw [← org_step_eq h]; exact Organisation.step_inv hi _

theorem org_inv_change {s : Record Key Svc Thing} (hi : Organisation.Inv s.org) {a : Key}
    {op : Op Key Svc Thing} (h : Allowed s a op) : Organisation.Inv (change s a op).org := by
  cases op with
  | add k r => exact org_inv_effect hi h.2
  | setRole k r => exact org_inv_effect hi h
  | configure st => exact org_inv_effect hi h
  | remove k =>
    simp only [change, dropPerson]
    have h2 := h.2
    split_ifs at h2 ⊢ with hm
    · exact org_inv_effect hi h2
    · exact hi
  | leave =>
    simp only [change, dropPerson]
    split_ifs with hm
    · exact org_inv_effect hi (h.2 hm)
    · exact hi
  | grant g => simp only [change]; split_ifs <;> exact hi
  | succeed rs =>
    refine ⟨?_, hi.2⟩
    show (((s.org.members.map Prod.fst).zip rs).map Prod.fst).Nodup
    rw [List.map_fst_zip (by simp [h.2])]
    exact hi.1
  | _ => exact hi

theorem change_grants_le {s : Record Key Svc Thing} (hg : ∀ g ∈ s.grants, level g.rung ≤ level .manage)
    {a : Key} {op : Op Key Svc Thing} (h : Allowed s a op) :
    ∀ g ∈ (change s a op).grants, level g.rung ≤ level .manage := by
  cases op with
  | grant g0 =>
    simp only [change]
    split_ifs
    · intro g hg'
      simp only [List.mem_map] at hg'
      obtain ⟨g', hg', rfl⟩ := hg'
      split_ifs
      · exact h.2.2.2.2.1
      · exact hg g' hg'
    · intro g hg'
      rcases List.mem_append.1 hg' with hg' | hg'
      · exact hg g hg'
      · rw [List.mem_singleton.1 hg']; exact h.2.2.2.2.1
  | remove k =>
    intro g hg'
    simp only [change, dropPerson] at hg'
    split_ifs at hg' <;> exact hg g (List.mem_of_mem_filter hg')
  | leave =>
    intro g hg'
    simp only [change, dropPerson] at hg'
    split_ifs at hg' <;> exact hg g (List.mem_of_mem_filter hg')
  | ungrant who w => exact fun g hg' => hg g (List.mem_of_mem_filter hg')
  | dropTeam t => exact fun g hg' => hg g (List.mem_of_mem_filter hg')
  | _ => exact hg

/-- A grant the change takes away had its place in `emptied`; every other grant's place still
has one. -/
theorem grant_place_kept {s : Record Key Svc Thing} {a : Key} {op : Op Key Svc Thing}
    {g : Grant Key Svc Thing} (hg : g ∈ s.grants) :
    (∃ g' ∈ (change s a op).grants, g'.place = g.place) ∨ g.place ∈ emptied s a op := by
  cases op with
  | grant g0 =>
    left; simp only [change]; split_ifs
    · refine ⟨_, List.mem_map.2 ⟨g, hg, rfl⟩, ?_⟩; split_ifs <;> rfl
    · exact ⟨g, List.mem_append_left _ hg, rfl⟩
  | remove k =>
    by_cases hw : g.who = .person k
    · right; exact List.mem_map.2 ⟨g, List.mem_filter.2 ⟨hg, by simpa using hw⟩, rfl⟩
    · left; refine ⟨g, ?_, rfl⟩
      simp only [change, dropPerson]
      split_ifs <;> exact List.mem_filter.2 ⟨hg, by simpa using hw⟩
  | leave =>
    by_cases hw : g.who = .person a
    · right; exact List.mem_map.2 ⟨g, List.mem_filter.2 ⟨hg, by simpa using hw⟩, rfl⟩
    · left; refine ⟨g, ?_, rfl⟩
      simp only [change, dropPerson]
      split_ifs <;> exact List.mem_filter.2 ⟨hg, by simpa using hw⟩
  | ungrant who w =>
    by_cases hw : SameGrant g who w
    · right; simp [emptied, hw.2]
    · left; exact ⟨g, List.mem_filter.2 ⟨hg, by simpa using hw⟩, rfl⟩
  | dropTeam t =>
    by_cases hw : g.who = .team t
    · right; exact List.mem_map.2 ⟨g, List.mem_filter.2 ⟨hg, by simpa using hw⟩, rfl⟩
    · left; exact ⟨g, List.mem_filter.2 ⟨hg, by simpa using hw⟩, rfl⟩
  | _ => left; exact ⟨g, hg, rfl⟩

theorem needed_place {s : Record Key Svc Thing} {ps : List Key} {w : Where Svc Thing}
    (h : w ∈ needed s ps) : ∃ g ∈ s.grants, g.place = w := by
  simp only [needed, List.mem_flatMap, List.mem_map, List.mem_filter] at h
  obtain ⟨_, _, g, ⟨hg, _⟩, rfl⟩ := h
  exact ⟨g, hg, rfl⟩

/-- A set of `s` still there after the change is a service's, or a thing's with a grant. -/
theorem thing_kept_aux {svcs : List Svc} {s : Record Key Svc Thing} {a : Key}
    {op : Op Key Svc Thing}
    (hback : ∀ ks ∈ s.keys, (∃ sv ∈ svcs, ks.place = .service sv) ∨
      (IsThing ks.place ∧ ∃ g ∈ s.grants, g.place = ks.place))
    {w : Where Svc Thing} (hk0 : ∃ k0 ∈ s.keys, k0.place = w)
    (hfree : ∃ ks ∈ (after s a op).keys, ks.place = w) :
    (∃ sv ∈ svcs, w = .service sv) ∨
      (IsThing w ∧ ∃ g ∈ (change s a op).grants, g.place = w) := by
  obtain ⟨k0, hk0, rfl⟩ := hk0
  rcases hback k0 hk0 with hsv | ⟨hth, g, hg, hgp⟩
  · exact Or.inl hsv
  · right
    refine ⟨hth, ?_⟩
    rcases grant_place_kept (a := a) (op := op) hg with ⟨g', hg', hgp'⟩ | hem
    · exact ⟨g', hg', by rw [hgp', hgp]⟩
    · -- the set is still there, so `free_unused` kept it: a grant is left at its thing
      obtain ⟨ks, hks, hp⟩ := hfree
      have hck := change_keys s a op
      simp only [after, hck.1] at hks
      obtain ⟨n1, e1, -, e3, -⟩ := makeSets_spec (needed (change s a op) (affected s a op))
        (freeUnused (change s a op).grants (emptied s a op)
          (bump (Lost s (change s a op) (affected s a op)) s.nextEpoch s.keys).1)
        (bump (Lost s (change s a op) (affected s a op)) s.nextEpoch s.keys).2
      obtain ⟨n2, f1, -, f3, -⟩ := makeSets_spec (needed (change s a op) (gaining s op))
        (makeSets (needed (change s a op) (affected s a op))
          (freeUnused (change s a op).grants (emptied s a op)
            (bump (Lost s (change s a op) (affected s a op)) s.nextEpoch s.keys).1)
          (bump (Lost s (change s a op) (affected s a op)) s.nextEpoch s.keys).2).1
        (makeSets (needed (change s a op) (affected s a op))
          (freeUnused (change s a op).grants (emptied s a op)
            (bump (Lost s (change s a op) (affected s a op)) s.nextEpoch s.keys).1)
          (bump (Lost s (change s a op) (affected s a op)) s.nextEpoch s.keys).2).2
      rw [f1, e1] at hks
      rcases List.mem_append.1 hks with hks | hks
      · rcases List.mem_append.1 hks with hks | hks
        · have hf := List.mem_filter.1 hks
          simp only [decide_eq_true_eq, not_and, not_not] at hf
          obtain ⟨g', hg', he⟩ := hf.2 (by rw [hp, ← hgp]; exact hem) (by rw [hp]; exact hth)
          exact ⟨g', hg', he.trans hp⟩
        · exact needed_place (e3 ks hks).1 |> fun ⟨g', hg', hgp'⟩ => ⟨g', hg', hgp'.trans hp⟩
      · exact needed_place (f3 ks hks).1 |> fun ⟨g', hg', hgp'⟩ => ⟨g', hg', hgp'.trans hp⟩

theorem after_inv {svcs : List Svc} {s : Record Key Svc Thing} (hi : Inv svcs s) {a : Key}
    {op : Op Key Svc Thing} (h : Allowed s a op) : Inv svcs (after s a op) := by
  obtain ⟨hio, hnd, hgot, hep, hgr, hback⟩ := hi
  have hck := change_keys s a op
  refine ⟨org_inv_change hio h, ?_, ?_, ?_, change_grants_le hgr h, ?_⟩
  · simp only [after, hck.1]
    apply makeSets_nodup; apply makeSets_nodup
    apply List.Nodup.sublist (List.filter_sublist.map _)
    rw [bump_places]; exact hnd
  · intro k w e hg
    rcases hg with hg | ⟨ks, hks, -, rfl, -⟩
    · exact (hgot k w e hg).trans_le (after_counter s a op)
    · rcases after_mem hks with ⟨h1, -⟩ | ⟨-, h2, -⟩
      · exact (hep ks h1).trans_le (after_counter s a op)
      · exact h2
  · intro ks hks
    rcases after_mem hks with ⟨h1, -⟩ | ⟨-, h2, -⟩
    · exact (hep ks h1).trans_le (after_counter s a op)
    · exact h2
  · intro ks hks
    show (∃ sv ∈ svcs, ks.place = .service sv) ∨
      (IsThing ks.place ∧ ∃ g ∈ (change s a op).grants, g.place = ks.place)
    rcases after_mem hks with ⟨h1, -⟩ | ⟨-, -, ⟨⟨k0, hk0, hp⟩, -⟩ | ⟨hth, hn⟩⟩
    · exact thing_kept_aux hback ⟨ks, h1, rfl⟩ ⟨ks, hks, rfl⟩
    · exact thing_kept_aux hback ⟨k0, hk0, hp⟩ ⟨ks, hks, rfl⟩
    · rcases List.mem_append.1 hn with hn | hn
      · exact Or.inr ⟨hth, needed_place hn⟩
      · exact Or.inr ⟨hth, needed_place hn⟩

theorem step_inv {svcs : List Svc} {s : Record Key Svc Thing} (hi : Inv svcs s)
    (x : Key × Op Key Svc Thing) : Inv svcs (step s x) := by
  unfold step; split
  · rename_i h; exact after_inv hi h.2
  · exact hi

theorem run_inv {svcs : List Svc} {s : Record Key Svc Thing} (hi : Inv svcs s)
    (xs : List (Key × Op Key Svc Thing)) : Inv svcs (run s xs) := by
  induction xs generalizing s with
  | nil => exact hi
  | cons x xs ih => exact ih (step_inv hi x)

/-- A new record (`new_access`): the founder owns it, one set per service, nothing given. -/
def init (founder : Key) (svcs : List Svc) (st : Organisation.Settings) :
    Record Key Svc Thing where
  org := ⟨[(founder, .owner)], 0, st, []⟩
  teams := []
  grants := []
  keys := (svcs.zip (List.range svcs.length)).map fun p => ⟨.service p.1, p.2⟩
  nextEpoch := svcs.length
  nextTeam := 0
  closed := false
  got := fun _ _ _ => False

theorem init_inv (founder : Key) {svcs : List Svc} (hs : svcs.Nodup)
    (st : Organisation.Settings) : Inv svcs (init (Thing := Thing) founder svcs st) := by
  refine ⟨⟨by simp [init], by simp [init]⟩, ?_, fun _ _ _ h => h.elim, ?_, by simp [init], ?_⟩
  · have : (init (Thing := Thing) founder svcs st).keys.map (·.place) =
        svcs.map (Where.service (Thing := Thing)) := by
      simp only [init, List.map_map, Function.comp_def]
      rw [show ((svcs.zip (List.range svcs.length)).map fun p => (Where.service p.1 : Where Svc Thing))
          = ((svcs.zip (List.range svcs.length)).map Prod.fst).map Where.service by simp [List.map_map, Function.comp_def],
        List.map_fst_zip (by simp)]
    rw [this]
    exact hs.map fun a b h => by cases h; rfl
  · intro ks hks
    simp only [init, List.mem_map] at hks
    obtain ⟨p, hp, rfl⟩ := hks
    exact List.mem_range.1 (List.of_mem_zip hp).2
  · intro ks hks
    simp only [init, List.mem_map] at hks
    obtain ⟨p, hp, rfl⟩ := hks
    exact Or.inl ⟨p.1, (List.of_mem_zip hp).1, rfl⟩

/-! ## Item 9: keys only for what one's rung reaches -/

/-- Item 9: every hand-out in any run happened in a state of that run (after some prefix of
it) where `keys_for` gave that set at that epoch, so `k`'s rung reached all of it. -/
theorem given_reached {s : Record Key Svc Thing} (xs : List (Key × Op Key Svc Thing)) {k : Key}
    {w : Where Svc Thing} {e : ℕ} (h : (run s xs).got k w e) :
    s.got k w e ∨ ∃ ys, ys <+: xs ∧ ∃ ks ∈ keysFor (run s ys) k, ks.place = w ∧ ks.epoch = e := by
  induction xs generalizing s with
  | nil => exact Or.inl h
  | cons x xs ih =>
    rcases ih h with h1 | ⟨ys, hys, ks, hks, hat, hep⟩
    · unfold step at h1
      split at h1
      · rename_i hacc
        rcases h1 with h1 | ⟨ks, hks, hat, hep, hh⟩
        · exact Or.inl h1
        · refine Or.inr ⟨[x], List.cons_prefix_cons.2 ⟨rfl, List.nil_prefix⟩, ks, ?_, hat, hep⟩
          have hr : run s [x] = after s x.1 x.2 := by
            simp only [run, List.foldl_cons, List.foldl_nil, step, hacc, ↓reduceIte]
          rw [hr, keysFor_spec]
          exact ⟨hks, holds_after.2 (hat ▸ hh)⟩
      · exact Or.inl h1
    · exact Or.inr ⟨x :: ys, List.cons_prefix_cons.2 ⟨rfl, hys⟩, ks, hks, hat, hep⟩

theorem covers_in_service {sv : Svc} {g w : Where Svc Thing}
    (hg : g = .service sv ∨ ∃ t, g = .thing sv t) (hc : covers g w) :
    w = .service sv ∨ ∃ t, w = .thing sv t := by
  rcases hg with rfl | ⟨t, rfl⟩
  · cases w with
    | everything => exact hc.elim
    | service s' => exact Or.inl (by rw [show s' = sv from hc.symm])
    | thing s' t' => exact Or.inr ⟨t', by rw [show s' = sv from hc.symm]⟩
  · cases w with
    | everything => exact hc.elim
    | service s' => exact hc.elim
    | thing s' t' => obtain ⟨h1, h2⟩ := hc; subst h1; subst h2; exact Or.inr ⟨_, rfl⟩

/-- Item 9, the contractor: someone with no role whose grants all lie inside one service is
given only that service's set and sets of its things. -/
theorem keys_inside_service {s : Record Key Svc Thing} {k : Key} {sv : Svc}
    (hr : ¬ Mem s.org k)
    (hg : ∀ g ∈ s.grants, Reaches s.teams g.who k →
      g.place = .service sv ∨ ∃ t, g.place = .thing sv t)
    {ks : KeySet Svc Thing} (h : ks ∈ keysFor s k) :
    ks.place = .service sv ∨ ∃ t, ks.place = .thing sv t := by
  obtain ⟨-, hh⟩ := (keysFor_spec s k ks).1 h
  rcases (holds_iff.1 hh).2 with hm | ⟨g, hg', hc, hre⟩
  · exact absurd hm hr
  · exact covers_in_service (hg g hg' hre) hc

/-! ## Item 10: whoever stops reaching a set is past every epoch they had -/

theorem teamPeople_mem {teams : List (Team Key)} {t : ℕ} {k : Key} :
    k ∈ teamPeople teams t ↔ InTeam teams t k := by
  simp only [teamPeople, InTeam, List.mem_flatMap, List.mem_filter, decide_eq_true_eq]
  constructor
  · rintro ⟨T, ⟨hT, hid⟩, hk⟩; exact ⟨T, hT, hid, hk⟩
  · rintro ⟨T, hT, hid, hk⟩; exact ⟨T, ⟨hT, hid⟩, hk⟩

theorem mem_effect_of_mem {o : Organisation.Org Key} {a k : Key} {op : Organisation.Op Key}
    (hk : Mem o k) (hop : ∀ j, op = .remove j → j ≠ k) (hl : op = .leave → a ≠ k) :
    Mem (Organisation.effect o a op) k := by
  obtain ⟨r, hr⟩ := hk
  show ∃ r, (k, r) ∈ Organisation.membersAfter o a op
  cases op with
  | add j r' => exact ⟨r, List.mem_append_left _ hr⟩
  | setRole j r' =>
    simp only [Organisation.membersAfter, List.mem_map]
    by_cases hkj : k = j
    · subst hkj; exact ⟨r', (k, r), hr, by simp⟩
    · exact ⟨r, (k, r), hr, by simp [hkj]⟩
  | remove j =>
    exact ⟨r, List.mem_filter.2 ⟨hr, by simpa using (hop j rfl).symm⟩⟩
  | leave => exact ⟨r, List.mem_filter.2 ⟨hr, by simpa using (hl rfl).symm⟩⟩
  | write => exact ⟨r, hr⟩
  | configure st => exact ⟨r, hr⟩
  | delete => exact ⟨r, hr⟩

theorem holds_dropPerson {s : Record Key Svc Thing} {k j : Key} {w : Where Svc Thing}
    (hkj : k ≠ j) (h : Holds s k w) : Holds (dropPerson s j) k w := by
  rw [holds_iff] at h ⊢
  refine ⟨h.1, ?_⟩
  rcases h.2 with hm | ⟨g, hg, hc, hr⟩
  · exact Or.inl hm
  · refine Or.inr ⟨g, List.mem_filter.2 ⟨hg, ?_⟩, hc, ?_⟩
    · simp only [decide_eq_true_eq]
      rintro hw; rw [hw] at hr; exact hkj hr.symm
    · cases hw : g.who with
      | person p => rw [hw] at hr; exact hr
      | team t =>
        rw [hw] at hr
        obtain ⟨T, hT, hid, hk⟩ := hr
        exact ⟨_, List.mem_map.2 ⟨T, hT, rfl⟩, hid, List.mem_filter.2 ⟨hk, by simpa using hkj⟩⟩

theorem holds_roleOp {s : Record Key Svc Thing} {a k : Key} {op : Organisation.Op Key}
    {w : Where Svc Thing} (hop : ∀ j, op = .remove j → j ≠ k) (hl : op = .leave → a ≠ k)
    (h : Holds s k w) : Holds (roleOp s a op) k w := by
  rw [holds_iff] at h ⊢
  refine ⟨h.1, ?_⟩
  rcases h.2 with hm | hg
  · exact Or.inl (mem_effect_of_mem hm hop hl)
  · exact Or.inr hg

/-- Item 10, the core: whoever stops reaching a set in an accepted change, the record staying
open, is among the people `affected` names; so `move_epochs` gives that set a fresh epoch. -/
theorem lost_in_affected {s : Record Key Svc Thing} {a k : Key} {op : Op Key Svc Thing}
    {w : Where Svc Thing} (hal : Allowed s a op) (h : Holds s k w)
    (h' : ¬ Holds (change s a op) k w) (hc : (change s a op).closed = false) :
    k ∈ affected s a op := by
  have hcl := (holds_iff.1 h).1
  by_contra hk
  apply h'
  cases op with
  | add j r => exact holds_roleOp (by simp) (by simp) h
  | setRole j r => exact holds_roleOp (by simp) (by simp) h
  | configure st => exact holds_roleOp (by simp) (by simp) h
  | remove j =>
    have hkj : k ≠ j := fun e => hk (by simp [affected, e])
    simp only [change]
    apply holds_dropPerson hkj
    split_ifs
    · exact holds_roleOp (by simp; exact fun e => hkj e.symm) (by simp) h
    · exact h
  | leave =>
    have hka : k ≠ a := fun e => hk (by simp [affected, e])
    simp only [change]
    apply holds_dropPerson hka
    split_ifs
    · exact holds_roleOp (by simp) (fun _ e => hka e.symm) h
    · exact h
  | grant g =>
    rw [holds_iff] at h ⊢
    refine ⟨hc, ?_⟩
    rcases h.2 with hm | ⟨g0, hg0, hc0, hr0⟩
    · simp only [change]; split_ifs <;> exact Or.inl hm
    · right
      simp only [change]; split_ifs
      · refine ⟨_, List.mem_map.2 ⟨g0, hg0, rfl⟩, ?_, ?_⟩ <;> split_ifs <;> assumption
      · exact ⟨g0, List.mem_append_left _ hg0, hc0, hr0⟩
  | ungrant who v =>
    rw [holds_iff] at h ⊢
    refine ⟨hcl, ?_⟩
    rcases h.2 with hm | ⟨g0, hg0, hc0, hr0⟩
    · exact Or.inl hm
    · refine Or.inr ⟨g0, List.mem_filter.2 ⟨hg0, ?_⟩, hc0, hr0⟩
      simp only [decide_eq_true_eq]
      rintro ⟨hw, -⟩
      apply hk
      rw [hw] at hr0
      cases who with
      | person p => simp [affected, show p = k from hr0]
      | team t => simpa [affected] using teamPeople_mem.2 hr0
  | addTeam =>
    rw [holds_iff] at h ⊢
    refine ⟨hcl, ?_⟩
    rcases h.2 with hm | ⟨g0, hg0, hc0, hr0⟩
    · exact Or.inl hm
    · refine Or.inr ⟨g0, hg0, hc0, ?_⟩
      cases hw : g0.who with
      | person p => rw [hw] at hr0; exact hr0
      | team t =>
        rw [hw] at hr0
        obtain ⟨T, hT, hid, hkT⟩ := hr0
        exact ⟨T, List.mem_append_left _ hT, hid, hkT⟩
  | dropTeam t =>
    rw [holds_iff] at h ⊢
    refine ⟨hcl, ?_⟩
    rcases h.2 with hm | ⟨g0, hg0, hc0, hr0⟩
    · exact Or.inl hm
    · right
      have hne : g0.who ≠ .team t := by
        intro hw; rw [hw] at hr0
        exact hk (by simpa [affected] using teamPeople_mem.2 hr0)
      refine ⟨g0, List.mem_filter.2 ⟨hg0, by simpa using hne⟩, hc0, ?_⟩
      cases hw : g0.who with
      | person p => rw [hw] at hr0; exact hr0
      | team t' =>
        rw [hw] at hr0 hne
        obtain ⟨T, hT, hid, hkT⟩ := hr0
        refine ⟨T, List.mem_filter.2 ⟨hT, ?_⟩, hid, hkT⟩
        simp only [decide_eq_true_eq]
        rintro hTt; exact hne (by rw [← hid, hTt])
  | join t j =>
    rw [holds_iff] at h ⊢
    refine ⟨hcl, ?_⟩
    rcases h.2 with hm | ⟨g0, hg0, hc0, hr0⟩
    · exact Or.inl hm
    · refine Or.inr ⟨g0, hg0, hc0, ?_⟩
      cases hw : g0.who with
      | person p => rw [hw] at hr0; exact hr0
      | team t' =>
        rw [hw] at hr0
        obtain ⟨T, hT, hid, hkT⟩ := hr0
        refine ⟨_, List.mem_map.2 ⟨T, hT, rfl⟩, ?_, ?_⟩ <;> split_ifs
        · exact hid
        · exact hid
        · exact List.mem_append_left _ hkT
        · exact hkT
  | part t j =>
    have hkj : k ≠ j := fun e => hk (by simp [affected, e])
    rw [holds_iff] at h ⊢
    refine ⟨hcl, ?_⟩
    rcases h.2 with hm | ⟨g0, hg0, hc0, hr0⟩
    · exact Or.inl hm
    · refine Or.inr ⟨g0, hg0, hc0, ?_⟩
      cases hw : g0.who with
      | person p => rw [hw] at hr0; exact hr0
      | team t' =>
        rw [hw] at hr0
        obtain ⟨T, hT, hid, hkT⟩ := hr0
        refine ⟨_, List.mem_map.2 ⟨T, hT, rfl⟩, ?_, ?_⟩ <;> split_ifs
        · exact hid
        · exact hid
        · exact List.mem_filter.2 ⟨hkT, by simpa using hkj⟩
        · exact hkT
  | succeed rs =>
    rw [holds_iff] at h ⊢
    refine ⟨hcl, ?_⟩
    rcases h.2 with ⟨r, hr⟩ | hg
    · left
      have hlen : (s.org.members.map Prod.fst).length ≤ rs.length := by simp [hal.2]
      have hkm : k ∈ (((s.org.members.map Prod.fst).zip rs).map Prod.fst) := by
        rw [List.map_fst_zip hlen]; exact List.mem_map.2 ⟨_, hr, rfl⟩
      obtain ⟨p, hp, hpk⟩ := List.mem_map.1 hkm
      exact ⟨p.2, by rw [← hpk]; exact hp⟩
    · exact Or.inr hg
  | close => exact absurd hc (by simp [change])

/-- Item 10, one change: whoever stops reaching `w` in it (the record staying open) was only
ever given epochs below the counter before the change, and every set at `w` now is at or
above that counter. -/
theorem stop_step {svcs : List Svc} {s : Record Key Svc Thing} (hi : Inv svcs s)
    {x : Key × Op Key Svc Thing} {k : Key} {w : Where Svc Thing} (h : Holds s k w)
    (h' : ¬ Holds (step s x) k w) (hc : (step s x).closed = false) :
    (∀ e, (step s x).got k w e → e < s.nextEpoch) ∧
      ∀ ks ∈ (step s x).keys, ks.place = w → s.nextEpoch ≤ ks.epoch := by
  by_cases hacc : Accepts s x.1 x.2
  · have hs : step s x = after s x.1 x.2 := by simp only [step, hacc, ↓reduceIte]
    rw [hs] at h' hc ⊢
    have h1 : ¬ Holds (change s x.1 x.2) k w := fun hh => h' (holds_after.2 hh)
    have haff := lost_in_affected hacc.2 h h1 hc
    refine ⟨fun e hg => ?_, fun ks hks hp => ?_⟩
    · rcases hg with hg | ⟨-, -, -, -, hh⟩
      · exact hi.2.2.1 k w e hg
      · exact absurd hh h1
    · rcases after_mem hks with ⟨-, hL⟩ | ⟨h2, -⟩
      · exact absurd ⟨k, haff, hp ▸ h, hp ▸ h1⟩ hL
      · exact h2
  · have hs : step s x = s := by simp only [step, hacc, ↓reduceIte]
    rw [hs] at h'; exact absurd h h'

/-- Nothing in the change makes `k` reach more: not an `Add` or `Join` of `k`, nor a grant
that reaches `k`. -/
def Regrants (s : Record Key Svc Thing) (k : Key) : Op Key Svc Thing → Prop
  | .add j _ => j = k
  | .join _ j => j = k
  | .grant g => Reaches s.teams g.who k
  | _ => False

/-- A run in which nothing grants `k` anything again. -/
def Quiet (k : Key) : Record Key Svc Thing → List (Key × Op Key Svc Thing) → Prop
  | _, [] => True
  | s, x :: xs => ¬ Regrants s k x.2 ∧ Quiet k (step s x) xs

theorem not_holds_change {s : Record Key Svc Thing} {a k : Key} {op : Op Key Svc Thing}
    {w : Where Svc Thing} (hal : Allowed s a op) (h : ¬ Holds s k w) (hq : ¬ Regrants s k op) :
    ¬ Holds (change s a op) k w := by
  intro h'
  rw [holds_iff] at h'
  obtain ⟨hc', hh'⟩ := h'
  by_cases hcl : s.closed = false
  swap
  · cases op <;> simp_all [change, roleOp, dropPerson] <;> split_ifs at hc' <;> simp_all
  apply h
  rw [holds_iff]
  refine ⟨hcl, ?_⟩
  have reach_sub : ∀ (teams' : List (Team Key)),
      (∀ t, InTeam teams' t k → InTeam s.teams t k) →
      ∀ who, Reaches teams' who k → Reaches s.teams who k := by
    intro teams' ht who hr
    cases who with
    | person p => exact hr
    | team t => exact ht t hr
  cases op with
  | add j r =>
    rcases hh' with ⟨r', hr'⟩ | hg
    · simp only [change, roleOp, Organisation.effect, Organisation.membersAfter,
        List.mem_append, List.mem_singleton, Prod.mk.injEq] at hr'
      rcases hr' with hr' | ⟨rfl, -⟩
      · exact Or.inl ⟨r', hr'⟩
      · exact absurd rfl hq
    · exact Or.inr hg
  | setRole j r =>
    rcases hh' with ⟨r', hr'⟩ | hg
    · change (k, r') ∈ Organisation.membersAfter s.org a (.setRole j r) at hr'
      rcases Organisation.mem_membersAfter hr' with hm | ⟨_, hm⟩ | ⟨_, hm⟩
      · exact Or.inl ⟨_, hm⟩
      · cases hm
      · obtain ⟨_, _, _, hside⟩ := hal
        injection hm with hj _
        subst hj
        exact Or.inl hside.1
    · exact Or.inr hg
  | configure st => exact hh'
  | remove j =>
    rcases hh' with ⟨r', hr'⟩ | ⟨g, hg, hc, hr⟩
    · simp only [change, dropPerson] at hr'
      split_ifs at hr'
      · exact Or.inl ⟨r', List.mem_of_mem_filter hr'⟩
      · exact Or.inl ⟨r', hr'⟩
    · simp only [change, dropPerson] at hg hr
      split_ifs at hg hr <;>
      · refine Or.inr ⟨g, List.mem_of_mem_filter hg, hc, reach_sub _ ?_ _ hr⟩
        rintro t ⟨T, hT, hid, hk⟩
        obtain ⟨T0, hT0, rfl⟩ := List.mem_map.1 hT
        exact ⟨T0, hT0, hid, List.mem_of_mem_filter hk⟩
  | leave =>
    rcases hh' with ⟨r', hr'⟩ | ⟨g, hg, hc, hr⟩
    · simp only [change, dropPerson] at hr'
      split_ifs at hr'
      · exact Or.inl ⟨r', List.mem_of_mem_filter hr'⟩
      · exact Or.inl ⟨r', hr'⟩
    · simp only [change, dropPerson] at hg hr
      split_ifs at hg hr <;>
      · refine Or.inr ⟨g, List.mem_of_mem_filter hg, hc, reach_sub _ ?_ _ hr⟩
        rintro t ⟨T, hT, hid, hk⟩
        obtain ⟨T0, hT0, rfl⟩ := List.mem_map.1 hT
        exact ⟨T0, hT0, hid, List.mem_of_mem_filter hk⟩
  | grant g =>
    rcases hh' with hm | ⟨g1, hg1, hc1, hr1⟩
    · simp only [change] at hm; split_ifs at hm <;> exact Or.inl hm
    · right
      simp only [change] at hg1 hr1; split_ifs at hg1 hr1
      · obtain ⟨g0, hg0, rfl⟩ := List.mem_map.1 hg1
        split_ifs at hc1 hr1 ⊢ <;> exact ⟨g0, hg0, hc1, hr1⟩
      · rcases List.mem_append.1 hg1 with hg1 | hg1
        · exact ⟨g1, hg1, hc1, hr1⟩
        · rw [List.mem_singleton.1 hg1] at hr1; exact absurd hr1 hq
  | ungrant who v =>
    rcases hh' with hm | ⟨g, hg, hc, hr⟩
    · exact Or.inl hm
    · exact Or.inr ⟨g, List.mem_of_mem_filter hg, hc, hr⟩
  | addTeam =>
    rcases hh' with hm | ⟨g, hg, hc, hr⟩
    · exact Or.inl hm
    · refine Or.inr ⟨g, hg, hc, reach_sub _ ?_ _ hr⟩
      rintro t ⟨T, hT, hid, hk⟩
      rcases List.mem_append.1 hT with hT | hT
      · exact ⟨T, hT, hid, hk⟩
      · rw [List.mem_singleton.1 hT] at hk; cases hk
  | dropTeam t =>
    rcases hh' with hm | ⟨g, hg, hc, hr⟩
    · exact Or.inl hm
    · refine Or.inr ⟨g, List.mem_of_mem_filter hg, hc, reach_sub _ ?_ _ hr⟩
      rintro t' ⟨T, hT, hid, hk⟩
      exact ⟨T, List.mem_of_mem_filter hT, hid, hk⟩
  | join t j =>
    rcases hh' with hm | ⟨g, hg, hc, hr⟩
    · exact Or.inl hm
    · refine Or.inr ⟨g, hg, hc, reach_sub _ ?_ _ hr⟩
      rintro t' ⟨T, hT, hid, hk⟩
      obtain ⟨T0, hT0, rfl⟩ := List.mem_map.1 hT
      split_ifs at hid hk
      · rcases List.mem_append.1 hk with hk | hk
        · exact ⟨T0, hT0, hid, hk⟩
        · exact absurd (List.mem_singleton.1 hk).symm hq
      · exact ⟨T0, hT0, hid, hk⟩
  | part t j =>
    rcases hh' with hm | ⟨g, hg, hc, hr⟩
    · exact Or.inl hm
    · refine Or.inr ⟨g, hg, hc, reach_sub _ ?_ _ hr⟩
      rintro t' ⟨T, hT, hid, hk⟩
      obtain ⟨T0, hT0, rfl⟩ := List.mem_map.1 hT
      split_ifs at hid hk
      · exact ⟨T0, hT0, hid, List.mem_of_mem_filter hk⟩
      · exact ⟨T0, hT0, hid, hk⟩
  | succeed rs =>
    rcases hh' with ⟨r', hr'⟩ | hg
    · left
      have hm := List.mem_map_of_mem (f := Prod.fst) hr'
      have hk : k ∈ (s.org.members.map Prod.fst) := by
        simp only [change] at hm
        rwa [List.map_fst_zip (by simp [hal.2])] at hm
      obtain ⟨p, hp, rfl⟩ := List.mem_map.1 hk
      exact ⟨p.2, hp⟩
    · exact Or.inr hg
  | close => exact Or.inl (by simp_all [change])

theorem not_holds_step {s : Record Key Svc Thing} {k : Key} {w : Where Svc Thing}
    {x : Key × Op Key Svc Thing} (h : ¬ Holds s k w) (hq : ¬ Regrants s k x.2) :
    ¬ Holds (step s x) k w := by
  unfold step; split
  · rename_i hacc
    exact fun hh => not_holds_change hacc.2 h hq (holds_after.1 hh)
  · exact h

/-- Every set after a step is a set from before at its epoch, or at a fresh one. -/
theorem step_mem {s : Record Key Svc Thing} {x : Key × Op Key Svc Thing} {ks' : KeySet Svc Thing}
    (h : ks' ∈ (step s x).keys) : ks' ∈ s.keys ∨ s.nextEpoch ≤ ks'.epoch := by
  unfold step at h; split at h
  · rcases after_mem h with ⟨h1, -⟩ | ⟨h2, -⟩
    · exact Or.inl h1
    · exact Or.inr h2
  · exact Or.inl h

/-- Item 10: when `k` stops reaching `w` in a change (the record staying open), then through
any later run in which nothing grants `k` anything again, every epoch `k` was ever given for
`w` is below the counter before that change, every set at `w` (the same one, or one dropped
and made again) is at or above it, and `k` reaches `w` no more. -/
theorem stopped_cannot_open {svcs : List Svc} {s : Record Key Svc Thing} (hi : Inv svcs s)
    {x : Key × Op Key Svc Thing} {k : Key} {w : Where Svc Thing} (h : Holds s k w)
    (h' : ¬ Holds (step s x) k w) (hc : (step s x).closed = false)
    (xs : List (Key × Op Key Svc Thing)) (hq : Quiet k (step s x) xs) :
    (∀ e, (run (step s x) xs).got k w e → e < s.nextEpoch) ∧
      (∀ ks ∈ (run (step s x) xs).keys, ks.place = w → s.nextEpoch ≤ ks.epoch) ∧
      ¬ Holds (run (step s x) xs) k w := by
  obtain ⟨hg0, hk0⟩ := stop_step hi h h' hc
  have hN := counter_mono s x
  generalize step s x = t at hg0 hk0 h' hq hN
  induction xs generalizing t with
  | nil => exact ⟨hg0, hk0, h'⟩
  | cons y ys ih =>
    apply ih (step t y) _ _ (not_holds_step h' hq.1) hq.2 (hN.trans (counter_mono t y))
    · intro e he
      unfold step at he; split at he
      · rcases he with he | ⟨-, -, -, -, hh⟩
        · exact hg0 e he
        · exact absurd (holds_after.2 hh) (not_holds_step (x := y) h' hq.1 ∘ fun hh' => by
            unfold step; simp only [‹Accepts t y.1 y.2›, ↓reduceIte]; exact hh')
      · exact hg0 e he
    · intro ks hks hp
      rcases step_mem hks with h1 | h1
      · exact hk0 ks h1 hp
      · exact hN.trans h1

/-! ## Item 11: nobody raises their own rung -/

theorem rungLevel_le {s t : Record Key Svc Thing} {a : Key} {w : Where Svc Thing}
    (hr : ∀ r, (a, r) ∈ t.org.members → ∃ r0, (a, r0) ∈ s.org.members ∧ roleLevel r ≤ roleLevel r0)
    (hg : ∀ g ∈ t.grants, covers g.place w → Reaches t.teams g.who a →
      ∃ g0 ∈ s.grants, covers g0.place w ∧ Reaches s.teams g0.who a ∧ level g.rung ≤ level g0.rung) :
    rungLevel t a w ≤ rungLevel s a w := by
  apply fmax_le
  intro n hn
  rcases mem_levels.1 hn with ⟨r, hr', rfl⟩ | ⟨g, hg', hc, hre, rfl⟩
  · obtain ⟨r0, h0, hle⟩ := hr r hr'
    exact hle.trans (le_fmax (mem_levels.2 (Or.inl ⟨r0, h0, rfl⟩)))
  · obtain ⟨g0, h0, hc0, hr0, hle⟩ := hg g hg' hc hre
    exact hle.trans (le_fmax (mem_levels.2 (Or.inr ⟨g0, h0, hc0, hr0, rfl⟩)))

/-- Item 11: no change but `Succeed` raises its signer's rung anywhere. -/
theorem no_self_raise {svcs : List Svc} {s : Record Key Svc Thing} (hi : Inv svcs s) {a : Key}
    {op : Op Key Svc Thing} (hop : ∀ rs, op ≠ .succeed rs) (w : Where Svc Thing) :
    rungLevel (step s (a, op)) a w ≤ rungLevel s a w := by
  unfold step
  split
  swap; · exact le_rfl
  rename_i hacc
  have hal := hacc.2
  rw [rungLevel_after]
  have same_role : ∀ r, (a, r) ∈ s.org.members →
      ∃ r0, (a, r0) ∈ s.org.members ∧ roleLevel r ≤ roleLevel r0 :=
    fun r h => ⟨r, h, le_rfl⟩
  have same_grants : ∀ g ∈ s.grants, covers g.place w → Reaches s.teams g.who a →
      ∃ g0 ∈ s.grants, covers g0.place w ∧ Reaches s.teams g0.who a ∧
        level g.rung ≤ level g0.rung := fun g hg hc hr => ⟨g, hg, hc, hr, le_rfl⟩
  have org_role : ∀ (op' : Organisation.Op Key), Organisation.Allowed s.org a op' →
      (∀ r, op' ≠ .add a r) → ∀ r, (a, r) ∈ (Organisation.effect s.org a op').members →
      ∃ r0, (a, r0) ∈ s.org.members ∧ roleLevel r ≤ roleLevel r0 := by
    intro op' h1 _ r h
    obtain ⟨ra, hra, -⟩ := id h1
    refine ⟨ra, hra, roleLevel_mono ?_⟩
    apply Organisation.no_self_promotion hi.1 hra
    rw [org_step_eq h1]; exact h
  cases op with
  | add k r => exact rungLevel_le (org_role _ hal.2 (fun r h => hal.1 (by cases h; rfl))) same_grants
  | setRole k r => exact rungLevel_le (org_role _ hal (by simp)) same_grants
  | configure st => exact rungLevel_le (org_role _ hal (by simp)) same_grants
  | remove k =>
    apply rungLevel_le
    · intro r h
      simp only [change, dropPerson] at h
      split_ifs at h with hm
      · exact org_role _ (by simpa [Allowed, hm] using hal.2) (by simp) r h
      · exact ⟨r, h, le_rfl⟩
    · intro g hg hc hr
      simp only [change, dropPerson] at hg hr
      split_ifs at hg hr <;>
      · refine ⟨g, List.mem_of_mem_filter hg, hc, ?_, le_rfl⟩
        cases hw : g.who with
        | person p => rw [hw] at hr; exact hr
        | team t =>
          rw [hw] at hr
          obtain ⟨T, hT, hid, hk⟩ := hr
          obtain ⟨T0, hT0, rfl⟩ := List.mem_map.1 hT
          exact ⟨T0, hT0, hid, List.mem_of_mem_filter hk⟩
  | leave =>
    apply rungLevel_le
    · intro r h
      simp only [change, dropPerson] at h
      split_ifs at h with hm
      · exact org_role _ (hal.2 hm) (by simp) r h
      · exact ⟨r, h, le_rfl⟩
    · intro g hg hc hr
      simp only [change, dropPerson] at hg hr
      split_ifs at hg hr <;>
      · refine ⟨g, List.mem_of_mem_filter hg, hc, ?_, le_rfl⟩
        cases hw : g.who with
        | person p => rw [hw] at hr; exact hr
        | team t =>
          rw [hw] at hr
          obtain ⟨T, hT, hid, hk⟩ := hr
          obtain ⟨T0, hT0, rfl⟩ := List.mem_map.1 hT
          exact ⟨T0, hT0, hid, List.mem_of_mem_filter hk⟩
  | grant g0 =>
    apply rungLevel_le
    · intro r h; simp only [change] at h; split_ifs at h <;> exact ⟨r, h, le_rfl⟩
    · intro g hg hc hr
      simp only [change] at hg hr; split_ifs at hg hr
      · obtain ⟨g1, hg1, rfl⟩ := List.mem_map.1 hg
        split_ifs at hc hr ⊢ with hs
        · exact absurd (hs.1 ▸ hr) hal.1
        · exact ⟨g1, hg1, hc, hr, le_rfl⟩
      · rcases List.mem_append.1 hg with hg | hg
        · exact ⟨g, hg, hc, hr, le_rfl⟩
        · rw [List.mem_singleton.1 hg] at hr; exact absurd hr hal.1
  | ungrant who v =>
    exact rungLevel_le same_role fun g hg hc hr =>
      ⟨g, List.mem_of_mem_filter hg, hc, hr, le_rfl⟩
  | addTeam =>
    refine rungLevel_le (fun r h => ⟨r, h, le_rfl⟩) ?_
    intro g hg hc hr
    refine ⟨g, hg, hc, ?_, le_rfl⟩
    cases hw : g.who with
    | person p => rw [hw] at hr; exact hr
    | team t =>
      rw [hw] at hr
      obtain ⟨T, hT, hid, hk⟩ := hr
      rcases List.mem_append.1 hT with hT | hT
      · exact ⟨T, hT, hid, hk⟩
      · rw [List.mem_singleton.1 hT] at hk; cases hk
  | dropTeam t =>
    refine rungLevel_le (fun r h => ⟨r, h, le_rfl⟩) ?_
    intro g hg hc hr
    refine ⟨g, List.mem_of_mem_filter hg, hc, ?_, le_rfl⟩
    cases hw : g.who with
    | person p => rw [hw] at hr; exact hr
    | team t' =>
      rw [hw] at hr
      obtain ⟨T, hT, hid, hk⟩ := hr
      exact ⟨T, List.mem_of_mem_filter hT, hid, hk⟩
  | join t j =>
    refine rungLevel_le (fun r h => ⟨r, h, le_rfl⟩) ?_
    intro g hg hc hr
    refine ⟨g, hg, hc, ?_, le_rfl⟩
    cases hw : g.who with
    | person p => rw [hw] at hr; exact hr
    | team t' =>
      rw [hw] at hr
      obtain ⟨T, hT, hid, hk⟩ := hr
      obtain ⟨T0, hT0, rfl⟩ := List.mem_map.1 hT
      split_ifs at hid hk
      · rcases List.mem_append.1 hk with hk | hk
        · exact ⟨T0, hT0, hid, hk⟩
        · exact absurd (List.mem_singleton.1 hk) (fun h => hal.1 h.symm)
      · exact ⟨T0, hT0, hid, hk⟩
  | part t j =>
    refine rungLevel_le (fun r h => ⟨r, h, le_rfl⟩) ?_
    intro g hg hc hr
    refine ⟨g, hg, hc, ?_, le_rfl⟩
    cases hw : g.who with
    | person p => rw [hw] at hr; exact hr
    | team t' =>
      rw [hw] at hr
      obtain ⟨T, hT, hid, hk⟩ := hr
      obtain ⟨T0, hT0, rfl⟩ := List.mem_map.1 hT
      split_ifs at hid hk
      · exact ⟨T0, hT0, hid, List.mem_of_mem_filter hk⟩
      · exact ⟨T0, hT0, hid, hk⟩
  | succeed rs => exact absurd rfl (hop rs)
  | close => exact rungLevel_le same_role same_grants

/-- Owner comes only with the owner role: no grant reaches above Manage. -/
theorem owner_rung_needs_role {svcs : List Svc} {s : Record Key Svc Thing} (hi : Inv svcs s)
    {k : Key} {w : Where Svc Thing} (h : level .owner ≤ rungLevel s k w) :
    (k, .owner) ∈ s.org.members := by
  rcases fmax_mem_or_zero (levels s k w) with h0 | h0
  · unfold rungLevel at h; rw [h0] at h; simp [level] at h
  · rcases mem_levels.1 h0 with ⟨r, hr, he⟩ | ⟨g, hg, -, -, he⟩
    · unfold rungLevel at h; rw [he] at h
      cases r <;> simp_all [roleLevel, defaultRung, level]
    · unfold rungLevel at h; rw [he] at h
      have := hi.2.2.2.2.1 g hg
      simp [level] at h this; omega

/-! ## Item 12: the last owner stays -/

theorem org_last_owner {o : Organisation.Org Key} (hi : Organisation.Inv o) {k a : Key}
    {op : Organisation.Op Key} (hal : Organisation.Allowed o a op) (hk : (k, .owner) ∈ o.members)
    (hl : Organisation.ownerCount o ≤ 1) : (k, .owner) ∈ (Organisation.effect o a op).members := by
  rw [← org_step_eq hal]; exact Organisation.last_owner_stays hi hk hl _

/-- Item 12: the last owner is never removed, demoted or let go, by any change but `Succeed`
(ownership passing on, `Accounts.Succession`). -/
theorem last_owner_stays {svcs : List Svc} {s : Record Key Svc Thing} (hi : Inv svcs s)
    {k : Key} (hk : (k, .owner) ∈ s.org.members) (hl : Organisation.ownerCount s.org ≤ 1)
    (x : Key × Op Key Svc Thing) (hop : ∀ rs, x.2 ≠ .succeed rs) :
    (k, .owner) ∈ (step s x).org.members := by
  obtain ⟨a, op⟩ := x
  unfold step
  split
  swap; · exact hk
  rename_i hacc
  have hal := hacc.2
  show (k, .owner) ∈ (change s a op).org.members
  cases op with
  | add j r => exact org_last_owner hi.1 hal.2 hk hl
  | setRole j r => exact org_last_owner hi.1 hal hk hl
  | configure st => exact org_last_owner hi.1 hal hk hl
  | remove j =>
    simp only [change, dropPerson]
    have h2 := hal.2
    split_ifs at h2 ⊢ with hm
    · exact org_last_owner hi.1 h2 hk hl
    · exact hk
  | leave =>
    simp only [change, dropPerson]
    split_ifs with hm
    · exact org_last_owner hi.1 (hal.2 hm) hk hl
    · exact hk
  | grant g => simp only [change]; split_ifs <;> exact hk
  | succeed rs => exact absurd rfl (hop rs)
  | _ => exact hk

/-! ## Room: sets never outnumber services and grants; taking back is never refused -/

theorem things_le {grants : List (Grant Key Svc Thing)} {keys : List (KeySet Svc Thing)}
    (hnd : (keys.map (·.place)).Nodup)
    (h : ∀ ks ∈ keys, ∃ g ∈ grants, g.place = ks.place) : keys.length ≤ grants.length := by
  have hsub : keys.map (·.place) ⊆ grants.map (·.place) := by
    intro w hw
    obtain ⟨ks, hks, rfl⟩ := List.mem_map.1 hw
    obtain ⟨g, hg, hp⟩ := h ks hks
    exact List.mem_map.2 ⟨g, hg, hp⟩
  have := (hnd.subperm hsub).length_le
  simpa using this

/-- Sets never outnumber the services and the grants. -/
theorem keys_le {svcs : List Svc} {s : Record Key Svc Thing} (hi : Inv svcs s) :
    s.keys.length ≤ svcs.length + s.grants.length := by
  obtain ⟨-, hnd, -, -, -, hback⟩ := hi
  have hsplit := List.length_eq_length_filter_add (l := s.keys)
    (fun ks => decide (∃ sv ∈ svcs, ks.place = .service sv))
  have h1 : (s.keys.filter fun ks => decide (∃ sv ∈ svcs, ks.place = .service sv)).length ≤
      svcs.length := by
    have hnd1 := (List.filter_sublist (l := s.keys)
      (p := fun ks => decide (∃ sv ∈ svcs, ks.place = .service sv))).map (·.place) |>.nodup hnd
    have hsub : (s.keys.filter fun ks => decide (∃ sv ∈ svcs, ks.place = .service sv)).map
        (·.place) ⊆ svcs.map (Where.service (Thing := Thing)) := by
      intro w hw
      obtain ⟨ks, hks, rfl⟩ := List.mem_map.1 hw
      obtain ⟨sv, hsv, hp⟩ := of_decide_eq_true (List.mem_filter.1 hks).2
      exact List.mem_map.2 ⟨sv, hsv, hp.symm⟩
    simpa using (hnd1.subperm hsub).length_le
  have h2 : (s.keys.filter fun ks => !decide (∃ sv ∈ svcs, ks.place = .service sv)).length ≤
      s.grants.length := by
    apply things_le ((List.filter_sublist.map _).nodup hnd)
    intro ks hks
    have hf := List.mem_filter.1 hks
    rcases hback ks hf.1 with h | ⟨-, h⟩
    · simp [h] at hf
    · exact h
  omega

/-- `Refused::Full` as the code has it: a new role, grant, team or team member past its bound,
or new thing sets charged to the actor (for what its change gave) past its window. -/
def Full (roles grants teams people : ℕ) (windowFull : Prop) (s : Record Key Svc Thing) (a : Key)
    (op : Op Key Svc Thing) : Prop :=
  (match op with
   | .add _ _ => roles ≤ s.org.members.length
   | .grant g => (¬ ∃ g' ∈ s.grants, SameGrant g' g.who g.place) ∧ grants ≤ s.grants.length
   | .addTeam => teams ≤ s.teams.length
   | .join t _ => people ≤ (teamPeople s.teams t).length
   | _ => False) ∨
  ((needed (change s a op) (gaining s op)).length ≠ 0 ∧ windowFull)

def Revocation : Op Key Svc Thing → Prop
  | .ungrant _ _ | .remove _ | .leave | .part _ _ | .dropTeam _ => True
  | _ => False

/-- A taking back is never refused for room. -/
theorem revocation_never_full {op : Op Key Svc Thing} (hr : Revocation op) (roles grants teams
    people : ℕ) (windowFull : Prop) (s : Record Key Svc Thing) (a : Key) :
    ¬ Full roles grants teams people windowFull s a op := by
  rintro (h | ⟨h, -⟩) <;> cases op <;> simp_all [Revocation, Full, gaining, needed]

theorem needed_nil (s : Record Key Svc Thing) : needed s [] = [] := rfl

/-- A taking back the rules allow fits the epoch counter whenever the counter is below its
bound by the record's sets and grants (`Refused::Exhausted` cannot happen): fewer than
`epochMax - nextEpoch` epochs are taken. With `keys_le` the hypothesis follows from
`nextEpoch + SERVICES + 2 * MAX_GRANTS ≤ 2^64 - 1`. -/
theorem revocation_fits {s : Record Key Svc Thing} {a : Key} {op : Op Key Svc Thing} (hr : Revocation op) (epochMax : ℕ)
    (hb : s.nextEpoch + s.keys.length + s.grants.length ≤ epochMax) :
    (after s a op).nextEpoch ≤ epochMax := by
  have hck := change_keys s a op
  have hgain : gaining s op = [] := by cases op <;> simp_all [Revocation, gaining]
  simp only [after, hck.1, hgain, needed_nil, makeSets]
  set L := Lost s (change s a op) (affected s a op)
  have hb1 := (bump_counter L s.nextEpoch s.keys).2
  set k2 := freeUnused (change s a op).grants (emptied s a op) (bump L s.nextEpoch s.keys).1
  obtain ⟨news, -, h2, h3, h4⟩ := makeSets_spec (needed (change s a op) (affected s a op)) k2
    (bump L s.nextEpoch s.keys).2
  rw [h2]
  have hn : news.length ≤ (change s a op).grants.length :=
    things_le h4 fun ks hks => needed_place (h3 ks hks).1
  have hg : (change s a op).grants.length ≤ s.grants.length := by
    cases op <;> simp_all [Revocation, change, dropPerson] <;>
      first
      | exact List.length_filter_le _ _
      | (split_ifs <;> exact List.length_filter_le _ _)
  omega

/-- `revocation_fits` with the record's bounds: with at most `maxGrants` grants and the counter
at most `epochMax - (SERVICES + 2 * maxGrants)`, an allowed taking back always fits. -/
theorem revocation_fits_caps {svcs : List Svc} {s : Record Key Svc Thing} (hi : Inv svcs s)
    {a : Key} {op : Op Key Svc Thing} (hr : Revocation op) {maxGrants epochMax : ℕ}
    (hg : s.grants.length ≤ maxGrants)
    (hb : s.nextEpoch + svcs.length + 2 * maxGrants ≤ epochMax) :
    (after s a op).nextEpoch ≤ epochMax := by
  have := keys_le hi
  exact revocation_fits hr epochMax (by omega)

end Accounts.Access
