import Mathlib

/-!
Reading on the device (docs/design/storage.md, Reading on the device, rules 1 and 2).

The device's client, its sync, its uploader and the window's reads are concurrent actors.
Device states are values of a lattice `S` (the catalog: the index is a join-semilattice under
merge, `Storage.Index.merge`, and grows only), ordered by "holds at least as much".

The device holds:
* `client`: the client's state, at home or out on a sync (`away`);
* `view`: the read copy every read runs on;
* `written`: files saved into the inbox while the client was out, read back from memory;
* `confirmed`: the newest state a finished change left the device in (what a screen has been
  shown or told is saved).

Steps, in any interleaving:
* `leave`: the client goes out for a sync step, leaving a copy of itself as the view;
* `syncWork`: the sync changes the client while it is out (it only takes in: catalogs merge);
* `back`: the client comes back, takes the inbox in, and becomes the view;
* `change`: a change with the client home (a save, an upload step);
* `inboxWrite`: a save while the client is out goes into the inbox;
* `clear`: the inbox's files, once the view holds them, are no longer read back from memory.

A read returns `view ⊔ written`; taking it is one atomic step that no other actor's state can
disable (the code: `Views::take`, one short lock never held across a wait).

* `inv_step`, `inv_reach`: the invariant `confirmed ≤ view ⊔ written ∧ view ≤ client` holds.
* `read_not_older`: a read is never older than the last confirmed state (no rollback).
* `read_mono`: reads only move forward, step by step and along any run.
* `refresh_converges`: after one whole sync with the boxes' signed state `B`, every read from
  then on holds `B`.
* `read_finishes`, `read_progress`: the reader finishes within `T + 1` of its own steps (`T`:
  the network deadline), whatever the device does; `never_stuck`: a reader's next step is
  always enabled.
* `old_read_starves`: the design before (a read waited for the client while it was away)
  never finishes against a sync that keeps the client.
-/

namespace Storage.LocalRead

set_option linter.unusedSectionVars false

variable {S : Type*} [Lattice S] [OrderBot S]

structure Dev (S : Type*) where
  client : S
  away : Bool
  view : S
  written : S
  confirmed : S

/-- What a read returns. -/
def read (d : Dev S) : S := d.view ⊔ d.written

inductive Step : Dev S → Dev S → Prop
  | leave (d : Dev S) : d.away = false →
      Step d { d with away := true, view := d.client }
  | syncWork (d : Dev S) (s : S) : d.away = true → d.client ≤ s →
      Step d { d with client := s }
  | back (d : Dev S) : d.away = true →
      Step d { d with away := false, client := d.client ⊔ d.written, view := d.client ⊔ d.written,
                      confirmed := d.client ⊔ d.written }
  | change (d : Dev S) (s : S) : d.away = false → d.client ≤ s →
      Step d { d with client := s, view := s, confirmed := d.confirmed ⊔ s }
  | inboxWrite (d : Dev S) (w : S) : d.away = true →
      Step d { d with written := d.written ⊔ w, confirmed := d.confirmed ⊔ w }
  | clear (d : Dev S) : d.written ≤ d.view →
      Step d { d with written := ⊥ }

def Inv (d : Dev S) : Prop := d.confirmed ≤ read d ∧ d.view ≤ d.client

theorem inv_start (s : S) : Inv { client := s, away := false, view := s, written := ⊥, confirmed := s } := by
  simp [Inv, read]

theorem inv_step {d d' : Dev S} (h : Inv d) (hs : Step d d') : Inv d' := by
  obtain ⟨hc, hv⟩ := h
  cases hs with
  | leave _ =>
    refine ⟨?_, le_rfl⟩
    simp only [read] at hc ⊢
    exact hc.trans (sup_le_sup_right hv _)
  | syncWork s _ hle => exact ⟨hc, hv.trans hle⟩
  | back _ =>
    refine ⟨?_, le_rfl⟩
    simp only [read]
    exact le_sup_left
  | change s _ hle =>
    refine ⟨?_, le_rfl⟩
    simp only [read] at hc ⊢
    refine sup_le ?_ le_sup_left
    exact hc.trans (sup_le_sup_right (hv.trans hle) _)
  | inboxWrite w _ =>
    refine ⟨?_, hv⟩
    simp only [read] at hc ⊢
    refine sup_le (hc.trans (sup_le_sup_left le_sup_left _)) ?_
    exact le_sup_of_le_right le_sup_right
  | clear hw =>
    refine ⟨?_, hv⟩
    simp only [read] at hc ⊢
    rw [sup_bot_eq]
    exact hc.trans (sup_le le_rfl hw)

