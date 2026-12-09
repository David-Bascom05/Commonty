import Std

/-! Rollout waves (docs/design/os.md, Updates in waves). The alerts Worker
lets the next wave start once enough of the one before is healthy on the
release (`waveAdvances` in workers/alerts/worker.js), and pauses the rollout
only on what a box was seen doing (`observedFailure`, `Fleet.observed`,
`Fleet.pause`). This models those decisions: what each box reported, the
signatures and storage behind it, and the day a wave runs are assumptions of
the adapter, not proved here. -/
namespace Fleet.Waves

/-- What the Worker reads of one box of a wave: it reported within the silence
limit, it is on or trying the release, and it has been healthy on it,
observed throughout, for a day. -/
structure Seen where
  reachable : Bool
  took : Bool
  settled : Bool

def weighed (b : Seen) : Bool := b.reachable && b.took

def counts (b : Seen) : Bool := weighed b && b.settled

/-- Nine in ten of those weighed settled, and the release proven: some box
settled, in this wave or one before (`proven`). -/
def advances (proven : Bool) (wave : List Seen) : Bool :=
  (proven || decide (1 ≤ (wave.filter counts).length)) &&
    decide (9 * (wave.filter weighed).length ≤ 10 * (wave.filter counts).length)

theorem unweighed_never_blocks (p : Bool) (l r : List Seen) (b : Seen) (h : weighed b = false) :
    advances p (l ++ b :: r) = advances p (l ++ r) := by
  have hc : counts b = false := by simp [counts, h]
  simp [advances, List.filter_append, h, hc]

/-- A box that is offline (never reported in the wave, or went silent) is
not weighed, wherever it is in the wave: it never holds the wave back. -/
theorem unreachable_never_blocks (p : Bool) (l r : List Seen) (b : Seen) (h : b.reachable = false) :
    advances p (l ++ b :: r) = advances p (l ++ r) :=
  unweighed_never_blocks p l r b (by simp [weighed, h])

/-- Nor does a box that has not taken the release. -/
theorem not_updated_never_blocks (p : Bool) (l r : List Seen) (b : Seen) (h : b.took = false) :
    advances p (l ++ b :: r) = advances p (l ++ r) :=
  unweighed_never_blocks p l r b (by simp [weighed, h])

/-- Any number of them: the decision is the same as on the weighed boxes alone. -/
theorem only_weighed_decide (p : Bool) (wave : List Seen) :
    advances p wave = advances p (wave.filter weighed) := by
  have hc : (wave.filter weighed).filter counts = wave.filter counts := by
    rw [List.filter_filter]
    apply List.filter_congr
    intro x _
    cases hx : counts x
    · simp
    · have hwx : weighed x = true := by
        simp only [counts, Bool.and_eq_true] at hx
        exact hx.1
      simp [hwx]
  have hw : (wave.filter weighed).filter weighed = wave.filter weighed := by
    rw [List.filter_filter]
    apply List.filter_congr
    intro x _
    simp
  simp only [advances, hc, hw]

/-- Elapsed time alone is never success: with nothing proven before, a wave
with no settled box does not advance, however many boxes it has. -/
theorem no_evidence_no_advance (wave : List Seen) (h : ∀ b ∈ wave, b.settled = false) :
    advances false wave = false := by
  have : wave.filter counts = [] := by
    rw [List.filter_eq_nil_iff]
    intro b hb
    simp [counts, h b hb]
  simp [advances, this]

/-- Once a wave before proved the release, a wave with no box weighed (all
offline, or none updated) holds nobody back. -/
theorem proven_unweighed_wave_advances (wave : List Seen) (h : ∀ b ∈ wave, weighed b = false) :
    advances true wave = true := by
  have hw : wave.filter weighed = [] := by
    rw [List.filter_eq_nil_iff]
    intro b hb
    simp [h b hb]
  simp [advances, hw]

