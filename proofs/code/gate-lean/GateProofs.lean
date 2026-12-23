import Gate.Funs
open Aeneas Aeneas.Std Result
set_option linter.unusedVariables false
set_option linter.deprecated false

/-!
Core is safe from its apps (docs/design/layers-proof.md).

`decide` is the Rust of core/gate, translated by Charon and Aeneas. Around it
stands a model of what an app can cause: one map of names for core and every
app alike, so that nothing keeps an app from core's names but the gate. An app
is an adversary: any function from all it was answered to its next call.
-/
namespace GateCore

abbrev Name := List U8

deriving instance DecidableEq for Ask

/-! ## The gate, for every input: it answers, and what a yes means -/

def Inside (folder nm : Name) : Prop := folder ≠ [] ∧ folder <+: nm

theorem inside_loop_spec (folder nm : Slice U8) (i : Usize)
    (hfp : folder.length ≤ nm.length) (hi : i.val ≤ folder.length)
    (hpre : folder.val.take i.val = nm.val.take i.val) :
    inside_loop folder nm i ⦃ b => b = true ↔ folder.val <+: nm.val ⦄ := by
  unfold inside_loop
  simp only []
  split
  · have hi' : i.val < folder.val.length := by scalar_tac
    have hip : i.val < nm.val.length := by scalar_tac
    step as ⟨ x, hx ⟩
    step as ⟨ y, hy ⟩
    split
    · rename_i hxy
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
      intro h
      have e1 := h.getElem hi'
      simp at hxy; exact hxy (by rw [hx, hy, e1])
    · rename_i hxy
      have hxy' : x = y := UScalar.eq_of_val_eq (by simpa using hxy)
      have hpre' : folder.val.take (i.val + 1) = nm.val.take (i.val + 1) := by
        rw [List.take_succ_eq_append_getElem hi', List.take_succ_eq_append_getElem hip, hpre, ← hx, ← hy, hxy']
      step as ⟨ i4, hi4 ⟩
      step
      exact ‹_›
  · have hfl : i.val = folder.val.length := by scalar_tac
    rw [WP.spec_ok]; simp only [true_iff]
    rw [List.prefix_iff_eq_take, ← hfl, ← hpre, hfl, List.take_length]
termination_by folder.length - i.val
decreasing_by scalar_decr_tac

@[step]
theorem inside_spec (folder nm : Slice U8) :
    inside folder nm ⦃ b => b = true ↔ Inside folder.val nm.val ⦄ := by
  unfold inside Inside
  step as ⟨ e, he ⟩
  split
  · rename_i h
    rw [WP.spec_ok]
    have : folder.val = [] := by rw [h] at he; simpa using he
    simp [this]
  · rename_i h
    have hne : folder.val ≠ [] := by
      intro h0; apply h; rw [he]; simp [h0]
    split
    · rename_i hlen
      rw [WP.spec_ok]
      simp only [Bool.false_eq_true, false_iff, not_and]
      intro _ hp
      have := hp.length_le
      scalar_tac
    · have := inside_loop_spec folder nm 0#usize (by scalar_tac) (by scalar_tac) (by simp)
      apply WP.spec_mono this
      intro b hb; rw [hb]; simp [hne]

/-- What a yes means -/
def Yes (now made : U64) (folder : Slice U8) (left : Left) (ask : Ask) (nm : Slice U8) (size : U64) (l : Left) : Prop :=
  (now.val ≠ 0 ∧ made = now) ∧ Inside folder.val nm.val ∧ left.calls.val = l.calls.val + 1 ∧
    left.bytes.val = l.bytes.val + (if ask = Ask.Write then size.val else 0)

/-- When it has to say yes -/
def Should (now made : U64) (folder : Slice U8) (left : Left) (ask : Ask) (nm : Slice U8) (size : U64) : Prop :=
  (now.val ≠ 0 ∧ made = now) ∧ Inside folder.val nm.val ∧ 0 < left.calls.val ∧
    (ask = Ask.Write → size.val ≤ left.bytes.val)

/-- The gate always answers (no panic, no overflow, no endless loop): a yes
    only as `Yes` says, and a no only when there is a reason for it -/
