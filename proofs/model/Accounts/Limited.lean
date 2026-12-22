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
* `reads_only`, `only_all_unasked`: the four levels.
* `no_change_widens`: after any changes, every key listed has the powers some change made it with.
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

/-- `rules::Grant`: the actions named, the parts of things reached, its end and its level. -/
structure Grant (Svc Thing Act Part : Type) where
  actions : Act → Prop
  reaches : Where Svc Thing → Part → Prop
  ends : ℕ
  level : Level
  noAsking : Prop

/-- `Level::asks`. -/
def asks (K : Kind Act) (l : Level) (a : Act) : Prop := l = .ask ∨ (K.risky a ∧ l ≠ .all)

/-- `rules::decide`: the access rules for the maker, then the key. -/
def Allows (K : Kind Act) (s : Record Key Svc Thing) (maker : Key)
    (g : Grant Svc Thing Act Part) (now : ℕ) (w : Where Svc Thing) (p : Part) (a : Act) : Prop :=
  (s.closed = false ∧ K.needs a ≤ rungLevel s maker w) ∧
    now < g.ends ∧ g.actions a ∧ g.reaches w p ∧
    ¬ (g.level = .read ∧ K.writes a) ∧ ¬ (asks K g.level a ∧ g.noAsking)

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

/-- A key with no more actions, parts or time allows no more. -/
theorem narrower {g' : Grant Svc Thing Act Part} (ha : ∀ x, g'.actions x → g.actions x)
    (hr : ∀ w p, g'.reaches w p → g.reaches w p) (he : g'.ends ≤ g.ends)
    (hl : g'.level = g.level) (hn : g'.noAsking = g.noAsking)
    (h : Allows K s m g' now w p a) : Allows K s m g now w p a := by
  obtain ⟨hm, ht, hact, hreach, hread, hask⟩ := h
  exact ⟨hm, lt_of_lt_of_le ht he, ha _ hact, hr _ _ hreach, hl ▸ hread, hl ▸ hn ▸ hask⟩

theorem reads_only (hl : g.level = .read) (h : Allows K s m g now w p a) : ¬ K.writes a :=
  fun hw => h.2.2.2.2.1 ⟨hl, hw⟩

theorem only_all_unasked (hr : K.risky a) (h : ¬ asks K g.level a) : g.level = .all := by
  by_contra hl
  exact h (Or.inr ⟨hr, hl⟩)

/-! The list of keys. -/

variable {Id G : Type} [DecidableEq Id]

inductive Change (Id G : Type) where
  | make (id : Id) (g : G)
  | cancel (id : Id)
  | replace (old new : Id)

abbrev Keys (Id G : Type) := Id → Option G

/-- `KeyList::apply`: a refused change changes nothing. `renew` is the grant a replacement
gets: the same powers, a new start and end. -/
def apply (renew : G → G) (l : Keys Id G) : Change Id G → Keys Id G
  | .make id g => fun x => if x = id ∧ l id = none then some g else l x
  | .cancel id => fun x => if x = id then none else l x
  | .replace old new =>
      match l old, l new with
      | some g, none => fun x => if x = new then some (renew g) else if x = old then none else l x
      | _, _ => l

/-- What a key may do, apart from when: `renew` keeps it. -/
theorem no_change_widens {P : Type} (powers : G → P) (renew : G → G)
    (hr : ∀ g, powers (renew g) = powers g) (cs : List (Change Id G)) (l : Keys Id G)
    {id : Id} {g : G} (h : cs.foldl (apply renew) l id = some g) :
    (∃ id0 g0, l id0 = some g0 ∧ powers g0 = powers g) ∨
      (∃ id0 g0, Change.make id0 g0 ∈ cs ∧ powers g0 = powers g) := by
  induction cs generalizing l with
  | nil => exact Or.inl ⟨id, g, h, rfl⟩
  | cons c cs ih =>
      rcases ih (apply renew l c) h with ⟨i, g0, h0, hp⟩ | ⟨i, g0, h0, hp⟩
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
      | replace old new =>
          rcases hold : l old with _ | gold <;> rcases hnew : l new with _ | gnew <;>
            simp only [apply, hold, hnew] at h0
          case some.none =>
            by_cases h1 : i = new
            · rw [ite_eq_left h1] at h0
              obtain rfl := Option.some.inj h0
              exact Or.inl ⟨old, gold, hold, (hr gold).symm.trans hp⟩
            · rw [ite_eq_right h1] at h0
              by_cases h2 : i = old
              · rw [ite_eq_left h2] at h0
                cases h0
              · rw [ite_eq_right h2] at h0
                exact Or.inl ⟨i, g0, h0, hp⟩
          all_goals exact Or.inl ⟨i, g0, h0, hp⟩

theorem cancelled_stays_gone (renew : G → G) (cs : List (Change Id G)) (l : Keys Id G) (id : Id)
    (h : l id = none) (hm : ∀ g, Change.make id g ∉ cs) (hp : ∀ old, Change.replace old id ∉ cs) :
    cs.foldl (apply renew) l id = none := by
  induction cs generalizing l with
  | nil => exact h
  | cons c cs ih =>
      refine ih (apply renew l c) ?_ (fun g hg => hm g (List.mem_cons_of_mem _ hg))
        (fun o ho => hp o (List.mem_cons_of_mem _ ho))
      cases c with
      | make j gj =>
          have hj : id ≠ j := fun e => hm gj (by rw [e]; exact List.mem_cons_self ..)
          simp [apply, hj, h]
      | cancel j => simp only [apply]; split <;> simp [h]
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