/-- No rollback: a read is at least the last confirmed state. -/
theorem read_not_older {d : Dev S} (h : Inv d) : d.confirmed ≤ read d := h.1

/-- Reads only move forward, step by step. -/
theorem read_mono {d d' : Dev S} (h : Inv d) (hs : Step d d') : read d ≤ read d' := by
  obtain ⟨_, hv⟩ := h
  cases hs with
  | leave _ => exact sup_le_sup_right hv _
  | syncWork _ _ _ => exact le_rfl
  | back _ =>
    simp only [read]
    exact (sup_le_sup_right hv _).trans le_sup_left
  | change s _ hle => exact sup_le_sup_right (hv.trans hle) _
  | inboxWrite w _ => exact sup_le_sup_left le_sup_left _
  | clear hw =>
    simp only [read, sup_bot_eq]
    exact sup_le le_rfl hw

theorem inv_reach {d d' : Dev S} (h : Inv d) (hr : Relation.ReflTransGen Step d d') : Inv d' := by
  induction hr with
  | refl => exact h
  | tail _ hs ih => exact inv_step ih hs

/-- Reads only move forward along any run. -/
theorem read_mono_reach {d d' : Dev S} (h : Inv d) (hr : Relation.ReflTransGen Step d d') :
    read d ≤ read d' := by
  induction hr with
  | refl => exact le_rfl
  | tail hr' hs ih => exact ih.trans (read_mono (inv_reach h hr') hs)

/-- The device after one whole sync with the boxes' signed state `B`: the client went out,
took `B` in, and came back with the inbox taken in. -/
def synced (d : Dev S) (B : S) : Dev S :=
  { d with away := false, client := (d.client ⊔ B) ⊔ d.written,
           view := (d.client ⊔ B) ⊔ d.written, confirmed := (d.client ⊔ B) ⊔ d.written }