theorem decide_spec (now made : U64) (folder : Slice U8) (left : Left) (ask : Ask) (nm : Slice U8) (size : U64) :
    decide now made folder left ask nm size ⦃ r => match r with
      | .Go l => Yes now made folder left ask nm size l
      | .No _ => ¬ Should now made folder left ask nm size ⦄ := by
  unfold decide
  split
  · rename_i h0
    rw [WP.spec_ok]; intro h; exact h.1.1 (by simp [h0])
  · rename_i h0
    have hn : now.val ≠ 0 := fun h => h0 (UScalar.eq_of_val_eq (by scalar_tac))
    split
    · rename_i hm
      rw [WP.spec_ok]; intro h; simp [h.1.2] at hm
    · rename_i hm
      have hm' : made = now := UScalar.eq_of_val_eq (by simpa using hm)
      step as ⟨ b, hb ⟩
      split
      · rename_i hbt
        have hin := hb.mp hbt
        split
        · rename_i hc
          rw [WP.spec_ok]; intro h; have := h.2.2.1; simp [hc] at this
        · rename_i hc
          have hpos : 0 < left.calls.val := by
            rcases Nat.eq_zero_or_pos left.calls.val with h | h
            · exact absurd (UScalar.eq_of_val_eq (by simpa using h)) hc
            · exact h
          cases ask <;> (try simp only [])
          case Write =>
            split
            · rw [WP.spec_ok]; intro h; have := h.2.2.2 rfl; scalar_tac
            · step as ⟨ b1, hb1 ⟩
              step as ⟨ i, hi ⟩
              refine ⟨⟨hn, hm'⟩, hin, ?_, ?_⟩ <;> (try simp) <;> scalar_tac
          all_goals
            step as ⟨ i, hi ⟩
            refine ⟨⟨hn, hm'⟩, hin, ?_, ?_⟩ <;> (try simp) <;> scalar_tac
      · rename_i hbf
        rw [WP.spec_ok]; intro h; exact hbf (hb.mpr h.2.1)

end GateCore

/-! ## The world, and what an app can cause in it -/

namespace GateCore

variable {App : Type} {Core : Type}

/-- Everything: core's own state (keys, the account, the log: anything), one
    map of stored names for core and all apps alike, the sitting (the number
    of this unlock, 0 while locked), and what each app has left -/
structure World (App Core : Type) where
  core : Core
  files : Name → Option Name
  sitting : U64
  left : App → Left

/-- A call: anything an app can say, made in any sitting, an old one too (a job
    left over from before a lock). The size is the data's, measured by core -/
structure Call where
  made : U64
  ask : Ask
  nm : Slice U8
  data : Name
  size : U64
  measured : size.val = data.length

inductive Reply where
  | no (w : Option Why)
  | data (d : Option Name)
  | names (f : Name → Prop)
  | done

abbrev Gate := U64 → U64 → Slice U8 → Left → Ask → Slice U8 → U64 → Result Answer

