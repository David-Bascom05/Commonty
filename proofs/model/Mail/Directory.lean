import Mathlib

/-!
email.md "What is proved", item 1: every address delivers to at most one account, through
renames and aliases made and switched off in any order.

The directory (`commonty-mail-core` `directory.rs`, the mail Worker's `Directory`): usernames,
old ones included, from the names table the users Worker signs; aliases made by an account's
devices, switched off and on, never freed. An address is a byte list; a username never holds a
dot (byte 46), an alias always does (`address.rs`; the Aeneas proofs in
`proofs/code/mail-lean` show the Rust checks decide that).

Adversary: steps in any order, any number of times, with any arguments: tables naming any
names for any accounts, aliases asked for by any account, switches by anyone. A step whose
guard fails is refused and changes nothing, so only the guarded steps are modelled.

* `holds_unique`: in every reachable directory an address has at most one holder.
* `holds_mono`: no step takes an address from its holder (nor gives it to another).
* `delivers_to_one_account`: if mail to `s` is delivered to `k` at one time and to `k'` at any
  later time, then `k = k'`.
-/

namespace Mail.Directory

abbrev Addr := List ℕ
abbrev Acct := ℕ

def HasDot (s : Addr) : Prop := 46 ∈ s

structure Alias where
  name : Addr
  acct : Acct
  on : Bool

structure Dir where
  names : List (Addr × Acct)
  aliases : List Alias

/-- `holder`: the account an address belongs to, switched off or not. -/
def Holds (d : Dir) (s : Addr) (k : Acct) : Prop :=
  (s, k) ∈ d.names ∨ ∃ a ∈ d.aliases, a.name = s ∧ a.acct = k

/-- `deliver`: a username to its holder; an alias to its account, only while it is on. -/
def Delivers (d : Dir) (s : Addr) (k : Acct) : Prop :=
  (¬ HasDot s ∧ (s, k) ∈ d.names) ∨ (HasDot s ∧ ∃ a ∈ d.aliases, a.name = s ∧ a.acct = k ∧ a.on)

/-- What every directory keeps: names without dots, each held once; aliases with dots, each
name once. -/
structure Inv (d : Dir) : Prop where
  names_dotless : ∀ p ∈ d.names, ¬ HasDot p.1
  names_once : ∀ s k k', (s, k) ∈ d.names → (s, k') ∈ d.names → k = k'
  aliases_dotted : ∀ a ∈ d.aliases, HasDot a.name
  aliases_once : ∀ a ∈ d.aliases, ∀ b ∈ d.aliases, a.name = b.name → a.acct = b.acct

def empty : Dir := ⟨[], []⟩

def switch (name : Addr) (on : Bool) (l : List Alias) : List Alias :=
  l.map fun a => if a.name = name then { a with on := on } else a

/-- The guarded steps (`take_names`, `make_alias`, `switch_alias`). -/
inductive Step : Dir → Dir → Prop
  /-- a newer names table: usernames only, each once, every name held before kept by the same
  account (`check_names`) -/
  | names (d : Dir) (new : List (Addr × Acct))
      (dotless : ∀ p ∈ new, ¬ HasDot p.1)
      (once : ∀ s k k', (s, k) ∈ new → (s, k') ∈ new → k = k')
      (kept : ∀ p ∈ d.names, p ∈ new) :
      Step d ⟨new, d.aliases⟩
  /-- an alias nobody holds, with a dot (`make_alias`; its limits only refuse more) -/
  | make (d : Dir) (name : Addr) (k : Acct)
      (dotted : HasDot name) (free : ∀ k', ¬ Holds d name k') :
      Step d ⟨d.names, ⟨name, k, true⟩ :: d.aliases⟩
  /-- an account's own alias switched off or on -/
  | switch (d : Dir) (name : Addr) (k : Acct) (on : Bool)
      (mine : ∃ a ∈ d.aliases, a.name = name ∧ a.acct = k) :
      Step d ⟨d.names, switch name on d.aliases⟩