/-- One whole sync with the boxes' signed state `B`: every read from then on holds `B`, and
all it held before. -/
theorem refresh_converges (B : S) {d d' : Dev S} (h : Inv d) (home : d.away = false)
    (hr : Relation.ReflTransGen Step (synced d B) d') :
    B ≤ read d' ∧ read d ≤ read d' := by
  have s1 : Step d { d with away := true, view := d.client } := Step.leave d home
  have s2 : Step { d with away := true, view := d.client }
      { d with away := true, view := d.client, client := d.client ⊔ B } :=
    Step.syncWork _ _ rfl le_sup_left
  have s3 : Step { d with away := true, view := d.client, client := d.client ⊔ B } (synced d B) :=
    Step.back _ rfl
  have i1 := inv_step h s1
  have i2 := inv_step i1 s2
  have i3 := inv_step i2 s3
  have m := (read_mono h s1).trans ((read_mono i1 s2).trans (read_mono i2 s3))
  have hB : B ≤ read (synced d B) := by
    simp only [read, synced]
    exact le_sup_of_le_left (le_sup_of_le_left le_sup_right)
  exact ⟨hB.trans (read_mono_reach i3 hr), m.trans (read_mono_reach i3 hr)⟩

/-! ### Reads finish, whatever the sync does -/

/-- A reader: about to take the view, waiting on the network for `t` ticks, or done. -/
inductive RPc
  | start
  | fetching (t : ℕ)
  | done
deriving DecidableEq

/-- The reader's step now. Taking the view needs nothing of the device; a fetch ends when the
network answers or at the deadline `T`. The device's state is an argument it does not use: no
sync, upload or save can hold it back. -/
def rstep (T : ℕ) (_d : Dev S) (answered : Bool) : RPc → RPc
  | .start => .fetching 0
  | .fetching t => if answered || T ≤ t + 1 then .done else .fetching (t + 1)
  | .done => .done

/-- The reader's step before: taking the client waited while the sync had it. -/
def rstepOld (T : ℕ) (d : Dev S) (answered : Bool) : RPc → RPc
  | .start => if d.away then .start else .fetching 0
  | .fetching t => if answered || T ≤ t + 1 then .done else .fetching (t + 1)
  | .done => .done

/-- How many reader steps are left at most. -/
def left (T : ℕ) : RPc → ℕ
  | .start => T + 1
  | .fetching t => T - t
  | .done => 0

/-- Every reader step that is not the end brings the end nearer: nothing gets stuck. -/
theorem read_progress (T : ℕ) (d : Dev S) (a : Bool) (pc : RPc) (h : pc ≠ .done)
    (hf : ∀ t, pc = .fetching t → t < T) :
    left T (rstep T d a pc) < left T pc := by
  cases pc with
  | start => simp [rstep, left]
  | fetching t =>
    have := hf t rfl
    simp only [rstep]
    split_ifs with h' <;> simp [left] <;> omega
  | done => exact absurd rfl h

/-- A reader that is not done always has a step that changes it. -/
theorem never_stuck (T : ℕ) (d : Dev S) (a : Bool) (pc : RPc) (h : pc ≠ .done)
    (hf : ∀ t, pc = .fetching t → t < T) : rstep T d a pc ≠ pc := by
  intro he
  have := read_progress T d a pc h hf
  rw [he] at this
  exact lt_irrefl _ this

/-- The reader's run against any run of the device and any answers from the network. -/
def rrun (T : ℕ) (dev : ℕ → Dev S) (ans : ℕ → Bool) : ℕ → RPc
  | 0 => .start
  | n + 1 => rstep T (dev n) (ans n) (rrun T dev ans n)

theorem rrun_succ (T : ℕ) (dev : ℕ → Dev S) (ans : ℕ → Bool) (n : ℕ) :
    rrun T dev ans (n + 1) = rstep T (dev n) (ans n) (rrun T dev ans n) := rfl

theorem rrun_fetching (T : ℕ) (dev : ℕ → Dev S) (ans : ℕ → Bool) :
    ∀ n, n < T → rrun T dev ans (n + 1) = .done ∨ rrun T dev ans (n + 1) = .fetching n
  | 0, _ => Or.inr rfl
  | n + 1, hn => by
    rw [rrun_succ]
    rcases rrun_fetching T dev ans n (by omega) with h | h
    · left
      rw [h]
      rfl
    · rw [h]
      simp only [rstep]
      split_ifs <;> simp

/-- Reads finish: within `T + 1` reader steps the read is done, either with the answer or with
the deadline's error, whatever the device does meanwhile. -/
theorem read_finishes (T : ℕ) (hT : 1 ≤ T) (dev : ℕ → Dev S) (ans : ℕ → Bool) :
    rrun T dev ans (T + 1) = .done := by
  obtain ⟨m, rfl⟩ : ∃ m, T = m + 1 := ⟨T - 1, by omega⟩
  rw [rrun_succ]
  rcases rrun_fetching (m + 1) dev ans m (by omega) with h | h
  · rw [h]
    rfl
  · rw [h]
    simp [rstep]

/-- The design before: a sync that keeps the client keeps every read waiting, forever. -/
theorem old_read_starves (T : ℕ) (dev : ℕ → Dev S) (ans : ℕ → Bool) (away : ∀ n, (dev n).away = true) :
    ∀ n, Nat.rec (motive := fun _ => RPc) RPc.start (fun k pc => rstepOld T (dev k) (ans k) pc) n = .start
  | 0 => rfl
  | n + 1 => by
    show rstepOld T (dev n) (ans n) _ = _
    rw [old_read_starves T dev ans away n]
    simp [rstepOld, away n]

end Storage.LocalRead