/-- Core does what the gate said yes to, on that name; nothing on a no -/
noncomputable def step [DecidableEq App] (d : Gate) (folder : App → Slice U8) (w : World App Core) (a : App) (c : Call) : World App Core × Reply :=
  match (d w.sitting c.made (folder a) (w.left a) c.ask c.nm c.size).match with
  | .ok (.Go l) =>
    let w' := { w with left := Function.update w.left a l }
    match c.ask with
    | .Read => (w', .data (w.files c.nm.val))
    | .List => (w', .names fun n => c.nm.val <+: n ∧ (w.files n).isSome)
    | .Write => ({ w' with files := Function.update w.files c.nm.val (some c.data) }, .done)
    | .Remove => ({ w' with files := Function.update w.files c.nm.val none }, .done)
  | .ok (.No y) => (w, .no (some y))
  | _ => (w, .no none)

/-- The same as far as core goes: its state, the lock, every name of no app -/
def SameCore (folder : App → Slice U8) (w w' : World App Core) : Prop :=
  w.core = w'.core ∧ w.sitting = w'.sitting ∧ ∀ n, (∀ a, ¬ Inside (folder a).val n) → w.files n = w'.files n

/-- The same as far as app `a` may see -/
def SameFor (folder : App → Slice U8) (a : App) {C C' : Type} (w : World App C) (w' : World App C') : Prop :=
  w.sitting = w'.sitting ∧ w.left a = w'.left a ∧ ∀ n, Inside (folder a).val n → w.files n = w'.files n

/-- What core does by itself between the apps' calls: any function of
    everything, a lock, an unlock, a sync that brings an app's names from
    another device, an allowance given anew. `alone`: what it does to its own
    state, the lock and its names does not hang on an app's names or
    allowance. `apiece`: what it does to one app's names and allowance hangs
    on nothing of another app's -/
structure Own (folder : App → Slice U8) (Core : Type) where
  act : World App Core → World App Core
  alone : ∀ w w', SameCore folder w w' → SameCore folder (act w) (act w')
  apiece : ∀ w w' a, SameCore folder w w' → SameFor folder a w w' → SameFor folder a (act w) (act w')

inductive Ev (folder : App → Slice U8) (Core : Type) where
  | app (a : App)
  | own (o : Own folder Core)

/-- An app: any function from all it was answered so far to its next call -/
abbrev Mind := List Reply → Call

/-- A run: any order of apps' and core's turns. An app that stops has no more -/
noncomputable def run [DecidableEq App] (d : Gate) (folder : App → Slice U8) (mind : App → Mind) :
    List (Ev folder Core) → World App Core × (App → List Reply) → World App Core × (App → List Reply)
  | [], s => s
  | .own o :: es, (w, h) => run d folder mind es (o.act w, h)
  | .app a :: es, (w, h) =>
    let r := step d folder w a (mind a (h a))
    run d folder mind es (r.1, Function.update h a (h a ++ [r.2]))

/-- No two apps' folders hold a name in common -/
def Apart (folder : App → Slice U8) : Prop :=
  ∀ a b, a ≠ b → ∀ n, Inside (folder a).val n → ¬ Inside (folder b).val n

/-! ## (a) Integrity -/

/-- What one call can change: the caller's own names and allowance. Core's
    state, the lock, and every other name and allowance are as they were -/
def Integrity (d : Gate) : Prop :=
  ∀ (App Core : Type) (_ : DecidableEq App) (folder : App → Slice U8) (w : World App Core) (a : App) (c : Call),
    let w' := (step d folder w a c).1
    w'.core = w.core ∧ w'.sitting = w.sitting ∧
    (∀ n, ¬ Inside (folder a).val n → w'.files n = w.files n) ∧
    (∀ b, b ≠ a → w'.left b = w.left b)

theorem of_match {α} {r : Result α} {a : α} (h : r.match = .ok a) : r = ok a := by
  revert h
  refine Result.cases (motive := fun r => r.match = .ok a → r = ok a) r ?_ ?_ ?_
  · intro b h; simp at h; rw [h]
  · intro i k h; simp at h
  · intro h; simp at h

theorem go_yes {u m f l k n s l'} (h : decide u m f l k n s = ok (.Go l')) : Yes u m f l k n s l' := by
  have := decide_spec u m f l k n s
  rw [h] at this; simpa [WP.spec_ok] using this

theorem integrity : Integrity decide := by
  intro App Core _ folder w a c
  simp only [step]
  split
  · rename_i l h
    have hin := (go_yes (of_match h)).2.1
    have ne : ∀ n, ¬ Inside (folder a).val n → n ≠ c.nm.val := fun n hn e => hn (e ▸ hin)
    split <;> refine ⟨rfl, rfl, ?_, ?_⟩
    all_goals first
      | (intro b hb; exact Function.update_of_ne hb _ _)
      | (intro n hn; first | rfl | exact Function.update_of_ne (ne n hn) _ _)
  · exact ⟨rfl, rfl, fun _ _ => rfl, fun _ _ => rfl⟩
  · exact ⟨rfl, rfl, fun _ _ => rfl, fun _ _ => rfl⟩

/-- Core cannot tell that there are apps: whatever they do, in any order and
    number, its state, its names and the lock are what they are with no app at
    all. So it does all its own work, and every promise about them holds -/
theorem core_unmoved [DecidableEq App] (folder : App → Slice U8) (mind : App → Mind) (es : List (Ev folder Core)) :
    ∀ (w w' : World App Core) (h h' : App → List Reply), SameCore folder w w' →
      SameCore folder (run decide folder mind es (w, h)).1
        (run decide folder mind (es.filter fun e => match e with | .own _ => true | .app _ => false) (w', h')).1 := by
  induction es with
  | nil => intro w w' h h' hs; exact hs
  | cons e es ih =>
    intro w w' h h' hs
    cases e with
    | own o => exact ih _ _ _ _ (o.alone w w' hs)
    | app a =>
      simp only [run, List.filter]
      apply ih
      have hi := integrity App Core inferInstance folder w a (mind a (h a))
      exact ⟨hi.1.trans hs.1, hi.2.1.trans hs.2.1, fun n hn => (hi.2.2.1 n (hn a)).trans (hs.2.2 n hn)⟩

/-- (d) Any promise about core's state, the lock and core's names that core's
    own work keeps is kept with any apps beside it -/
theorem promises_kept [DecidableEq App] (folder : App → Slice U8) (mind : App → Mind) (P : World App Core → Prop)
    (hP : ∀ w w', SameCore folder w w' → P w → P w') (es : List (Ev folder Core)) (w : World App Core) (h h' : App → List Reply)
    (alone : P (run decide folder mind (es.filter fun e => match e with | .own _ => true | .app _ => false) (w, h')).1) :
    P (run decide folder mind es (w, h)).1 := by
  have := core_unmoved folder mind es w w h h' ⟨rfl, rfl, fun _ _ => rfl⟩
  exact hP _ _ ⟨this.1.symm, this.2.1.symm, fun n hn => (this.2.2 n hn).symm⟩ alone

/-! ## (b) Confidentiality -/

/-- One call's answer, and all the caller may see after it, are the same in
    any two worlds that look the same to it: whatever core's state (the keys),
    core's names and the other apps' are -/
def Confidential (d : Gate) : Prop :=
  ∀ (App C C' : Type) (_ : DecidableEq App) (folder : App → Slice U8) (a : App) (c : Call) (w : World App C) (w' : World App C'),
    SameFor folder a w w' →
      (step d folder w a c).2 = (step d folder w' a c).2 ∧ SameFor folder a (step d folder w a c).1 (step d folder w' a c).1

theorem inside_below {f n m : Name} (h : Inside f n) (hp : n <+: m) : Inside f m := ⟨h.1, h.2.trans hp⟩

theorem confidential : Confidential decide := by
  intro App C C' _ folder a c w w' ⟨hu, hl, hf⟩
  simp only [step, hu, hl]
  split
  · rename_i l h
    have hin := (go_yes (of_match h)).2.1
    split
    · exact ⟨congrArg Reply.data (hf _ hin), rfl, by simp, hf⟩
    · refine ⟨congrArg Reply.names (funext fun n => propext ?_), rfl, by simp, hf⟩
      constructor <;> rintro ⟨hp, hs⟩ <;> refine ⟨hp, ?_⟩
      · rw [← hf n (inside_below hin hp)]; exact hs
      · rw [hf n (inside_below hin hp)]; exact hs
    all_goals
      refine ⟨rfl, rfl, by simp, fun n hn => ?_⟩
      by_cases e : n = c.nm.val
      · subst e; simp
      · show Function.update w.files _ _ n = Function.update w'.files _ _ n
        rw [Function.update_of_ne e, Function.update_of_ne e]; exact hf n hn
  · exact ⟨rfl, hu, hl, hf⟩
  · exact ⟨rfl, hu, hl, hf⟩

/-- Over a whole run: what an app is answered is the same whatever the other
    apps do and hold, down to their not being there at all -/
theorem others_unseen [DecidableEq App] (folder : App → Slice U8) (ha : Apart folder) (a : App)
    (mind mind' : App → Mind) (hm : mind a = mind' a) (es : List (Ev folder Core)) :
    ∀ (w w' : World App Core) (h h' : App → List Reply), SameCore folder w w' → SameFor folder a w w' → h a = h' a →
      (run decide folder mind es (w, h)).2 a =
        (run decide folder mind' (es.filter fun e => match e with | .own _ => true | .app b => b = a) (w', h')).2 a := by
  induction es with
  | nil => intro w w' h h' _ _ hh; exact hh
  | cons e es ih =>
    intro w w' h h' hc hf hh
    cases e with
    | own o =>
      exact ih _ _ _ _ (o.alone w w' hc) (o.apiece w w' a hc hf) hh
    | app b =>
      have hi := integrity App Core inferInstance folder w b (mind b (h b))
      by_cases hb : b = a
      · subst hb
        simp only [run, List.filter, decide_true, hm, hh]
        have hs := confidential App Core Core inferInstance folder b (mind' b (h' b)) w w' hf
        have hi' := integrity App Core inferInstance folder w' b (mind' b (h' b))
        rw [hm, hh] at hi
        refine ih _ _ _ _ ?_ hs.2 (by simp [hs.1])
        exact ⟨(hi.1.trans hc.1).trans hi'.1.symm, (hi.2.1.trans hc.2.1).trans hi'.2.1.symm,
          fun n hn => ((hi.2.2.1 n (hn b)).trans (hc.2.2 n hn)).trans (hi'.2.2.1 n (hn b)).symm⟩
      · simp only [run, List.filter, hb, decide_false]
        refine ih _ _ _ _ ?_ ?_ (by simp [Function.update, Ne.symm hb, hh])
        · exact ⟨hi.1.trans hc.1, hi.2.1.trans hc.2.1, fun n hn => (hi.2.2.1 n (hn b)).trans (hc.2.2 n hn)⟩
        · exact ⟨hi.2.1.trans hf.1, (hi.2.2.2 a (Ne.symm hb)).trans hf.2.1,
            fun n hn => (hi.2.2.1 n (ha a b (Ne.symm hb) n hn)).trans (hf.2.2 n hn)⟩

/-! ## (c) What an app can spend -/

/-- Every yes is paid for: a call from the app's calls, a written byte from
    its bytes. So no app gets more than it was given, however often it asks -/
def Paid (d : Gate) : Prop :=
  ∀ u m f l k n s l', d u m f l k n s = ok (.Go l') →
    l.calls.val = l'.calls.val + 1 ∧ l.bytes.val = l'.bytes.val + (if k = Ask.Write then s.val else 0)

theorem paid : Paid decide := fun _ _ _ _ _ _ _ _ h => (go_yes h).2.2

/-- (d) Locked means locked: while locked, and for a call made in any sitting
    but this one, nothing changes and the answer is only no. So a job left
    over from before a lock does nothing after it, also once unlocked again -/
def Locked (d : Gate) : Prop :=
  ∀ (App Core : Type) (_ : DecidableEq App) (folder : App → Slice U8) (w : World App Core) (a : App) (c : Call),
    w.sitting.val = 0 ∨ c.made ≠ w.sitting → (step d folder w a c).1 = w ∧ ∃ y, (step d folder w a c).2 = .no y

theorem locked : Locked decide := by
  intro App Core _ folder w a c hl
  simp only [step]
  split
  · rename_i h; have := (go_yes (of_match h)).1
    rcases hl with hl | hl
    · exact absurd hl this.1
    · exact absurd this.2 hl
  · exact ⟨rfl, _, rfl⟩
  · exact ⟨rfl, _, rfl⟩

/-! ## The statements have teeth: with one check taken out, each is false -/

def noNames : Gate := fun u m _ l k n s => decide u m n l k n s
def noLock : Gate := fun _ _ f l k n s => decide 1#u64 1#u64 f l k n s
def noSitting : Gate := fun u _ f l k n s => decide u u f l k n s
def noCalls : Gate := fun u m f l k n s => decide u m f { l with calls := 1#u64 } k n s
def noRoom : Gate := fun u m f l k n _ => decide u m f l k n 0#u64

/-- The gate says yes to all it should: the theorems are not true of it for
    want of a yes -/
theorem yes_given (f n : Slice U8) (l : Left) (k : Ask) (s : U64) (hi : Inside f.val n.val) (hc : 0 < l.calls.val)
    (hb : s.val ≤ l.bytes.val) : ∃ l', decide 1#u64 1#u64 f l k n s = ok (.Go l') := by
  have h := decide_spec 1#u64 1#u64 f l k n s
  revert h
  refine Result.cases (motive := fun r => (r ⦃ r => match r with
      | .Go l' => Yes 1#u64 1#u64 f l k n s l'
      | .No _ => ¬ Should 1#u64 1#u64 f l k n s ⦄) →
      ∃ l', r = ok (.Go l')) (decide 1#u64 1#u64 f l k n s) ?_ ?_ ?_
  · intro a h
    rw [WP.spec_ok] at h
    cases a with
    | Go l' => exact ⟨l', rfl⟩
    | No y => exact absurd ⟨⟨by simp, rfl⟩, hi, hc, fun _ => hb⟩ h
  · intro i k h; simp at h
  · intro h; simp at h

def one (b : U8) : Slice U8 := Slice.from [b] (by scalar_tac)
@[simp] theorem one_val (b : U8) : (one b).val = [b] := by simp [one]
theorem one_in (b : U8) : Inside (one b).val (one b).val := by simp [Inside]
def some1 : Left := { calls := 1#u64, bytes := 1#u64 }
def world (sitting : U64) : World Unit Unit := { core := (), files := fun _ => some [], sitting, left := fun _ => some1 }
def call (made : U64) (ask : Ask) (b : U8) : Call := { made, ask, nm := one b, data := [], size := 0#u64, measured := rfl }

theorem names_needed : ¬ Integrity noNames := by
  intro h
  -- an app whose folder is 1 removes the name 2
  have hs := (h Unit Unit inferInstance (fun _ => one 1#u8) (world 1#u64) () (call 1#u64 .Remove 2#u8)).2.2.1 [2#u8] (by simp [Inside])
  obtain ⟨l, hl⟩ := yes_given (one 2#u8) (one 2#u8) some1 .Remove 0#u64 (one_in _) (by simp [some1]) (by simp)
  simp [step, noNames, world, call, hl] at hs

theorem lock_needed : ¬ Locked noLock := by
  intro h
  obtain ⟨_, y, hy⟩ := h Unit Unit inferInstance (fun _ => one 1#u8) (world 0#u64) () (call 0#u64 .Read 1#u8) (Or.inl (by simp [world]))
  obtain ⟨l, hl⟩ := yes_given (one 1#u8) (one 1#u8) some1 .Read 0#u64 (one_in _) (by simp [some1]) (by simp)
  simp [step, noLock, world, call, hl] at hy

/-- An old sitting's job reads after the unlock that followed the lock -/
theorem sitting_needed : ¬ Locked noSitting := by
  intro h
  obtain ⟨_, y, hy⟩ := h Unit Unit inferInstance (fun _ => one 1#u8) (world 1#u64) () (call 7#u64 .Read 1#u8) (Or.inr (by simp [world, call]))
  obtain ⟨l, hl⟩ := yes_given (one 1#u8) (one 1#u8) some1 .Read 0#u64 (one_in _) (by simp [some1]) (by simp)
  simp [step, noSitting, world, call, hl] at hy

theorem calls_needed : ¬ Paid noCalls := by
  intro h
  obtain ⟨l', hl⟩ := yes_given (one 1#u8) (one 1#u8) some1 .Read 0#u64 (one_in _) (by simp [some1]) (by simp)
  have := (h 1#u64 1#u64 (one 1#u8) { calls := 0#u64, bytes := 1#u64 } .Read (one 1#u8) 0#u64 l' (by simpa [noCalls, some1] using hl)).1
  simp at this

theorem room_needed : ¬ Paid noRoom := by
  intro h
  obtain ⟨l', hl⟩ := yes_given (one 1#u8) (one 1#u8) some1 .Write 0#u64 (one_in _) (by simp [some1]) (by simp)
  have := (h 1#u64 1#u64 (one 1#u8) some1 .Write (one 1#u8) 5#u64 l' (by simpa [noRoom] using hl)).2
  simp [some1] at this

end GateCore

#print axioms GateCore.decide_spec
#print axioms GateCore.integrity
#print axioms GateCore.core_unmoved
#print axioms GateCore.promises_kept
#print axioms GateCore.confidential
#print axioms GateCore.others_unseen
#print axioms GateCore.paid
#print axioms GateCore.locked
#print axioms GateCore.names_needed
#print axioms GateCore.lock_needed
#print axioms GateCore.sitting_needed
#print axioms GateCore.calls_needed
#print axioms GateCore.room_needed
