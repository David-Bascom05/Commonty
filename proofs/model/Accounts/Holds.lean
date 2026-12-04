import Accounts.Log

/-!
Name holds at sign-up (accounts.md, Signing in; `accounts-core`'s `hold.rs`): the person picks
a username first, and the Worker holds it for their invite while they set up their ways in.

The Worker's state is the names log, its holds and its clock. Holds are not in the log: a held
name is written into the log only by the claim that completes sign-up. Events are any holds,
any log messages and time passing, in any order (the adversary as in `Log`); the Worker's
clock never goes back, and it stamps log messages with times not before it.

* `held_never_taken`: while invite `i`'s hold on a name is live, no claim or rename of that name
  signed by any other key is taken in: the log does not change.
* `held_never_held_by_other`: nor can any other invite hold it then.
* `hold_stays`: a live hold stays until it ends, or its own invite holds another name or claims.
* `one_hold_each`: in every reachable state, at most one live hold per name and per invite.
* `hold_short`, `hold_ends`: every hold ends exactly `holdSecs` (30 minutes) after it was
  placed, and is not live after that.
* `hold_again_no_extension`: holding the same name again keeps the hold as it was.
* `holds_not_logged`: placing a hold never changes the log.
-/

set_option linter.unusedSectionVars false

namespace Accounts.Holds

open Accounts.Log

def holdSecs : ℕ := 30 * 60

structure Hold (Key : Type) where
  invite : Key
  name : List ℕ
  /-- the Worker's clock when it was placed (not in the Rust, which keeps only `until`) -/
  placed : ℕ
  ends : ℕ
  deriving DecidableEq

def live {Key : Type} (h : Hold Key) (t : ℕ) : Prop := t < h.ends

instance {Key : Type} (h : Hold Key) (t : ℕ) : Decidable (live h t) := by
  unfold live; infer_instance

structure W (Key : Type) where
  log : State Key
  holds : List (Hold Key)
  clock : ℕ

inductive Ev (Key : Type) where
  | hold (i : Key) (n : List ℕ) (t : ℕ)
  | msg (m : Msg Key)
  | tick (t : ℕ)

variable {Key : Type} [DecidableEq Key]

open Classical

/-- Another invite's live hold on `n`. -/
def OtherHold (hs : List (Hold Key)) (n : List ℕ) (i : Key) (t : ℕ) : Prop :=
  ∃ h ∈ hs, live h t ∧ h.name = n ∧ h.invite ≠ i

/-- `hold::check_hold`. -/
def HoldOK (w : W Key) (i : Key) (n : List ℕ) (t : ℕ) : Prop :=
  ValidName n ∧ (i = w.log.owner ∨ i ∈ w.log.invited) ∧ ¬ HasAccount w.log i ∧
    ¬ Held w.log n ∧ ¬ OtherHold w.holds n i t

/-- `hold::release`: the live holds of other invites. -/
def released (hs : List (Hold Key)) (i : Key) (t : ℕ) : List (Hold Key) :=
  hs.filter fun h => decide (live h t) && decide (h.invite ≠ i)

/-- `hold::place` after `check_hold`. -/
def placeHolds (hs : List (Hold Key)) (i : Key) (n : List ℕ) (t : ℕ) : List (Hold Key) :=
  match hs.find? (fun h => decide (h.invite = i) && decide (live h t)) with
  | some h => if h.name = n then released hs i t ++ [h]
      else released hs i t ++ [⟨i, n, t, t + holdSecs⟩]
  | none => released hs i t ++ [⟨i, n, t, t + holdSecs⟩]

/-- The message takes the name `n` into the log. -/
def Takes (m : Msg Key) (n : List ℕ) : Prop := m.action = .claim n ∨ m.action = .rename n

/-- The Worker's hold check on a claim or rename (`hold::may_claim`, through its signer). -/
def TakeOK (w : W Key) (m : Msg Key) : Prop := ∀ n, Takes m n → ¬ OtherHold w.holds n m.signer m.time

def IsClaim (m : Msg Key) : Prop := ∃ n, m.action = .claim n

noncomputable def step (w : W Key) : Ev Key → W Key
  | .hold i n t =>
      let c := max w.clock t
      if HoldOK w i n c then { w with holds := placeHolds w.holds i n c, clock := c }
      else { w with clock := c }
  | .msg m =>
      if w.clock ≤ m.time ∧ TakeOK w m ∧ Allowed w.log m then
        { log := effect w.log m,
          holds := if IsClaim m then released w.holds m.signer m.time else w.holds,
          clock := m.time }
      else { w with clock := max w.clock m.time }
  | .tick t => { w with clock := max w.clock t }

noncomputable def run (w : W Key) (es : List (Ev Key)) : W Key := es.foldl step w

def init (o : Key) : W Key := ⟨Log.init o, [], 0⟩

theorem step_clock_le (w : W Key) (e : Ev Key) : w.clock ≤ (step w e).clock := by
  cases e with
  | hold i n t => simp only [step]; split <;> simp
  | msg m => simp only [step]; split <;> simp_all
  | tick t => simp [step]

/-! ## The name a live hold covers is nobody else's -/

/-- While `h` is live, a claim or rename of its name signed by another key changes nothing in
the log. -/
theorem held_never_taken (w : W Key) (h : Hold Key) (hh : h ∈ w.holds) (m : Msg Key)
    (hl : live h m.time) (ht : Takes m h.name) (hs : m.signer ≠ h.invite) :
    (step w (.msg m)).log = w.log := by
  have : ¬ TakeOK w m := fun hk => hk h.name ht ⟨h, hh, hl, rfl, fun e => hs e.symm⟩
  simp only [step]; split
  · rename_i hc; exact absurd hc.2.1 this
  · rfl

/-- While `h` is live, no other invite holds its name: the holds do not change. -/
theorem held_never_held_by_other (w : W Key) (h : Hold Key) (hh : h ∈ w.holds) (j : Key)
    (t : ℕ) (hl : live h (max w.clock t)) (hj : j ≠ h.invite) :
    (step w (.hold j h.name t)).holds = w.holds := by
  simp only [step]; split
  · rename_i hc; exact absurd ⟨h, hh, hl, rfl, fun e => hj e.symm⟩ hc.2.2.2.2
  · rfl

theorem mem_released {hs : List (Hold Key)} {i : Key} {t : ℕ} {h : Hold Key} :
    h ∈ released hs i t ↔ h ∈ hs ∧ live h t ∧ h.invite ≠ i := by
  simp [released]

theorem released_sub (hs : List (Hold Key)) (i : Key) (t : ℕ) :
    (released hs i t).Sublist hs := List.filter_sublist

theorem mem_placeHolds {hs : List (Hold Key)} {i : Key} {n : List ℕ} {t : ℕ} {x : Hold Key}
    (hx : x ∈ placeHolds hs i n t) :
    x ∈ released hs i t ∨ x = ⟨i, n, t, t + holdSecs⟩ ∨
      (x ∈ hs ∧ x.invite = i ∧ live x t ∧ x.name = n) := by
  unfold placeHolds at hx
  split at hx
  · rename_i h hf
    have hm := List.mem_of_find?_eq_some hf
    have hp := List.find?_some hf
    simp only [Bool.and_eq_true, decide_eq_true_eq] at hp
    split at hx
    · rcases List.mem_append.1 hx with h1 | h1
      · exact Or.inl h1
      · simp at h1; subst h1; exact Or.inr (Or.inr ⟨hm, hp.1, hp.2, by assumption⟩)
    · rcases List.mem_append.1 hx with h1 | h1
      · exact Or.inl h1
      · simp at h1; exact Or.inr (Or.inl h1)
  · rcases List.mem_append.1 hx with h1 | h1
    · exact Or.inl h1
    · simp at h1; exact Or.inr (Or.inl h1)

/-- A live hold stays ends it ends, unless its own invite holds again or its claim is taken. -/
theorem hold_stays (w : W Key) (h : Hold Key) (hh : h ∈ w.holds) (e : Ev Key)
    (hl : live h (step w e).clock)
    (hn : ∀ n t, e ≠ .hold h.invite n t) (hm : ∀ m, e = .msg m → m.signer ≠ h.invite) :
    h ∈ (step w e).holds := by
  cases e with
  | hold j n t =>
      have hj : j ≠ h.invite := fun e => hn n t (by rw [e])
      simp only [step] at hl ⊢; split at hl <;> split
      · unfold placeHolds; split <;> (try split) <;>
          exact List.mem_append_left _ (mem_released.2 ⟨hh, by simpa using hl, fun e => hj e.symm⟩)
      · contradiction
      · contradiction
      · exact hh
  | msg m =>
      have hs := hm m rfl
      simp only [step] at hl ⊢; split at hl <;> split
      · rename_i hc _
        split
        · exact mem_released.2 ⟨hh, by simpa using hl, fun e => hs e.symm⟩
        · exact hh
      · contradiction
      · contradiction
      · exact hh
  | tick t => simp [step]; exact hh

/-! ## The invariant: holds end on time; one live hold per name and per invite -/

def Apart (c : ℕ) (a b : Hold Key) : Prop :=
  live a c → live b c → a.invite ≠ b.invite ∧ a.name ≠ b.name

def Inv (w : W Key) : Prop :=
  (∀ h ∈ w.holds, h.ends = h.placed + holdSecs ∧ h.placed ≤ w.clock) ∧
  w.holds.Pairwise (Apart w.clock)

theorem inv_init (o : Key) : Inv (init o : W Key) := by
  simp [Inv, init]

theorem apart_mono {c c' : ℕ} (hc : c ≤ c') {a b : Hold Key} (h : Apart c a b) : Apart c' a b :=
  fun ha hb => h (by unfold live at *; omega) (by unfold live at *; omega)

theorem inv_time {w : W Key} (hi : Inv w) {c : ℕ} (hc : w.clock ≤ c) :
    Inv { w with clock := c } :=
  ⟨fun h hh => ⟨(hi.1 h hh).1, le_trans (hi.1 h hh).2 hc⟩, hi.2.imp (apart_mono hc)⟩

theorem pairwise_released {hs : List (Hold Key)} {c : ℕ} (hp : hs.Pairwise (Apart c))
    (i : Key) (t : ℕ) : (released hs i t).Pairwise (Apart c) :=
  hp.sublist (released_sub hs i t)

theorem placeHolds_inv {w : W Key} (hi : Inv w) {i : Key} {n : List ℕ} {c : ℕ}
    (hc : w.clock ≤ c) (hok : HoldOK w i n c) :
    Inv { w with holds := placeHolds w.holds i n c, clock := c } := by
  have hi' := inv_time hi hc
  refine ⟨fun x hx => ?_, ?_⟩
  · rcases mem_placeHolds hx with h1 | h1 | h1
    · exact hi'.1 x (mem_released.1 h1).1
    · subst h1; exact ⟨rfl, le_refl _⟩
    · exact hi'.1 x h1.1
  · have hrel := pairwise_released hi'.2 i c
    have last : ∀ x, (x.invite = i ∧ x.name = n) → ∀ a ∈ released w.holds i c, Apart c a x := by
      intro x ⟨hxi, hxn⟩ a ha _ _
      obtain ⟨ham, hal, hai⟩ := mem_released.1 ha
      refine ⟨by rw [hxi]; exact hai, fun hn => hok.2.2.2.2 ⟨a, ham, hal, by rw [hn, hxn], hai⟩⟩
    unfold placeHolds; split
    · rename_i h hf
      have hp := List.find?_some hf
      simp only [Bool.and_eq_true, decide_eq_true_eq] at hp
      split
      · rename_i hn
        exact List.pairwise_append.2 ⟨hrel, List.pairwise_singleton _ _,
          fun a ha b hb => by simp at hb; subst hb; exact last b ⟨hp.1, hn⟩ a ha⟩
      · exact List.pairwise_append.2 ⟨hrel, List.pairwise_singleton _ _,
          fun a ha b hb => by simp at hb; subst hb; exact last _ ⟨rfl, rfl⟩ a ha⟩
    · exact List.pairwise_append.2 ⟨hrel, List.pairwise_singleton _ _,
        fun a ha b hb => by simp at hb; subst hb; exact last _ ⟨rfl, rfl⟩ a ha⟩

theorem step_inv {w : W Key} (hi : Inv w) (e : Ev Key) : Inv (step w e) := by
  cases e with
  | hold i n t =>
      simp only [step]; split
      · exact placeHolds_inv hi (le_max_left _ _) (by assumption)
      · exact inv_time hi (le_max_left _ _)
  | msg m =>
      simp only [step]; split
      · rename_i hc
        have hi' := inv_time hi hc.1
        split
        · exact ⟨fun x hx => hi'.1 x (mem_released.1 hx).1, pairwise_released hi'.2 _ _⟩
        · exact hi'
      · exact inv_time hi (le_max_left _ _)
  | tick t => exact inv_time hi (le_max_left _ _)

theorem run_inv {w : W Key} (hi : Inv w) (es : List (Ev Key)) : Inv (run w es) := by
  induction es generalizing w with
  | nil => exact hi
  | cons e es ih => exact ih (step_inv hi e)

theorem pairwise_mem {α : Type} {R : α → α → Prop} :
    ∀ {l : List α}, l.Pairwise R → ∀ {a b : α}, a ∈ l → b ∈ l → a ≠ b → R a b ∨ R b a
  | [], _, _, _, ha, _, _ => by simp at ha
  | x :: l, h, a, b, ha, hb, hab => by
      rw [List.pairwise_cons] at h
      rcases List.mem_cons.1 ha with h1 | h1 <;> rcases List.mem_cons.1 hb with h2 | h2
      · exact absurd (h1.trans h2.symm) hab
      · exact Or.inl (h1 ▸ h.1 b h2)
      · exact Or.inr (h2 ▸ h.1 a h1)
      · exact pairwise_mem h.2 h1 h2 hab

theorem apart_of_mem {c : ℕ} {l : List (Hold Key)} (hp : l.Pairwise (Apart c)) {a b : Hold Key}
    (ha : a ∈ l) (hb : b ∈ l) (hab : a ≠ b) (hla : live a c) (hlb : live b c) :
    a.invite ≠ b.invite ∧ a.name ≠ b.name := by
  rcases pairwise_mem hp ha hb hab with h | h
  · exact h hla hlb
  · obtain ⟨h1, h2⟩ := h hlb hla
    exact ⟨fun e => h1 e.symm, fun e => h2 e.symm⟩

/-- In every reachable state, two holds live at the Worker's clock are for different names and
different invites. -/
theorem one_hold_each (o : Key) (es : List (Ev Key)) :
    ∀ a ∈ (run (init o) es).holds, ∀ b ∈ (run (init o) es).holds,
      live a (run (init o) es).clock → live b (run (init o) es).clock → a ≠ b →
      a.invite ≠ b.invite ∧ a.name ≠ b.name := by
  intro a ha b hb hla hlb hab
  exact apart_of_mem (run_inv (inv_init o) es).2 ha hb hab hla hlb

/-- Every hold ends exactly 30 minutes after the Worker placed it, never after the Worker's
clock plus 30 minutes. -/
theorem hold_short (o : Key) (es : List (Ev Key)) :
    ∀ h ∈ (run (init o) es).holds,
      h.ends = h.placed + holdSecs ∧ h.ends ≤ (run (init o) es).clock + holdSecs := by
  intro h hh
  obtain ⟨h1, h2⟩ := (run_inv (inv_init o) es).1 h hh
  exact ⟨h1, by omega⟩

/-- A hold is not live 30 minutes after it was placed, nor ever after. -/
theorem hold_ends (o : Key) (es : List (Ev Key)) :
    ∀ h ∈ (run (init o) es).holds, ∀ t, h.placed + holdSecs ≤ t → ¬ live h t := by
  intro h hh t ht hl
  have := ((run_inv (inv_init o) es).1 h hh).1
  unfold live at hl; omega

/-- Holding the same name again keeps the hold as it was: the invite's live holds afterwards
are exactly the one it had. -/
theorem hold_again_no_extension {w : W Key} (hi : Inv w) (h : Hold Key) (hh : h ∈ w.holds)
    (t : ℕ) (hl : live h (max w.clock t)) :
    ∀ x ∈ (step w (.hold h.invite h.name t)).holds, x.invite = h.invite →
      live x (step w (.hold h.invite h.name t)).clock → x = h := by
  intro x hx hxi hxl
  have uniq : ∀ y ∈ w.holds, y.invite = h.invite → live y (max w.clock t) → y = h := by
    intro y hy hyi hyl
    by_contra hne
    exact (apart_of_mem (hi.2.imp (apart_mono (le_max_left _ _))) hy hh hne hyl hl).1 hyi
  simp only [step] at hx hxl; split at hx
  · rename_i hok; simp only [hok, ↓reduceIte] at hxl
    unfold placeHolds at hx; split at hx
    · rename_i y hf
      have hp := List.find?_some hf
      simp only [Bool.and_eq_true, decide_eq_true_eq] at hp
      have hyh := uniq y (List.mem_of_find?_eq_some hf) hp.1 hp.2
      subst hyh
      simp only [↓reduceIte] at hx
      rcases List.mem_append.1 hx with h1 | h1
      · exact absurd hxi (mem_released.1 h1).2.2
      · simpa using h1
    · rename_i hf
      have := List.find?_eq_none.1 hf h hh
      simp [hl] at this
  · rename_i hok; simp only [hok, ↓reduceIte] at hxl; exact uniq x hx hxi hxl

/-- Placing or refusing a hold never writes the log. -/
theorem holds_not_logged (w : W Key) (i : Key) (n : List ℕ) (t : ℕ) :
    (step w (.hold i n t)).log = w.log := by
  simp only [step]; split <;> rfl

end Accounts.Holds
