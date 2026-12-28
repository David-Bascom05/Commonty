import CoreProofs.Rate
open Aeneas Aeneas.Std Result

/-!
How long a deleted backup has waited (core/storage/core/src/waiting.rs), counted by one
device's looks. `waiting.over_thirty_days`: when the rule lets go, at least 30 days have truly
passed since the first look, whatever that device's clock says, as long as it was put right at
most once on the way (A7 of docs/design/files-safety.md). `waiting.waited_le` is the general
form: every further time it is set costs at most one step of three days.
-/

namespace StorageCore

@[step] theorem waiting.KEPT_spec : waiting.KEPT ⦃ n => n.val = 2592000 ⦄ := by
  unfold waiting.KEPT history.DAY
  step*

@[step] theorem waiting.STEP_spec : waiting.STEP ⦃ n => n.val = 259200 ⦄ := by
  unfold waiting.STEP history.DAY
  step*

@[step] theorem waiting.first_look_spec (now : U64) :
    waiting.first_look now ⦃ w => w.waited.val = 0 ∧ w.last = now ⦄ := by
  unfold waiting.first_look
  step*

theorem sat_add_val (x y : U64) :
    (core.num.U64.saturating_add x y).val = min U64.max (x.val + y.val) := by
  simp only [core.num.U64.saturating_add, UScalar.saturating_add, UScalar.val]
  simp [U64.max, U64.numBits]

/-- A look adds what the clock says has passed, at most three days, and never goes back. -/
@[step] theorem waiting.look_spec (w : waiting.Watch) (now : U64) :
    waiting.look w now ⦃ r =>
      r.waited.val ≤ w.waited.val + min (now.val - w.last.val) 259200 ∧
      w.waited.val ≤ r.waited.val ∧ r.last = now ⦄ := by
  unfold waiting.look
  simp only [lift, Aeneas.Std.bind_ok]
  split
  · step as ⟨ p, hp ⟩
    step as ⟨ s, hs ⟩
    split <;> simp only [Aeneas.Std.bind_ok, WP.spec_ok] <;>
      refine ⟨?_, ?_, trivial⟩ <;> rw [sat_add_val] <;> scalar_tac
  · step as ⟨ s, hs ⟩
    split <;> simp only [Aeneas.Std.bind_ok, WP.spec_ok] <;>
      refine ⟨?_, ?_, trivial⟩ <;> rw [sat_add_val] <;> scalar_tac

@[step] theorem waiting.over_spec (w : waiting.Watch) :
    waiting.over w ⦃ b => b = true ↔ 2851200 ≤ w.waited.val ⦄ := by
  unfold waiting.over
  step*

/-- Let go only when the watch is over and 30 days are past the date the deletion carries. -/
@[step] theorem waiting.goes_spec (w : waiting.Watch) (deleted now : U64) :
    waiting.goes w deleted now ⦃ b =>
      b = true ↔ 2851200 ≤ w.waited.val ∧ deleted.val + 2592000 ≤ now.val ⦄ := by
  unfold waiting.goes
  step as ⟨ b, h ⟩
  split
  · split
    · step as ⟨ i, hi ⟩
      step as ⟨ i1, h1 ⟩
      simp only [decide_eq_true_eq]
      have := h.mp ‹_›
      scalar_tac
    · simp only [WP.spec_ok, Bool.false_eq_true, false_iff]
      scalar_tac
  · simp only [WP.spec_ok, Bool.false_eq_true, false_iff]
    intro hc
    exact ‹¬ _› (h.mpr hc.1)

/-- A look: the true time, how far the clock is off then, and what it reads. -/
structure ClockLook where
  time : Nat
  off : Int
  clock : U64
  reads : (clock.val : Int) = time + off

/-- The looks one after the other, each kept for the next, as the store does. -/
def lookAll (w : waiting.Watch) : List ClockLook → Result waiting.Watch
  | [] => ok w
  | l :: ls => do
    let w' ← waiting.look w l.clock
    lookAll w' ls

/-- How often the clock was set between the looks. -/
def timesSet : ClockLook → List ClockLook → Nat
  | _, [] => 0
  | a, b :: ls => (if a.off = b.off then 0 else 1) + timesSet b ls

def lastTime : ClockLook → List ClockLook → Nat
  | a, [] => a.time
  | _, b :: ls => lastTime b ls

/-- True time does not run back. -/
def InOrder : ClockLook → List ClockLook → Prop
  | _, [] => True
  | a, b :: ls => a.time ≤ b.time ∧ InOrder b ls

theorem le_lastTime : ∀ (a : ClockLook) (ls : List ClockLook), InOrder a ls → a.time ≤ lastTime a ls
  | _, [], _ => le_refl _
  | _, b :: ls, h => le_trans h.1 (le_lastTime b ls h.2)

/-- What is counted is never more than the time that truly passed, and three days for each time
the clock was set. -/
theorem waiting.waited_le : ∀ (ls : List ClockLook) (a : ClockLook) (w : waiting.Watch),
    w.last = a.clock → InOrder a ls →
    lookAll w ls ⦃ r => r.waited.val ≤
      w.waited.val + (lastTime a ls - a.time) + 259200 * timesSet a ls ⦄
  | [], a, w, _, _ => by simp [lookAll, WP.spec_ok, lastTime, timesSet]
  | b :: ls, a, w, hw, ho => by
    unfold lookAll
    step as ⟨ w', h1, _, h3 ⟩
    apply WP.spec_mono (waiting.waited_le ls b w' h3 ho.2)
    intro r hr
    have hl := le_lastTime b ls ho.2
    have hab := ho.1
    have ha := a.reads
    have hb := b.reads
    rw [hw] at h1
    simp only [lastTime, timesSet]
    split
    · rename_i he
      rw [he] at ha
      omega
    · omega

/-- The promise: let go after the looks `ls`, the first look at `a`, the clock set at most once
between them, then 30 days have truly passed. -/
theorem waiting.over_thirty_days (a : ClockLook) (ls : List ClockLook) (ho : InOrder a ls)
    (once : timesSet a ls ≤ 1) :
    (do let w ← waiting.first_look a.clock
        let r ← lookAll w ls
        waiting.over r) ⦃ b => b = true → a.time + 2592000 ≤ lastTime a ls ⦄ := by
  step as ⟨ w, h0, hl ⟩
  apply WP.spec_bind (waiting.waited_le ls a w hl ho)
  intro r hr
  step as ⟨ b, hb, h ⟩
  have := hb.mp h
  have := le_lastTime a ls ho
  omega

/-- The same for the rule the store asks, `goes`, which adds the date the deletion carries. -/
theorem waiting.goes_thirty_days (a : ClockLook) (ls : List ClockLook) (ho : InOrder a ls)
    (once : timesSet a ls ≤ 1) (deleted now : U64) :
    (do let w ← waiting.first_look a.clock
        let r ← lookAll w ls
        waiting.goes r deleted now) ⦃ b => b = true →
          a.time + 2592000 ≤ lastTime a ls ∧ deleted.val + 2592000 ≤ now.val ⦄ := by
  step as ⟨ w, h0, hl ⟩
  apply WP.spec_bind (waiting.waited_le ls a w hl ho)
  intro r hr
  step as ⟨ b, h ⟩
  have := h.mp ‹b = true›
  have := le_lastTime a ls ho
  omega

end StorageCore
