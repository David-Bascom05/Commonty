import Accounts.Access

/-!
Limited keys (docs/design/limited-keys.md), on top of the access ladder of `Accounts.Access`:
a key is not a second authority. `decide` is `limited::rules::decide`: the access rules for the
maker first (`access::allows`: the record open and the maker's rung there enough), then the key's
own limits. The list of keys changes only by `Change` (`limited::list::KeyList::apply`).

* `key_within_maker`: what a key may do, its maker may do, now.
* `maker_gone`: a maker who reaches nothing there, or a closed record: the key does nothing.
* `maker_cannot_widen`: no change the maker makes to the record lets a key do what the maker could
  not already do there (from `Access.no_self_raise`).
* `ended`, `narrower`: an ended key does nothing; fewer actions and parts allow no more.
* `reads_only`, `only_all_unasked`: the four levels, at every thing reached that covers the step.
* `own_level_only`: a thing reached that does not cover the step has no say in it.
* `more_careful`: things with levels of their own, none less careful than the key's: held to the
  key's level alone, as by whoever knows no others, the key does no more unasked.
* `no_change_widens`: after any changes, every key listed has no more than the powers some change
  made it with: `Change.take`, the one that alters a key, takes a thing away.
* `cancelled_stays_gone`: a cancelled id does nothing until a new key is made under it.
-/

namespace Accounts.Limited

open Accounts.Access

inductive Level where
  | ask | read | default | all
  deriving DecidableEq

variable {Key Svc Thing Act Part : Type} [DecidableEq Key]

/-- What an action is: the rung its maker must hold, and what kind of step it is. -/
structure Kind (Act : Type) where
  needs : Act → ℕ
  writes : Act → Prop
  risky : Act → Prop
  needs_pos : ∀ a, 1 ≤ needs a

/-- `rules::Reach`: which parts of which thing it covers, and its own level where it has one. -/
structure Reach (Svc Thing Part : Type) where
  covers : Where Svc Thing → Part → Prop
  level : Option Level

/-- `rules::Grant`: the actions named, what is reached, its end and its level. -/
structure Grant (Svc Thing Act Part : Type) where
  actions : Act → Prop
  reach : Reach Svc Thing Part → Prop
  ends : ℕ
  level : Level
  noAsking : Prop

/-- The levels a step is held to: those of every thing reached that covers it. -/
def At (g : Grant Svc Thing Act Part) (w : Where Svc Thing) (p : Part) (l : Level) : Prop :=
  ∃ r, g.reach r ∧ r.covers w p ∧ l = r.level.getD g.level

/-- `Level::asks`. -/
def asks (K : Kind Act) (l : Level) (a : Act) : Prop := l = .ask ∨ (K.risky a ∧ l ≠ .all)

/-- `rules::decide`: the access rules for the maker, then the key. -/
def Allows (K : Kind Act) (s : Record Key Svc Thing) (maker : Key)
    (g : Grant Svc Thing Act Part) (now : ℕ) (w : Where Svc Thing) (p : Part) (a : Act) : Prop :=
  (s.closed = false ∧ K.needs a ≤ rungLevel s maker w) ∧
    now < g.ends ∧ g.actions a ∧ (∃ l, At g w p l) ∧
    (∀ l, At g w p l → ¬ (l = .read ∧ K.writes a)) ∧
    ¬ ((∃ l, At g w p l ∧ asks K l a) ∧ g.noAsking)

/-- `rules::Verdict::Allow`: done without a question. -/
def Unasked (K : Kind Act) (g : Grant Svc Thing Act Part) (w : Where Svc Thing) (p : Part)
    (a : Act) : Prop := ∀ l, At g w p l → ¬ asks K l a

variable {K : Kind Act} {s : Record Key Svc Thing} {m : Key} {g : Grant Svc Thing Act Part}
  {now : ℕ} {w : Where Svc Thing} {p : Part} {a : Act}

theorem key_within_maker (h : Allows K s m g now w p a) :
    s.closed = false ∧ K.needs a ≤ rungLevel s m w := h.1

theorem maker_holds (h : Allows K s m g now w p a) : Holds s m w :=
  ⟨h.1.1, le_trans (K.needs_pos a) h.1.2⟩

theorem maker_gone (h : rungLevel s m w = 0 ∨ s.closed = true) :
    ¬ Allows K s m g now w p a := by
  intro d
  rcases h with h | h
  · have := le_trans (K.needs_pos a) d.1.2
    omega
  · rw [d.1.1] at h
    exact Bool.noConfusion h

/-- The maker cannot give a key, by changing the record, a power they did not have there. -/
theorem maker_cannot_widen [DecidableEq Svc] [DecidableEq Thing] {svcs : List Svc} (hi : Inv svcs s)
    {op : Access.Op Key Svc Thing} (hop : ∀ rs, op ≠ .succeed rs)
    (h : Allows K (step s (m, op)) m g now w p a) : K.needs a ≤ rungLevel s m w :=
  le_trans h.1.2 (no_self_raise hi hop w)

theorem ended (h : g.ends ≤ now) : ¬ Allows K s m g now w p a := fun d =>
  absurd d.2.1 (by omega)

/-- A key with fewer actions, or less time, allows no more. -/
theorem narrower {g' : Grant Svc Thing Act Part} (ha : ∀ x, g'.actions x → g.actions x)
    (hr : g'.reach = g.reach) (he : g'.ends ≤ g.ends)
    (hl : g'.level = g.level) (hn : g'.noAsking = g.noAsking)
    (h : Allows K s m g' now w p a) : Allows K s m g now w p a := by
  obtain ⟨hm, ht, hact, hreach, hread, hask⟩ := h
  have hat : ∀ l, At g' w p l ↔ At g w p l := by
    intro l
    simp only [At, hr, hl]
  refine ⟨hm, lt_of_lt_of_le ht he, ha _ hact, ?_, ?_, ?_⟩
  · exact hreach.imp fun l => (hat l).1
  · exact fun l h => hread l ((hat l).2 h)
  · rintro ⟨⟨l, h, hq⟩, hno⟩
    exact hask ⟨⟨l, (hat l).2 h, hq⟩, hn ▸ hno⟩

/-- `Grant::without`: a thing taken out. Where nothing taken out covers a step, the step is decided
as before; where it was all that covered it, the key does nothing. -/
theorem taken_out {g' : Grant Svc Thing Act Part} (gone : Reach Svc Thing Part → Prop)
    (hr : ∀ r, g'.reach r ↔ g.reach r ∧ ¬ gone r) (ha : ∀ x, g'.actions x → g.actions x)
    (he : g'.ends = g.ends) (hl : g'.level = g.level) (hn : g'.noAsking = g.noAsking)
    (hc : ∀ r, g.reach r → r.covers w p → gone r ∨ ∀ q, g.reach q → q.covers w p → ¬ gone q)
    (h : Allows K s m g' now w p a) : Allows K s m g now w p a := by
  obtain ⟨hm, ht, hact, ⟨l0, r0, hr0, hc0, hl0⟩, hread, hask⟩ := h
  have none_gone : ∀ q, g.reach q → q.covers w p → ¬ gone q := by
    rcases hc r0 ((hr r0).1 hr0).1 hc0 with h | h
    · exact absurd h ((hr r0).1 hr0).2
    · exact h
  have hat : ∀ l, At g w p l → At g' w p l := by
    rintro l ⟨r, h1, h2, h3⟩
    exact ⟨r, (hr r).2 ⟨h1, none_gone r h1 h2⟩, h2, hl ▸ h3⟩
  refine ⟨hm, he ▸ ht, ha _ hact, ⟨l0, r0, ((hr r0).1 hr0).1, hc0, hl ▸ hl0⟩, ?_, ?_⟩
  · exact fun l h => hread l (hat l h)
  · rintro ⟨⟨l, h, hq⟩, hno⟩
    exact hask ⟨⟨l, hat l h, hq⟩, hn ▸ hno⟩

theorem reads_only {l : Level} (hw : At g w p l) (hl : l = .read) (h : Allows K s m g now w p a) :
    ¬ K.writes a :=
  fun hr => h.2.2.2.2.1 l hw ⟨hl, hr⟩

/-- A risky step is done unasked only where every thing that covers it says so. -/
theorem only_all_unasked (hr : K.risky a) (h : Unasked K g w p a) {l : Level} (hl : At g w p l) :
    l = .all := by
  by_contra hne
  exact h l hl (Or.inr ⟨hr, hne⟩)

/-- What covers a step decides it: a bucket's level says nothing of a repository. -/
theorem own_level_only {g' : Grant Svc Thing Act Part} (hl : g'.level = g.level)
    (hr : ∀ r, r.covers w p → (g'.reach r ↔ g.reach r)) (l : Level) : At g' w p l ↔ At g w p l := by
  constructor
  · rintro ⟨r, h1, h2, h3⟩
    exact ⟨r, (hr r h2).1 h1, h2, hl ▸ h3⟩
  · rintro ⟨r, h1, h2, h3⟩
    exact ⟨r, (hr r h2).2 h1, h2, hl ▸ h3⟩

/-- `Level`'s order in the code, the most careful first. -/
def Level.rank : Level → ℕ
  | .ask => 0 | .read => 1 | .default => 2 | .all => 3

/-- `Grant::check`: no thing's own level is less careful than the key's. What the key's level
alone lets go unasked, every thing's does. -/
theorem more_careful (hc : ∀ r, g.reach r → ∀ l, r.level = some l → g.level.rank ≤ l.rank)
    (h : ¬ asks K g.level a) : Unasked K g w p a := by
  rintro l ⟨r, h1, -, rfl⟩ hq
  rcases hl : r.level with _ | l
  · simp only [hl, Option.getD_none] at hq
    exact h hq
  · simp only [hl, Option.getD_some] at hq
    have := hc r h1 l hl
    rcases hq with rfl | ⟨hr, hne⟩
    · have : g.level = .ask := by
        revert this
        cases g.level <;> simp [Level.rank]
      exact h (Or.inl this)
    · refine h (Or.inr ⟨hr, fun hall => hne ?_⟩)
      rw [hall] at this
      revert this
      cases l <;> simp [Level.rank]

/-! The list of keys. -/

variable {Id G T : Type} [DecidableEq Id]

inductive Change (Id G T : Type) where
  | make (id : Id) (g : G)
  | cancel (id : Id)
  | replace (old new : Id)
  | take (id : Id) (thing : T)

abbrev Keys (Id G : Type) := Id → Option G

/-- `KeyList::apply`: a refused change changes nothing. `renew` is the grant a replacement
gets: the same powers, a new start and end. `without` is `Grant::without`: the grant less a thing,
or nothing. -/
def apply (renew : G → G) (without : T → G → Option G) (l : Keys Id G) :
    Change Id G T → Keys Id G
  | .make id g => fun x => if x = id ∧ l id = none then some g else l x
  | .cancel id => fun x => if x = id then none else l x
  | .replace old new =>
      match l old, l new with
      | some g, none => fun x => if x = new then some (renew g) else if x = old then none else l x
      | _, _ => l
  | .take id t => fun x => if x = id then (l id).bind (without t) else l x

/-- What a key may do, apart from when: `renew` keeps it and `without` only lessens it, so whatever
the changes, a key has no more (`le`) than some change made it with. -/
theorem no_change_widens (le : G → G → Prop) (refl : ∀ g, le g g)
    (trans : ∀ a b c, le a b → le b c → le a c) (renew : G → G) (without : T → G → Option G)
    (hr : ∀ g, le (renew g) g) (ht : ∀ t g g', without t g = some g' → le g' g)
    (cs : List (Change Id G T)) (l : Keys Id G) {id : Id} {g : G}
    (h : cs.foldl (apply renew without) l id = some g) :
    (∃ id0 g0, l id0 = some g0 ∧ le g g0) ∨
      (∃ id0 g0, Change.make id0 g0 ∈ cs ∧ le g g0) := by
  induction cs generalizing l with
  | nil => exact Or.inl ⟨id, g, h, refl g⟩
  | cons c cs ih =>
      rcases ih (apply renew without l c) h with ⟨i, g0, h0, hp⟩ | ⟨i, g0, h0, hp⟩
      swap
      · exact Or.inr ⟨i, g0, List.mem_cons_of_mem _ h0, hp⟩
      cases c with
      | make j gj =>
          simp only [apply] at h0
          split at h0
          · obtain rfl := Option.some.inj h0
            exact Or.inr ⟨j, gj, List.mem_cons_self .., hp⟩
          · exact Or.inl ⟨i, g0, h0, hp⟩
      | cancel j =>
          simp only [apply] at h0
          split at h0
          · cases h0
          · exact Or.inl ⟨i, g0, h0, hp⟩
      | take j t =>
          simp only [apply] at h0
          split at h0
          · obtain ⟨g1, h1, h2⟩ := Option.bind_eq_some_iff.1 h0
            exact Or.inl ⟨j, g1, h1, trans _ _ _ hp (ht t g1 g0 h2)⟩
          · exact Or.inl ⟨i, g0, h0, hp⟩
      | replace old new =>
          rcases hold : l old with _ | gold <;> rcases hnew : l new with _ | gnew <;>
            simp only [apply, hold, hnew] at h0
          case some.none =>
            by_cases h1 : i = new
            · rw [ite_eq_left h1] at h0
              obtain rfl := Option.some.inj h0
              exact Or.inl ⟨old, gold, hold, trans _ _ _ hp (hr gold)⟩
            · rw [ite_eq_right h1] at h0
              by_cases h2 : i = old
              · rw [ite_eq_left h2] at h0
                cases h0
              · rw [ite_eq_right h2] at h0
                exact Or.inl ⟨i, g0, h0, hp⟩
          all_goals exact Or.inl ⟨i, g0, h0, hp⟩

theorem cancelled_stays_gone (renew : G → G) (without : T → G → Option G)
    (cs : List (Change Id G T)) (l : Keys Id G) (id : Id)
    (h : l id = none) (hm : ∀ g, Change.make id g ∉ cs) (hp : ∀ old, Change.replace old id ∉ cs) :
    cs.foldl (apply renew without) l id = none := by
  induction cs generalizing l with
  | nil => exact h
  | cons c cs ih =>
      refine ih (apply renew without l c) ?_ (fun g hg => hm g (List.mem_cons_of_mem _ hg))
        (fun o ho => hp o (List.mem_cons_of_mem _ ho))
      cases c with
      | make j gj =>
          have hj : id ≠ j := fun e => hm gj (by rw [e]; exact List.mem_cons_self ..)
          simp [apply, hj, h]
      | cancel j => simp only [apply]; split <;> simp [h]
      | take j t =>
          simp only [apply]
          split
          · next e => subst e; simp [h]
          · exact h
      | replace old new =>
          have hn : id ≠ new := fun e => hp old (by rw [e]; exact List.mem_cons_self ..)
          rcases hold : l old with _ | gold <;> rcases hnew : l new with _ | gnew <;>
            simp only [apply, hold, hnew]
          case some.none =>
            rw [ite_eq_right hn]
            split
            · rfl
            · exact h
          all_goals exact h

end Accounts.Limited