inductive Reach : Dir → Prop
  | empty : Reach empty
  | step {d d'} : Reach d → Step d d' → Reach d'

theorem mem_switch {name : Addr} {on : Bool} {l : List Alias} {b : Alias} :
    b ∈ switch name on l ↔ ∃ a ∈ l, b = if a.name = name then { a with on := on } else a := by
  unfold switch
  simp only [List.mem_map]
  constructor
  · rintro ⟨a, ha, rfl⟩; exact ⟨a, ha, rfl⟩
  · rintro ⟨a, ha, rfl⟩; exact ⟨a, ha, rfl⟩

theorem switch_keeps {name : Addr} {on : Bool} {a : Alias} :
    (if a.name = name then { a with on := on } else a).name = a.name ∧
    (if a.name = name then { a with on := on } else a).acct = a.acct := by
  split <;> simp

theorem step_inv {d d' : Dir} (h : Inv d) (s : Step d d') : Inv d' := by
  cases s with
  | names new dotless once kept =>
    exact ⟨dotless, once, h.aliases_dotted, h.aliases_once⟩
  | make name k dotted free =>
    refine ⟨h.names_dotless, h.names_once, ?_, ?_⟩
    · intro a ha
      rcases List.mem_cons.1 ha with rfl | ha
      · exact dotted
      · exact h.aliases_dotted a ha
    · intro a ha b hb hab
      rcases List.mem_cons.1 ha with rfl | ha <;> rcases List.mem_cons.1 hb with rfl | hb
      · rfl
      · exact absurd (Or.inr ⟨b, hb, hab.symm, rfl⟩) (free b.acct)
      · exact absurd (Or.inr ⟨a, ha, hab, rfl⟩) (free a.acct)
      · exact h.aliases_once a ha b hb hab
  | switch name k on mine =>
    refine ⟨h.names_dotless, h.names_once, ?_, ?_⟩
    · intro b hb
      obtain ⟨a, ha, rfl⟩ := mem_switch.1 hb
      rw [switch_keeps.1]; exact h.aliases_dotted a ha
    · intro b hb c hc hbc
      obtain ⟨a, ha, rfl⟩ := mem_switch.1 hb
      obtain ⟨a', ha', rfl⟩ := mem_switch.1 hc
      rw [switch_keeps.1, switch_keeps.1] at hbc
      rw [switch_keeps.2, switch_keeps.2]
      exact h.aliases_once a ha a' ha' hbc

theorem reach_inv {d : Dir} (h : Reach d) : Inv d := by
  induction h with
  | empty => exact ⟨by simp [empty], by simp [empty], by simp [empty], by simp [empty]⟩
  | step _ s ih => exact step_inv ih s

/-- An address has at most one holder. -/
theorem holds_unique {d : Dir} (h : Inv d) {s : Addr} {k k' : Acct}
    (hk : Holds d s k) (hk' : Holds d s k') : k = k' := by
  rcases hk with hn | ⟨a, ha, rfl, rfl⟩ <;> rcases hk' with hn' | ⟨b, hb, hbs, rfl⟩
  · exact h.names_once s k k' hn hn'
  · exact absurd (hbs ▸ h.aliases_dotted b hb) (h.names_dotless _ hn)
  · exact absurd (h.aliases_dotted a ha) (h.names_dotless _ hn')
  · exact h.aliases_once a ha b hb hbs.symm

/-- No step takes an address from its holder. -/
theorem holds_mono {d d' : Dir} (s : Step d d') {a : Addr} {k : Acct} (hk : Holds d a k) :
    Holds d' a k := by
  cases s with
  | names new _ _ kept =>
    rcases hk with hn | hal
    · exact Or.inl (kept _ hn)
    · exact Or.inr hal
  | make name k' _ _ =>
    rcases hk with hn | ⟨b, hb, h1, h2⟩
    · exact Or.inl hn
    · exact Or.inr ⟨b, List.mem_cons_of_mem _ hb, h1, h2⟩
  | switch name k' on _ =>
    rcases hk with hn | ⟨b, hb, h1, h2⟩
    · exact Or.inl hn
    · refine Or.inr ⟨_, mem_switch.2 ⟨b, hb, rfl⟩, ?_, ?_⟩
      · rw [switch_keeps.1]; exact h1
      · rw [switch_keeps.2]; exact h2

theorem delivers_holds {d : Dir} {s : Addr} {k : Acct} (h : Delivers d s k) : Holds d s k := by
  rcases h with ⟨_, hn⟩ | ⟨_, a, ha, h1, h2, _⟩
  · exact Or.inl hn
  · exact Or.inr ⟨a, ha, h1, h2⟩

/-- Steps in any order and number. -/
inductive Steps : Dir → Dir → Prop
  | refl (d : Dir) : Steps d d
  | tail {d d' d''} : Steps d d' → Step d' d'' → Steps d d''

theorem steps_holds {d d' : Dir} (h : Steps d d') {a : Addr} {k : Acct} (hk : Holds d a k) :
    Holds d' a k := by
  induction h with
  | refl => exact hk
  | tail _ s ih => exact holds_mono s ih

theorem steps_reach {d d' : Dir} (hr : Reach d) (h : Steps d d') : Reach d' := by
  induction h with
  | refl => exact hr
  | tail _ s ih => exact Reach.step ih s

/-- Headline: whatever happens between two deliveries to one address, they go to one account. -/
theorem delivers_to_one_account {d d' : Dir} (hr : Reach d) (h : Steps d d') {s : Addr}
    {k k' : Acct} (hk : Delivers d s k) (hk' : Delivers d' s k') : k = k' :=
  holds_unique (reach_inv (steps_reach hr h)) (steps_holds h (delivers_holds hk))
    (delivers_holds hk')

end Mail.Directory
