/-!
The add key (docs/design/add-key.md; `core/storage/store/src/adder.rs` `stands`, `takes`, `fits`,
`put`): what a locked phone may put down at a box.

A box is modelled by what it holds: a name's bytes, and for each device the highest numbered grant
it has seen. Names are a drop's (the add key whose it is, and the rest) or any other.

* `add_keeps_others`: whatever an adder asks, every name outside its own drop is as it was.
* `add_keeps_parts`: and every part that was there, its own too, still has its bytes.
* `add_needs_standing`: nothing at all changes unless its grant stands.
* `removed_adds_nothing`, `old_generation_adds_nothing`: with its device gone from the account's
  newest link, or the account at a newer generation, nothing changes.
* `number_only_grows`, `replaced_never_stands`: over any run of grants shown to a box, in any order
  and as often as one likes, a device's number never falls, and a grant once replaced never
  stands again.
* `drops_within_half`: however many adders add, all the account's drops together stay within the
  half that was free.
-/

namespace Storage.Adder

structure Grant where
  device : Nat
  adder : Nat
  gen : Nat
  number : Nat
  ends : Nat

/-- the account as the box holds it: the devices in its newest link, its generation -/
structure Account where
  devices : List Nat
  gen : Nat

def Stands (g : Grant) (key : Nat) (a : Account) (highest now : Nat) : Prop :=
  g.adder = key ∧ g.device ∈ a.devices ∧ g.gen = a.gen ∧ highest ≤ g.number ∧ now < g.ends

instance (g : Grant) (key : Nat) (a : Account) (highest now : Nat) :
    Decidable (Stands g key a highest now) := by unfold Stands; infer_instance

inductive Name
  | drop (key rest : Nat)
  | other (n : Nat)
deriving DecidableEq

abbrev Box := Name → Option Nat

/-- one request of an adder: its bytes are written only under its own drop, where nothing lies -/
def add (b : Box) (g : Grant) (key : Nat) (a : Account) (highest now : Nat) (fits : Bool)
    (n : Name) (bytes : Nat) : Box :=
  match n with
  | .other _ => b
  | .drop k _ =>
    if Stands g key a highest now ∧ k = key ∧ b n = none ∧ fits = true then
      fun m => if m = n then some bytes else b m
    else b

theorem add_keeps_others (b : Box) (g : Grant) (key : Nat) (a : Account) (h now : Nat) (f : Bool)
    (n m : Name) (bytes : Nat) (hm : ∀ r, m ≠ .drop key r) :
    add b g key a h now f n bytes m = b m := by
  cases n with
  | other x => rfl
  | drop k r =>
    simp only [add]
    split
    · rename_i hc
      have : m ≠ .drop k r := by rw [hc.2.1]; exact hm r
      simp [this]
    · rfl

theorem add_keeps_parts (b : Box) (g : Grant) (key : Nat) (a : Account) (h now : Nat) (f : Bool)
    (n m : Name) (bytes v : Nat) (hm : b m = some v) :
    add b g key a h now f n bytes m = some v := by
  cases n with
  | other x => exact hm
  | drop k r =>
    simp only [add]
    split
    · rename_i hc
      have : m ≠ .drop k r := by
        intro e
        rw [e, hc.2.2.1] at hm
        cases hm
      simp [this, hm]
    · exact hm

theorem add_needs_standing (b : Box) (g : Grant) (key : Nat) (a : Account) (h now : Nat) (f : Bool)
    (n : Name) (bytes : Nat) (hs : ¬ Stands g key a h now) :
    add b g key a h now f n bytes = b := by
  cases n with
  | other x => rfl
  | drop k r => simp [add, hs]

theorem removed_adds_nothing (b : Box) (g : Grant) (key : Nat) (a : Account) (h now : Nat)
    (f : Bool) (n : Name) (bytes : Nat) (hd : g.device ∉ a.devices) :
    add b g key a h now f n bytes = b :=
  add_needs_standing b g key a h now f n bytes (fun s => hd s.2.1)

theorem old_generation_adds_nothing (b : Box) (g : Grant) (key : Nat) (a : Account) (h now : Nat)
    (f : Bool) (n : Name) (bytes : Nat) (hg : g.gen < a.gen) :
    add b g key a h now f n bytes = b :=
  add_needs_standing b g key a h now f n bytes (fun s => by have := s.2.2.1; omega)

/-- the highest number seen of each device, after a grant is shown -/
def shown (seen : Nat → Nat) (g : Grant) : Nat → Nat :=
  fun d => if d = g.device ∧ seen d < g.number then g.number else seen d

theorem number_only_grows (gs : List Grant) (seen : Nat → Nat) (d : Nat) :
    seen d ≤ gs.foldl shown seen d := by
  induction gs generalizing seen with
  | nil => exact Nat.le_refl _
  | cons g gs ih =>
    refine Nat.le_trans ?_ (ih (shown seen g))
    simp only [shown]
    split
    · rename_i h; exact Nat.le_of_lt h.2
    · exact Nat.le_refl _

theorem replaced_never_stands (gs : List Grant) (seen : Nat → Nat) (g : Grant) (key : Nat)
    (a : Account) (now : Nat) (hr : g.number < seen g.device) :
    ¬ Stands g key a (gs.foldl shown seen g.device) now := by
  intro s
  have := number_only_grows gs seen g.device
  have := s.2.2.2.1
  omega

/-- the bytes under all of an account's drops, after a part of `len` is asked for by any adder -/
def grow (half : Nat) (drops len : Nat) : Nat := if drops + len ≤ half then drops + len else drops

theorem drops_within_half (half : Nat) (asked : List Nat) (drops : Nat) (h : drops ≤ half) :
    asked.foldl (grow half) drops ≤ half := by
  induction asked generalizing drops with
  | nil => exact h
  | cons len rest ih =>
    apply ih
    simp only [grow]
    split <;> assumption

end Storage.Adder