/-- What a box's report shows of the release. -/
inductive Shown where
  | notTaken
  | onTrial
  | healthy
  /-- it fell back: the boot loader went back, or its trial failed -/
  | fellBack
  /-- on the release, booted, with a check newly failing -/
  | newlyWrong
  deriving DecidableEq

def Shown.failure : Shown → Bool
  | .fellBack => true
  | .newlyWrong => true
  | _ => false

inductive Event where
  | report (box : Nat) (shown : Shown)
  /-- the box's silence alarm: no report for the silence limit -/
  | silent (box : Nat)
  | question (box : Nat)
  /-- an admin's signed resume -/
  | resume
  deriving DecidableEq

def step (paused : Bool) : Event → Bool
  | .report _ shown => paused || shown.failure
  | .silent _ => paused
  | .question _ => paused
  | .resume => false

def run (paused : Bool) (events : List Event) : Bool := events.foldl step paused

/-- A rollout that was running is paused only if some box was seen to fall back
or come back with something newly wrong. -/
theorem pauses_only_on_failure (paused : Bool) (events : List Event)
    (h : run paused events = true) :
    paused = true ∨ ∃ box shown, Event.report box shown ∈ events ∧ shown.failure = true := by
  induction events generalizing paused with
  | nil => exact Or.inl h
  | cons e rest ih =>
    rcases ih (step paused e) h with hs | ⟨box, shown, mem, fail⟩
    · cases e with
      | report box shown =>
        cases hp : paused
        · right
          refine ⟨box, shown, List.mem_cons_self .., ?_⟩
          simpa [step, hp] using hs
        · exact Or.inl rfl
      | silent _ => exact Or.inl (by simpa [step] using hs)
      | question _ => exact Or.inl (by simpa [step] using hs)
      | resume => simp [step] at hs
    · exact Or.inr ⟨box, shown, List.mem_cons_of_mem _ mem, fail⟩

theorem never_paused_without_failure (events : List Event)
    (h : ∀ box shown, Event.report box shown ∈ events → shown.failure = false) :
    run false events = false := by
  cases hr : run false events
  · rfl
  · rcases pauses_only_on_failure false events hr with hp | ⟨box, shown, mem, fail⟩
    · cases hp
    · simp [h box shown mem] at fail

/-- Silence, and anything a box shows that is not a failure, leaves the
rollout as it was. -/
theorem silence_never_pauses (box : Nat) : step false (.silent box) = false := rfl

theorem failure_pauses (paused : Bool) (box : Nat) (shown : Shown) (h : shown.failure = true) :
    step paused (.report box shown) = true := by
  simp [step, h]

/-- Once paused, only a resume lets it go on. -/
theorem pause_holds (events : List Event) (h : Event.resume ∉ events) :
    run true events = true := by
  induction events with
  | nil => rfl
  | cons e rest ih =>
    have hr : Event.resume ∉ rest := fun m => h (List.mem_cons_of_mem _ m)
    have he : e ≠ .resume := fun eq => h (eq ▸ List.mem_cons_self ..)
    cases e with
    | resume => exact absurd rfl he
    | report _ _ => simpa [run, step] using ih hr
    | silent _ => simpa [run, step] using ih hr
    | question _ => simpa [run, step] using ih hr

/-- Whether a box may start (`Fleet.rollout`): never while paused; an urgent
release, a box enrolled after the rollout began (no wave) and the first wave
at once; another wave once it has started. -/
def may (paused urgent : Bool) (wave : Option Nat) (started : Nat → Bool) : Bool :=
  !paused && (urgent || match wave with
    | none => true
    | some 0 => true
    | some w => started w)

theorem new_box_goes (started : Nat → Bool) : may false false none started = true := rfl

theorem first_wave_goes (started : Nat → Bool) : may false false (some 0) started = true := rfl

theorem paused_holds_everyone (urgent : Bool) (wave : Option Nat) (started : Nat → Bool) :
    may true urgent wave started = false := rfl

end Fleet.Waves
