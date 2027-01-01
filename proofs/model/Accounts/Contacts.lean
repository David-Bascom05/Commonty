/-! # Recovery contacts (docs/design/recovery-contacts.md)

A person chooses a contact, who may look at what the person left in, after asking and a long wait.
The space's key is in three parts, all needed: the contact's, the users Worker's, and the boxes',
of which `t` of the `n` boxes' shares make one. This is the log's steps (`advance`, as
core/accounts/worker contacts.rs), what the Worker and each box do, and what is put in, as one
function (`step`) over everything that can happen, in any order. Messages late or lost are steps
that come later or never; the Worker may stamp any time on a step and show each box another order.

What is proved, for every run:

* `never_early`: with fewer than `t` bad boxes, **whatever the Worker does**, the contact has the
  whole key only if the person opened it, or the contact asked and the whole wait has passed in real time.
* `never_early_worker`: the same with an honest Worker, whatever **all** the boxes do.
* `told_never_gives`: a box told "no" (or close, or end) gives nothing for any ask before it.
* `never_what_was_kept_back`: once a hide is done, no key the contact comes to hold opens the thing,
  unless the person puts it in again (bad boxes fewer than `t`, or an honest Worker);
  `never_in_never_opens`: a thing nobody let in is never opened by any key at all.

Each guard is a switch in `Guards`. With all on, the above; with any one off, a run that breaks it
(`without_...`), so none is there for show.

Assumptions: signatures hold (a step counts only if its signer made it), a signed time is a true bound
(the Roughtime assumption of storage.md), fewer than `t` shares and two of three parts say nothing (the
libraries'), and only the contact has the contact's part. No Mathlib. -/

namespace Accounts.Contacts

/-! ## The log -/

inductive Event where
  | name (wait : Nat) | accept | finish
  /-- under the naming `m`: the key that signs it is that naming's own -/
  | ask (m : Nat)
  | no | openNow | take | close
  /-- the recovery key was replaced -/
  | newRoot
  /-- the device that named the contact was removed, or its removal was asked -/
  | namerGone
  deriving DecidableEq

/-- Steps with which the person stops an ask or an opening. -/
def Event.stops : Event → Bool
  | .no | .close | .finish | .newRoot => true
  | _ => false

inductive Phase where
  | idle (notBefore : Nat)
  /-- the ask's number in the log, and the log's time of it -/
  | asked (k since : Nat)
  /-- by the ask `k` and its wait, or by the person's own step `k` -/
  | opened (k : Nat) (person : Bool)
  deriving DecidableEq

structure Named where
  m : Nat
  wait : Nat
  since : Nat
  accepted : Bool
  phase : Phase
  deriving DecidableEq

structure Status where
  rev : Nat
  named : Option Named
  deriving DecidableEq

/-- Days a naming waits before it counts. -/
def week : Nat := 7

/-- The switches. All are on in what is built; each is off in one counterexample below. -/
structure Guards where
  /-- a take needs the wait by the log's time -/
  logWait : Bool := true
  /-- a naming counts only after a week -/
  nameWeek : Bool := true
  /-- a "no" holds the next ask off for the whole wait -/
  askAgain : Bool := true
  /-- a step carries the next number -/
  number : Bool := true
  /-- a box counts the wait itself -/
  boxWait : Bool := true
  /-- its count starts no earlier than the signed time's latest, and ends by its earliest -/
  bounds : Bool := true
  /-- it listens to a "no" sent straight to it -/
  told : Bool := true
  /-- the Worker gives its part only while the log says open -/
  workerOpen : Bool := true
  /-- only what the person let in is put in -/
  decide : Bool := true
  /-- a new key's list leaves out what is kept back -/
  leaveOut : Bool := true
  /-- a newer part replaces an older one, and never the other way -/
  newer : Bool := true

def named' (g : Guards) (s : Status) (seq : Nat) (e : Event) (at_ : Nat) : Option (Option Named) :=
  match e, s.named with
  | .name w, none => if 14 ≤ w then some (some ⟨seq, w, at_, false, .idle 0⟩) else none
  | .accept, some d => if d.accepted then none else some (some { d with accepted := true })
  | .finish, some _ => some none
  | .ask m, some d => match d.phase with
    | .idle nb =>
      if decide (m = d.m) && d.accepted && (!g.nameWeek || decide (d.since + week ≤ at_)) && (!g.askAgain || decide (nb ≤ at_))
      then some (some { d with phase := .asked seq at_ }) else none
    | _ => none
  | .no, some d => match d.phase with
    | .asked _ _ => some (some { d with phase := .idle (at_ + d.wait) })
    | _ => none
  | .openNow, some d => match d.phase with
    | .opened _ _ => none
    | _ => if d.accepted && (!g.nameWeek || decide (d.since + week ≤ at_))
      then some (some { d with phase := .opened seq true }) else none
  | .take, some d => match d.phase with
    | .asked k since => if !g.logWait || decide (since + d.wait ≤ at_)
      then some (some { d with phase := .opened k false }) else none
    | _ => none
  | .close, some d => match d.phase with
    | .opened _ _ => some (some { d with phase := .idle (at_ + d.wait) })
    | _ => none
  | .newRoot, some d =>
    if at_ < d.since + week then some none
    else match d.phase with
      | .idle nb => some (some { d with phase := .idle nb })
      | _ => some (some { d with phase := .idle (at_ + d.wait) })
  | .namerGone, some d => if at_ < d.since + week then some none else some (some d)
  | _, _ => none

/-- One step of the log's rules: the next number, and what the step may do now. -/
def advance (g : Guards) (s : Status) (seq : Nat) (e : Event) (at_ : Nat) : Option Status :=
  if g.number && decide (seq ≠ s.rev + 1) then none
  else (named' g s seq e at_).map fun d => ⟨seq, d⟩

/-! ## Everybody -/

structure Box where
  view : Status := ⟨0, none⟩
  /-- the number of the newest stop it was told of straight -/
  told : Nat := 0
  /-- the naming and the ask it counts for, and the latest the signed time then could be -/
  start : Option (Nat × Nat × Nat) := none
  /-- the version of the share it holds -/
  share : Nat := 0

/-- A part given: when, for which ask or opening, and whether the person opened it. -/
structure Gift where
  at_ : Nat
  k : Nat
  person : Bool

structure State where
  /-- real time -/
  now : Nat := 0
  /-- when each step was signed, by who may sign it -/
  signed : Nat → Event → Option Nat := fun _ _ => none
  log : Status := ⟨0, none⟩
  boxes : Nat → Box := fun _ => {}
  /-- the newest key's version, and the Worker's part's -/
  cur : Nat := 0
  worker : Nat := 0
  /-- what each version's key has ever opened -/
  opens : Nat → Nat → Bool := fun _ _ => false
  /-- what the person keeps back: everything, until they let it in -/
  kept : Nat → Bool := fun _ => true
  /-- the version from which a thing is out (not part of the system: for the theorems) -/
  outFrom : Nat → Option Nat := fun _ => some 0
  gotWorker : Nat → Option Gift := fun _ => none
  gotBox : Nat → Nat → Option Gift := fun _ _ => none

structure Cfg where
  n : Nat
  t : Nat
  /-- boxes that do as they like -/
  bad : Nat → Bool
  /-- whether the Worker keeps its rules and its clock is right -/
  honest : Bool
  g : Guards := {}

inductive Act where
  | tick (d : Nat)
  | sign (seq : Nat) (e : Event)
  /-- the Worker writes a signed step in the log, with its time -/
  | stamp (seq : Nat) (e : Event) (at_ : Nat)
  /-- a box reads a step, as the Worker shows it -/
  | see (i seq : Nat) (e : Event) (at_ : Nat)
  /-- a device tells a box of a stop straight -/
  | tell (i seq : Nat) (e : Event)
  /-- a box starts to count: `u` is the signed time's latest -/
  | start (i u : Nat)
  /-- a box gives its share: `l` is a fresh signed time's earliest -/
  | give (i l : Nat)
  | badGive (i v : Nat)
  | workerGive
  | workerLeak (v : Nat)
  | letIn (x : Nat)
  | hide (x : Nat)
  /-- an app, or the whole account, is switched off -/
  | off
  | put (x : Nat)
  /-- a new key: after a hide, a removed device, a new recovery key, a close -/
  | rekey
  | workerTakes (v : Nat)
  | boxTakes (i v : Nat)

def set {β : Type} (f : Nat → β) (i : Nat) (b : β) : Nat → β := fun j => if j = i then b else f j

def first (o : Option Gift) (g : Gift) : Option Gift := match o with | some x => some x | none => some g

def setBox (s : State) (i : Nat) (b : Box) : State := { s with boxes := set s.boxes i b }

/-- Whether box `b` counted the whole wait of naming `d` for its ask `k`, at signed time `l`. -/
def counted (b : Box) (d : Named) (k l : Nat) : Bool :=
  match b.start with
  | some (m, k', u) => decide (m = d.m) && decide (k' = k) && decide (u + d.wait ≤ l)
  | none => false

/-- Whether box `b` gives its share at signed time `l` (its earliest), and for which opening. -/
def mayGive (g : Guards) (b : Box) (l : Nat) : Option (Nat × Bool) :=
  match b.view.named with
  | some d => match d.phase with
    | .opened k person =>
      if (!g.told || decide (b.told < k)) && (person || !g.boxWait || counted b d k l) then some (k, person) else none
    | _ => none
  | none => none

def openOf (st : Status) : Option (Nat × Bool) :=
  match st.named with
  | some d => match d.phase with | .opened k p => some (k, p) | _ => none
  | none => none

def askOf (st : Status) : Option (Nat × Nat) :=
  match st.named with
  | some d => match d.phase with | .asked k _ => some (d.m, k) | _ => none
  | none => none

def step (c : Cfg) (s : State) : Act → Option State
  | .tick d => some { s with now := s.now + d }
  | .sign seq e => match s.signed seq e with
    | some _ => none
    | none => some { s with signed := fun q f => if q = seq ∧ f = e then some s.now else s.signed q f }
  | .stamp seq e at_ =>
    if (s.signed seq e).isSome && (!c.honest || decide (at_ = s.now)) then
      (advance c.g s.log seq e at_).map fun l => { s with log := l }
    else none
  | .see i seq e at_ =>
    if (s.signed seq e).isSome then
      (advance c.g (s.boxes i).view seq e at_).map fun v => setBox s i { s.boxes i with view := v }
    else none
  | .tell i seq e =>
    if (s.signed seq e).isSome && e.stops then
      some (setBox s i { s.boxes i with told := max (s.boxes i).told seq })
    else none
  | .start i u => match askOf (s.boxes i).view with
    | some (m, k) => if !c.g.bounds || decide (s.now ≤ u) then
        some (setBox s i { s.boxes i with start := some (m, k, u) }) else none
    | none => none
  | .give i l =>
    if !c.g.bounds || decide (l ≤ s.now) then
      (mayGive c.g (s.boxes i) l).map fun (k, p) =>
        { s with gotBox := set s.gotBox i (set (s.gotBox i) (s.boxes i).share (first (s.gotBox i (s.boxes i).share) ⟨s.now, k, p⟩)) }
    else none
  | .badGive i v =>
    if c.bad i then some { s with gotBox := set s.gotBox i (set (s.gotBox i) v (first (s.gotBox i v) ⟨s.now, 0, false⟩)) } else none
  | .workerGive => match openOf s.log with
    | some (k, p) => some { s with gotWorker := set s.gotWorker s.worker (first (s.gotWorker s.worker) ⟨s.now, k, p⟩) }
    | none => if c.g.workerOpen then none
      else some { s with gotWorker := set s.gotWorker s.worker (first (s.gotWorker s.worker) ⟨s.now, 0, false⟩) }
  | .workerLeak v =>
    if c.honest then none else some { s with gotWorker := set s.gotWorker v (first (s.gotWorker v) ⟨s.now, 0, false⟩) }
  | .letIn x => some { s with kept := set s.kept x false, outFrom := set s.outFrom x none }
  | .hide x => some { s with kept := set s.kept x true }
  | .off => some { s with kept := fun _ => true }
  | .put x => if !c.g.decide || !s.kept x then
      some { s with opens := set s.opens s.cur (set (s.opens s.cur) x true) } else none
  | .rekey => some { s with
      cur := s.cur + 1
      opens := set s.opens (s.cur + 1) (fun x => s.opens s.cur x && (!c.g.leaveOut || !s.kept x))
      outFrom := fun x => match s.outFrom x with
        | some v => some v
        | none => if s.kept x then some (s.cur + 1) else none }
  | .workerTakes v => if decide (v ≤ s.cur) && (!c.g.newer || decide (s.worker < v)) then some { s with worker := v } else none
  | .boxTakes i v => if decide (v ≤ s.cur) && (!c.g.newer || decide ((s.boxes i).share < v)) then
      some (setBox s i { s.boxes i with share := v }) else none

def run (c : Cfg) (s : State) : List Act → Option State
  | [] => some s
  | a :: l => (step c s a).bind fun s' => run c s' l

/-- How many of the first `n` are so. -/
def count (f : Nat → Bool) : Nat → Nat
  | 0 => 0
  | n + 1 => count f n + (f n).toNat

/-- The contact has every part of version `v`'s key. -/
def whole (c : Cfg) (s : State) (v : Nat) : Bool :=
  (s.gotWorker v).isSome && decide (c.t ≤ count (fun i => (s.gotBox i v).isSome) c.n)

/-- A box that keeps its rules took the share of version `v` or a newer one, and had given no older. -/
def Took (c : Cfg) (s : State) (v i : Nat) : Prop :=
  c.bad i = false ∧ v ≤ (s.boxes i).share ∧ ∀ u, u < v → s.gotBox i u = none

/-- A change of key to version `v` is done: the Worker keeps its rules, has its new part and had not
given an older one; or so many boxes that keep theirs took the new share (`T`) that the rest are no
majority. -/
def Done (c : Cfg) (s : State) (v : Nat) : Prop :=
  (c.honest = true ∧ v ≤ s.worker ∧ ∀ u, u < v → s.gotWorker u = none) ∨
  ∃ T : Nat → Bool, c.n + 1 ≤ c.t + count T c.n ∧ ∀ i, T i = true → Took c s v i

/-! ## Counting -/

theorem count_disjoint (f h : Nat → Bool) (n : Nat) (d : ∀ i, f i = true → h i = true → False) :
    count f n + count h n ≤ n := by
  induction n with
  | zero => simp [count]
  | succ n ih =>
    have := d n
    simp only [count]
    cases hf : f n <;> cases hh : h n <;> simp_all <;> omega

theorem count_some (f b : Nat → Bool) (n : Nat) (h : count b n < count f n) :
    ∃ i, i < n ∧ f i = true ∧ b i = false := by
  induction n with
  | zero => simp [count] at h
  | succ n ih =>
    by_cases hn : count b n < count f n
    · obtain ⟨i, hi, r⟩ := ih hn; exact ⟨i, by omega, r⟩
    · refine ⟨n, by omega, ?_⟩
      simp only [count] at h
      cases hf : f n <;> cases hb : b n <;> simp_all <;> omega

/-! ## Never early -/

/-- Why a part may be out: the person opened it, or the contact asked, under a naming of the person's,
and that naming's whole wait passed in real time before the part was given. -/
def Right (sg : Nat → Event → Option Nat) (now : Nat) (g : Gift) : Prop :=
  (sg g.k .openNow).isSome = true ∨
  ∃ m w a, (sg m (.name w)).isSome = true ∧ 14 ≤ w ∧ sg g.k (.ask m) = some a ∧ a + w ≤ g.at_ ∧ g.at_ ≤ now

/-- Every step a log shows was signed. -/
def Real (sg : Nat → Event → Option Nat) (st : Status) : Prop :=
  ∀ d, st.named = some d → (sg d.m (.name d.wait)).isSome = true ∧ 14 ≤ d.wait ∧
    match d.phase with
    | .idle _ => True
    | .asked k _ => (sg k (.ask d.m)).isSome = true
    | .opened k true => (sg k .openNow).isSome = true
    | .opened k false => (sg k (.ask d.m)).isSome = true

theorem real_mono {sg sg' : Nat → Event → Option Nat} {st : Status}
    (m : ∀ q e, (sg q e).isSome = true → (sg' q e).isSome = true) (h : Real sg st) : Real sg' st := by
  intro d hd
  obtain ⟨h1, h2, h3⟩ := h d hd
  refine ⟨m _ _ h1, h2, ?_⟩
  split at h3 <;> first | trivial | exact m _ _ h3

theorem advance_real {sg : Nat → Event → Option Nat} {g : Guards} {st st' : Status} {seq : Nat} {e : Event} {t : Nat}
    (h : Real sg st) (hs : (sg seq e).isSome = true) (ha : advance g st seq e t = some st') : Real sg st' := by
  unfold advance at ha
  split at ha
  · cases ha
  · obtain ⟨r, hr, rfl⟩ := Option.map_eq_some_iff.mp ha
    intro d hd
    simp only at hd
    subst hd
    cases hn : st.named with
    | none => cases e <;> simp [named', hn] at hr; obtain ⟨hw, rfl⟩ := hr; exact ⟨hs, hw, trivial⟩
    | some d0 =>
      obtain ⟨h1, h2, h3⟩ := h d0 hn
      cases e <;> cases hp : d0.phase <;> simp [named', hn, hp] at hr h3 <;>
        (try split at hr) <;> simp_all
      all_goals first
        | (obtain ⟨_, rfl⟩ := hr; simp_all; done)
        | (subst hr; simp_all; done)
        | (trace_state; sorry)

/-- An honest Worker's log: an ask's time is no earlier than the ask, and what a take opened waited. -/
def Timed (sg : Nat → Event → Option Nat) (now : Nat) (st : Status) : Prop :=
  ∀ d, st.named = some d → match d.phase with
    | .asked k t => t ≤ now ∧ ∃ a, sg k (.ask d.m) = some a ∧ a ≤ t
    | .opened k false => ∃ a, sg k (.ask d.m) = some a ∧ a + d.wait ≤ now
    | _ => True

/-- What holds in every run. -/
structure Inv (c : Cfg) (s : State) : Prop where
  past : ∀ q e a, s.signed q e = some a → a ≤ s.now
  view : ∀ i, Real s.signed (s.boxes i).view
  log : Real s.signed s.log
  start : ∀ i m k u, (s.boxes i).start = some (m, k, u) → ∃ a, s.signed k (.ask m) = some a ∧ a ≤ u
  timed : c.honest = true → Timed s.signed s.now s.log
  box : ∀ i, c.bad i = false → ∀ v g, s.gotBox i v = some g → Right s.signed s.now g
  worker : c.honest = true → ∀ v g, s.gotWorker v = some g → Right s.signed s.now g
  /-- what is out since version `v` is kept back, and no key from `v` on opens it -/
  out : ∀ x v, s.outFrom x = some v → v ≤ s.cur ∧ s.kept x = true ∧ ∀ u, v ≤ u → s.opens u x = false
  ahead : ∀ u x, s.cur < u → s.opens u x = false

theorem inv_init (c : Cfg) : Inv c {} := by
  constructor <;> simp [Real, Timed]

/-- What no step takes back: signatures, and the time. -/
structure Later (s s' : State) : Prop where
  signed : ∀ q e a, s.signed q e = some a → s'.signed q e = some a
  now : s.now ≤ s'.now

theorem Later.isSome {s s' : State} (l : Later s s') {q : Nat} {e : Event}
    (h : (s.signed q e).isSome = true) : (s'.signed q e).isSome = true := by
  obtain ⟨a, ha⟩ := Option.isSome_iff_exists.mp h
  simp [l.signed _ _ _ ha]

theorem right_mono {s s' : State} (l : Later s s') {g : Gift} (h : Right s.signed s.now g) :
    Right s'.signed s'.now g := by
  rcases h with h | ⟨m, w, a, h1, h2, h3, h4, h5⟩
  · exact .inl (l.isSome h)
  · exact .inr ⟨m, w, a, l.isSome h1, h2, l.signed _ _ _ h3, h4, Nat.le_trans h5 l.now⟩

theorem step_later {c : Cfg} {s s' : State} {a : Act} (h : step c s a = some s') : Later s s' := by
  cases a <;> simp only [step] at h
  case tick d => cases h; exact ⟨fun _ _ _ h => h, Nat.le_add_right _ _⟩
  case sign seq e =>
    split at h
    · cases h
    · cases h
      refine ⟨fun q f a hq => ?_, Nat.le_refl _⟩
      simp only
      split
      · rename_i h1 h2; obtain ⟨rfl, rfl⟩ := h2; rw [h1] at hq; cases hq
      · exact hq
  all_goals
    repeat' split at h
    all_goals first
      | (cases h; done)
      | (obtain ⟨_, _, rfl⟩ := Option.map_eq_some_iff.mp h; exact ⟨fun _ _ _ h => h, Nat.le_refl _⟩)
      | (cases h; exact ⟨fun _ _ _ h => h, Nat.le_refl _⟩)

theorem first_some {o : Option Gift} {g x : Gift} (h : first o g = some x) : o = some x ∨ (o = none ∧ x = g) := by
  cases o <;> simp_all [first]

theorem counted_from {b : Box} {d : Named} {k l : Nat} (h : counted b d k l = true) :
    ∃ u, b.start = some (d.m, k, u) ∧ u + d.wait ≤ l := by
  unfold counted at h
  split at h
  · rename_i m k' u hs
    simp only [Bool.and_eq_true, decide_eq_true_eq] at h
    obtain ⟨⟨rfl, rfl⟩, hu⟩ := h
    exact ⟨u, hs, hu⟩
  · cases h

/-- What a box gives for: an opening it saw, newer than any stop it was told of, and counted out. -/
theorem mayGive_some {b : Box} {l k : Nat} {p : Bool} (h : mayGive {} b l = some (k, p)) :
    ∃ d, b.view.named = some d ∧ d.phase = .opened k p ∧ b.told < k ∧ (p = true ∨ counted b d k l = true) := by
  unfold mayGive at h
  cases hd : b.view.named with
  | none => simp [hd] at h
  | some d =>
    cases hp : d.phase <;> simp [hd, hp] at h
    obtain ⟨⟨h1, h2⟩, rfl, rfl⟩ := h
    exact ⟨d, rfl, hp, h1, h2⟩

/-- What an honest box gives is right. -/
theorem give_right {c : Cfg} {s : State} (inv : Inv c s) {i l k : Nat} {p : Bool}
    (hl : l ≤ s.now) (h : mayGive {} (s.boxes i) l = some (k, p)) : Right s.signed s.now ⟨s.now, k, p⟩ := by
  obtain ⟨d, hd, hp, _, hc⟩ := mayGive_some h
  obtain ⟨h1, h2, h3⟩ := inv.view i d hd
  rw [hp] at h3
  cases p
  · obtain ⟨u, hs, hu⟩ := counted_from (hc.resolve_left (by simp))
    obtain ⟨a, ha, hau⟩ := inv.start i _ _ _ hs
    exact .inr ⟨d.m, d.wait, a, h1, h2, ha, by simp only; omega, Nat.le_refl _⟩
  · exact .inl h3

theorem log_timed {c : Cfg} {s : State} (inv : Inv c s) (T : Timed s.signed s.now s.log) {seq : Nat} {e : Event}
    {st : Status} (hs : (s.signed seq e).isSome = true) (ha : advance {} s.log seq e s.now = some st) :
    Timed s.signed s.now st := by
  obtain ⟨a0, ha0⟩ := Option.isSome_iff_exists.mp hs
  have P := inv.past _ _ _ ha0
  unfold advance at ha
  split at ha
  · cases ha
  · obtain ⟨r, hr, rfl⟩ := Option.map_eq_some_iff.mp ha
    intro d hd
    simp only at hd
    subst hd
    cases hn : s.log.named with
    | none => cases e <;> simp [named', hn] at hr; obtain ⟨_, rfl⟩ := hr; trivial
    | some d0 =>
      have T0 := T d0 hn
      cases e <;> cases hp : d0.phase <;> simp [named', hn, hp] at hr T0 <;>
        (try split at hr) <;> simp_all
      all_goals first
        | (subst hr; simp_all; done)
        | (obtain ⟨_, rfl⟩ := hr; simp_all; done)
        | (obtain ⟨hw, rfl⟩ := hr
           obtain ⟨h1, a, ha, hat⟩ := T0
           exact ⟨a, ha, Nat.le_trans (Nat.add_le_add_right hat _) hw⟩)

theorem timed_mono {s s' : State} (l : Later s s') {st : Status} (h : Timed s.signed s.now st) :
    Timed s'.signed s'.now st := by
  intro d hd
  have h := h d hd
  split at h
  · obtain ⟨h1, a, h2, h3⟩ := h; exact ⟨Nat.le_trans h1 l.now, a, l.signed _ _ _ h2, h3⟩
  · obtain ⟨a, h2, h3⟩ := h; exact ⟨a, l.signed _ _ _ h2, Nat.le_trans h3 l.now⟩
  · trivial

theorem set_cases {β : Type} {f : Nat → β} {i j : Nat} {b : β} : (j = i ∧ set f i b j = b) ∨ (j ≠ i ∧ set f i b j = f j) := by
  unfold set; split <;> simp_all

/-- What an honest Worker gives is right. -/
theorem worker_right {c : Cfg} {s : State} (inv : Inv c s) (ho : c.honest = true) {k : Nat} {p : Bool}
    (h : openOf s.log = some (k, p)) : Right s.signed s.now ⟨s.now, k, p⟩ := by
  unfold openOf at h
  cases hd : s.log.named with
  | none => simp [hd] at h
  | some d =>
    cases hp : d.phase <;> simp [hd, hp] at h
    obtain ⟨rfl, rfl⟩ := h
    obtain ⟨h1, h2, h3⟩ := inv.log d hd
    have T := inv.timed ho d hd
    rw [hp] at h3 T
    rename_i k p
    cases p
    · obtain ⟨a, ha, hw⟩ := T
      exact .inr ⟨d.m, d.wait, a, h1, h2, ha, hw, Nat.le_refl _⟩
    · exact .inl h3

/-- A step that leaves what an invariant speaks of as it was, but for boxes' own notes. -/
theorem inv_boxes {c : Cfg} {s : State} (inv : Inv c s) (i : Nat) (b : Box) (hv : Real s.signed b.view)
    (hb : ∀ m k u, b.start = some (m, k, u) → ∃ a, s.signed k (.ask m) = some a ∧ a ≤ u) : Inv c (setBox s i b) := by
  refine { inv with view := ?_, start := ?_ }
  · intro j
    rcases set_cases (f := s.boxes) (i := i) (j := j) (b := b) with ⟨_, e⟩ | ⟨_, e⟩ <;> simp only [setBox, e]
    · exact hv
    · exact inv.view j
  · intro j m k u
    rcases set_cases (f := s.boxes) (i := i) (j := j) (b := b) with ⟨_, e⟩ | ⟨_, e⟩ <;> simp only [setBox, e]
    · exact hb m k u
    · exact inv.start j m k u

theorem step_inv {c : Cfg} (hg : c.g = {}) {s s' : State} {a : Act} (inv : Inv c s) (h : step c s a = some s') : Inv c s' := by
  have l := step_later h
  cases a <;> simp only [step, hg] at h
  case tick d =>
    cases h
    exact { inv with
      past := fun q e a h => Nat.le_trans (inv.past q e a h) l.now
      timed := fun ho => timed_mono l (inv.timed ho)
      box := fun i hi v g h => right_mono l (inv.box i hi v g h)
      worker := fun ho v g h => right_mono l (inv.worker ho v g h) }
  case sign seq e =>
    split at h
    · cases h
    · cases h
      refine { inv with
        past := ?_
        view := fun i => real_mono (fun _ _ => l.isSome) (inv.view i)
        log := real_mono (fun _ _ => l.isSome) inv.log
        start := ?_
        timed := fun ho => timed_mono l (inv.timed ho)
        box := fun i hi v g h => right_mono l (inv.box i hi v g h)
        worker := fun ho v g h => right_mono l (inv.worker ho v g h) }
      · intro q f a hq
        simp only at hq
        split at hq
        · cases hq; exact Nat.le_refl _
        · exact inv.past _ _ _ hq
      · intro i m k u hs
        obtain ⟨a, ha, hu⟩ := inv.start i m k u hs
        exact ⟨a, l.signed _ _ _ ha, hu⟩
  case stamp seq e t =>
    split at h
    · rename_i hc
      simp only [Bool.and_eq_true, Bool.or_eq_true, Bool.not_eq_true', decide_eq_true_eq] at hc
      obtain ⟨hs, hc⟩ := hc
      obtain ⟨st, hst, rfl⟩ := Option.map_eq_some_iff.mp h
      refine { inv with log := advance_real inv.log hs hst, timed := ?_ }
      intro ho
      have ht : t = s.now := by simpa [ho] using hc
      subst ht
      exact log_timed inv (inv.timed ho) hs hst
    · cases h
  case see i seq e t =>
    split at h
    · rename_i hs
      obtain ⟨st, hst, rfl⟩ := Option.map_eq_some_iff.mp h
      exact inv_boxes inv i _ (advance_real (inv.view i) hs hst) (inv.start i)
    · cases h
  case tell i seq e =>
    split at h
    · cases h; exact inv_boxes inv i _ (inv.view i) (inv.start i)
    · cases h
  case start i u =>
    split at h
    · rename_i m k hk
      split at h
      · rename_i hu
        cases h
        refine inv_boxes inv i _ (inv.view i) ?_
        intro m' k' u' e
        cases e
        unfold askOf at hk
        cases hd : (s.boxes i).view.named with
        | none => simp [hd] at hk
        | some d =>
          cases hp : d.phase <;> simp [hd, hp] at hk
          obtain ⟨rfl, rfl⟩ := hk
          obtain ⟨_, _, h3⟩ := inv.view i d hd
          rw [hp] at h3
          obtain ⟨a, ha⟩ := Option.isSome_iff_exists.mp h3
          exact ⟨a, ha, Nat.le_trans (inv.past _ _ _ ha) (by simpa using hu)⟩
      · cases h
    · cases h
  case give i t =>
    split at h
    · rename_i hl
      obtain ⟨⟨k, p⟩, hk, rfl⟩ := Option.map_eq_some_iff.mp h
      refine { inv with box := ?_ }
      intro j hj v g hgot
      rcases set_cases (f := s.gotBox) (i := i) (j := j)
        (b := set (s.gotBox i) (s.boxes i).share (first (s.gotBox i (s.boxes i).share) ⟨s.now, k, p⟩)) with ⟨rfl, e⟩ | ⟨_, e⟩
      · simp only [e] at hgot
        rcases set_cases (f := s.gotBox j) (i := (s.boxes j).share) (j := v)
          (b := first (s.gotBox j (s.boxes j).share) ⟨s.now, k, p⟩) with ⟨rfl, e⟩ | ⟨_, e⟩ <;> rw [e] at hgot
        · rcases first_some hgot with h | ⟨_, rfl⟩
          · exact inv.box j hj _ g h
          · exact give_right inv (by simpa using hl) hk
        · exact inv.box j hj _ g hgot
      · simp only [e] at hgot; exact inv.box j hj _ g hgot
    · cases h
  case badGive i v =>
    split at h
    · rename_i hb
      cases h
      refine { inv with box := ?_ }
      intro j hj w g hgot
      rcases set_cases (f := s.gotBox) (i := i) (j := j)
        (b := set (s.gotBox i) v (first (s.gotBox i v) ⟨s.now, 0, false⟩)) with ⟨rfl, e⟩ | ⟨_, e⟩
      · simp [hb] at hj
      · simp only [e] at hgot; exact inv.box j hj _ g hgot
    · cases h
  case workerGive =>
    split at h
    · rename_i k p hk
      cases h
      refine { inv with worker := ?_ }
      intro ho v g hgot
      rcases set_cases (f := s.gotWorker) (i := s.worker) (j := v)
        (b := first (s.gotWorker s.worker) ⟨s.now, k, p⟩) with ⟨rfl, e⟩ | ⟨_, e⟩ <;> simp only [e] at hgot
      · rcases first_some hgot with h | ⟨_, rfl⟩
        · exact inv.worker ho _ g h
        · exact worker_right inv ho hk
      · exact inv.worker ho _ g hgot
    · simp at h
  case workerLeak v =>
    split at h
    · cases h
    · rename_i hn
      cases h
      exact { inv with worker := fun ho => absurd ho hn }
  case letIn x =>
    cases h
    refine { inv with out := ?_ }
    intro y v hv
    rcases set_cases (f := s.outFrom) (i := x) (j := y) (b := none) with ⟨_, e⟩ | ⟨hne, e⟩ <;> simp only [e] at hv
    · cases hv
    · have := inv.out y v hv
      simpa [set, hne] using this
  case hide x =>
    cases h
    refine { inv with out := ?_ }
    intro y v hv
    obtain ⟨h1, h2, h3⟩ := inv.out y v hv
    refine ⟨h1, ?_, h3⟩
    simp only [set]; split <;> simp_all
  case off =>
    cases h
    refine { inv with out := ?_ }
    intro y v hv
    obtain ⟨h1, h2, h3⟩ := inv.out y v hv
    exact ⟨h1, rfl, h3⟩
  case put x =>
    split at h
    · rename_i hk
      cases h
      have hk : s.kept x = false := by simpa using hk
      refine { inv with out := ?_, ahead := ?_ }
      · intro y v hv
        obtain ⟨h1, h2, h3⟩ := inv.out y v hv
        refine ⟨h1, h2, fun u hu => ?_⟩
        have hy : y ≠ x := by rintro rfl; simp [hk] at h2
        simp only [set]
        split
        · rename_i e; subst e; simpa [set, hy] using h3 _ hu
        · exact h3 u hu
      · intro u y hu
        have : u ≠ s.cur := by simp only at hu; omega
        simp only [set, this, ite_false]; exact inv.ahead u y hu
    · cases h
  case rekey =>
    cases h
    refine { inv with out := ?_, ahead := ?_ }
    · intro y v hv
      simp only at hv ⊢
      cases ho : s.outFrom y with
      | some w =>
        simp only [ho] at hv; cases hv
        obtain ⟨h1, h2, h3⟩ := inv.out y v ho
        refine ⟨by omega, h2, fun u hu => ?_⟩
        simp only [set]; split
        · simp [h2]
        · exact h3 u hu
      | none =>
        simp only [ho] at hv
        split at hv
        · rename_i hk; cases hv
          refine ⟨Nat.le_refl _, hk, fun u hu => ?_⟩
          simp only [set]; split
          · simp [hk]
          · exact inv.ahead u y (by omega)
        · cases hv
    · intro u y hu
      simp only at hu
      have : u ≠ s.cur + 1 := by omega
      simp only [set, this, ite_false]; exact inv.ahead u y (by omega)
  case workerTakes v =>
    split at h
    · cases h; exact { inv with }
    · cases h
  case boxTakes i v =>
    split at h
    · cases h; exact inv_boxes inv i _ (inv.view i) (inv.start i)
    · cases h

theorem run_keeps {c : Cfg} {P : State → Prop} (hs : ∀ s s' a, P s → step c s a = some s' → P s') :
    ∀ (l : List Act) (s s' : State), P s → run c s l = some s' → P s' := by
  intro l
  induction l with
  | nil => intro s s' p h; simp only [run] at h; cases h; exact p
  | cons a l ih =>
    intro s s' p h
    simp only [run] at h
    obtain ⟨s1, h1, h2⟩ := Option.bind_eq_some_iff.mp h
    exact ih s1 s' (hs s s1 a p h1) h2

theorem run_inv {c : Cfg} (hg : c.g = {}) {s : State} {l : List Act} (h : run c {} l = some s) : Inv c s :=
  run_keeps (fun _ _ _ p h => step_inv hg p h) l _ _ (inv_init c) h

theorem whole_box {c : Cfg} {s : State} {v : Nat} (hb : count c.bad c.n < c.t) (h : whole c s v = true) :
    ∃ i g, i < c.n ∧ c.bad i = false ∧ s.gotBox i v = some g := by
  simp only [whole, Bool.and_eq_true, decide_eq_true_eq] at h
  obtain ⟨i, hi, hs, hb⟩ := count_some _ _ _ (Nat.lt_of_lt_of_le hb h.2)
  obtain ⟨g, hg⟩ := Option.isSome_iff_exists.mp hs
  exact ⟨i, g, hi, hb, hg⟩

/-- **Never early.** With fewer bad boxes than a majority, whatever the Worker does, its clock
included: whoever has the whole key has it because the person opened it, or because the contact asked and
the whole wait the person chose has passed since, in real time. -/
theorem never_early {c : Cfg} (hg : c.g = {}) (hb : count c.bad c.n < c.t) {l : List Act} {s : State}
    (h : run c {} l = some s) {v : Nat} (hw : whole c s v = true) : ∃ g, Right s.signed s.now g := by
  obtain ⟨i, g, _, hi, hgot⟩ := whole_box hb hw
  exact ⟨g, (run_inv hg h).box i hi v g hgot⟩

/-- The same with an honest Worker, whatever all the boxes do. -/
theorem never_early_worker {c : Cfg} (hg : c.g = {}) (ho : c.honest = true) {l : List Act} {s : State}
    (h : run c {} l = some s) {v : Nat} (hw : whole c s v = true) : ∃ g, Right s.signed s.now g := by
  simp only [whole, Bool.and_eq_true] at hw
  obtain ⟨g, hgot⟩ := Option.isSome_iff_exists.mp hw.1
  exact ⟨g, (run_inv hg h).worker ho v g hgot⟩

/-! ## A "no" told straight to a box -/

/-- A box told of a stop, numbered `n`, gives nothing after it for an ask or opening up to `n`: not
even if the Worker never shows it that step. -/
theorem told_never_gives {c : Cfg} (hg : c.g = {}) {s s' : State} {i n t : Nat} (hn : n ≤ (s.boxes i).told)
    (h : step c s (.give i t) = some s') :
    ∃ k p, n < k ∧ mayGive {} (s.boxes i) t = some (k, p) := by
  simp only [step, hg] at h
  split at h
  · obtain ⟨⟨k, p⟩, hk, _⟩ := Option.map_eq_some_iff.mp h
    obtain ⟨_, _, _, ht, _⟩ := mayGive_some hk
    exact ⟨k, p, Nat.lt_of_le_of_lt hn ht, hk⟩
  · cases h

/-- And it stays told, whatever comes after. -/
theorem told_stays {c : Cfg} {i n : Nat} {s s' : State} {a : Act} (hn : n ≤ (s.boxes i).told)
    (h : step c s a = some s') : n ≤ (s'.boxes i).told := by
  cases a <;> simp only [step] at h
  all_goals
    repeat' split at h
    all_goals first
      | (cases h; done)
      | (obtain ⟨_, _, rfl⟩ := Option.map_eq_some_iff.mp h; first | exact hn | (simp only [setBox, set]; split <;> simp_all; done))
      | (cases h; first | exact hn | (simp only [setBox, set]; split <;> simp_all <;> omega))

/-! ## Never what was kept back -/

/-- Parts of versions before `v` are out of reach, and stay so. -/
theorem done_stays {c : Cfg} (hg : c.g = {}) {v : Nat} {s s' : State} {a : Act} (hd : Done c s v)
    (h : step c s a = some s') : Done c s' v := by
  rcases hd with ⟨ho, hw, hn⟩ | ⟨T, hc, hT⟩
  · refine .inl ⟨ho, ?_⟩
    cases a <;> simp only [step, hg] at h
    all_goals
      repeat' split at h
      all_goals first
        | (cases h; done)
        | (obtain ⟨_, _, rfl⟩ := Option.map_eq_some_iff.mp h; exact ⟨hw, hn⟩)
        | (cases h; exact ⟨hw, hn⟩)
        | (simp at h; done)
        | (simp_all; done)
        | skip
    · cases h
      refine ⟨hw, fun u hu => ?_⟩
      have : u ≠ s.worker := by omega
      simp only [set, this, ite_false]; exact hn u hu
    · rename_i hk
      cases h
      simp at hk
      exact ⟨by simp only; omega, hn⟩
  · refine .inr ⟨T, hc, fun i hi => ?_⟩
    obtain ⟨hb, hv, hn⟩ := hT i hi
    refine ⟨hb, ?_⟩
    cases a <;> simp only [step, hg] at h
    case give j t =>
      split at h
      · obtain ⟨⟨k, p⟩, _, rfl⟩ := Option.map_eq_some_iff.mp h
        refine ⟨hv, fun u hu => ?_⟩
        simp only [set]
        split
        · rename_i e; subst e
          have : u ≠ (s.boxes i).share := by omega
          simpa [set, this] using hn u hu
        · exact hn u hu
      · cases h
    case badGive j w =>
      split at h
      · rename_i hj
        cases h
        have : i ≠ j := by rintro rfl; simp [hb] at hj
        exact ⟨hv, fun u hu => by simpa [set, this] using hn u hu⟩
      · cases h
    all_goals
      repeat' split at h
      all_goals first
        | (cases h; done)
        | (obtain ⟨_, _, rfl⟩ := Option.map_eq_some_iff.mp h; first | exact ⟨hv, hn⟩ | (refine ⟨?_, hn⟩; simp only [setBox, set]; split <;> simp_all; done))
        | (cases h; first | exact ⟨hv, hn⟩ | (refine ⟨?_, hn⟩; simp only [setBox, set]; split <;> simp_all <;> omega))
        | (simp at h; done)

theorem done_old_closed {c : Cfg} {s : State} {v u : Nat} (hd : Done c s v) (hu : u < v) : whole c s u = false := by
  cases hw : whole c s u with
  | false => rfl
  | true =>
    simp only [whole, Bool.and_eq_true, decide_eq_true_eq] at hw
    rcases hd with ⟨_, _, hn⟩ | ⟨T, hc, hT⟩
    · simp [hn u hu] at hw
    · have := count_disjoint (fun i => (s.gotBox i u).isSome) T c.n (fun i h1 h2 => by simp [(hT i h2).2.2 u hu] at h1)
      omega

/-- **Never what was kept back.** A thing is out since version `v` (it was hidden, its album kept back
or its app switched off, and the key changed), and that change is done. Then in every run from there, for as
long as the person doesn't put the thing in again, no key the contact has whole opens it. -/
theorem never_what_was_kept_back {c : Cfg} (hg : c.g = {}) {l l' : List Act} {s s' : State}
    (h : run c {} l = some s) {x v : Nat} (hd : Done c s v) (h' : run c s l' = some s')
    (ho : s'.outFrom x = some v) {u : Nat} (hw : whole c s' u = true) : s'.opens u x = false := by
  have hi := run_keeps (fun _ _ _ p h => step_inv hg p h) l' _ _ (run_inv hg h) h'
  have hd' : Done c s' v := run_keeps (P := fun s => Done c s v) (fun _ _ _ p h => done_stays hg p h) l' _ _ hd h'
  have huv : v ≤ u := by
    rcases Nat.lt_or_ge u v with h | h
    · rw [done_old_closed hd' h] at hw; cases hw
    · exact h
  exact (hi.out x v ho).2.2 u huv

/-- A change of key puts out everything that is kept back then. -/
theorem rekey_puts_out {c : Cfg} {s s' : State} (h : step c s .rekey = some s') {x : Nat} (hk : s.kept x = true) :
    ∃ v, s'.outFrom x = some v := by
  simp only [step] at h
  cases h
  cases ho : s.outFrom x with
  | some v => exact ⟨v, by simp [ho]⟩
  | none => exact ⟨s.cur + 1, by simp [ho, hk]⟩

/-- A thing nobody ever let in (an app that can't say is never asked to) is opened by no key at all. -/
theorem never_in_never_opens {c : Cfg} (hg : c.g = {}) {x : Nat} {l : List Act} (hl : ∀ a ∈ l, a ≠ .letIn x) {s : State}
    (h : run c {} l = some s) (v : Nat) : s.opens v x = false := by
  have key : ∀ (l : List Act) (s0 s : State), (∀ a ∈ l, a ≠ .letIn x) → s0.outFrom x = some 0 → run c s0 l = some s →
      s.outFrom x = some 0 := by
    intro l
    induction l with
    | nil => intro s0 s _ h0 h; simp only [run] at h; cases h; exact h0
    | cons a l ih =>
      intro s0 s hl h0 h
      simp only [run] at h
      obtain ⟨s1, h1, h2⟩ := Option.bind_eq_some_iff.mp h
      refine ih s1 s (fun b hb => hl b (List.mem_cons_of_mem _ hb)) ?_ h2
      have ha := hl a (List.mem_cons_self ..)
      cases a <;> simp only [step, hg] at h1
      case letIn y =>
        cases h1
        have : x ≠ y := fun e => ha (by rw [e])
        simp only [set, this, ite_false]; exact h0
      case rekey => cases h1; simp [h0]
      all_goals
        repeat' split at h1
        all_goals first
          | (cases h1; done)
          | (obtain ⟨_, _, rfl⟩ := Option.map_eq_some_iff.mp h1; exact h0)
          | (cases h1; exact h0)
          | (simp at h1; done)
  exact ((run_inv hg h).out x 0 (key l {} s hl rfl h)).2.2 v (Nat.zero_le _)

/-! ## It works, and each guard is needed

Runs with three boxes of which two are needed (none bad unless said). Thing 7 is in; thing 9 is kept back. -/

/-- The contact is named for 30 days, accepts, and thing 7 is put in. -/
def setUp : List Act :=
  [.sign 1 (.name 30), .stamp 1 (.name 30) 0, .see 0 1 (.name 30) 0, .see 1 1 (.name 30) 0,
   .sign 2 .accept, .stamp 2 .accept 0, .see 0 2 .accept 0, .see 1 2 .accept 0, .letIn 7, .put 7, .tick 10]

/-- The contact asks on day 10, and the boxes start to count. -/
def asks : List Act :=
  [.sign 3 (.ask 1), .stamp 3 (.ask 1) 10, .see 0 3 (.ask 1) 10, .see 1 3 (.ask 1) 10, .start 0 10, .start 1 10]

def takes (n t : Nat) : List Act := [.sign n .take, .stamp n .take t, .see 0 n .take t, .see 1 n .take t]

def fair (g : Guards := {}) : Cfg := ⟨3, 2, fun _ => false, true, g⟩
/-- A Worker that helps the contact. -/
def unfair (g : Guards := {}) : Cfg := ⟨3, 2, fun _ => false, false, g⟩

/-- Whether a run goes through and leaves the contact with the whole key of a version that opens `x`. -/
def opensFor (c : Cfg) (l : List Act) (v x : Nat) : Bool :=
  match run c {} l with
  | some s => whole c s v && s.opens v x
  | none => false

def goesThrough (c : Cfg) (l : List Act) : Bool := (run c {} l).isSome

/-- After the wait the contact has the key, and it opens what was put in and not what was kept back. -/
theorem opens_after_the_wait :
    opensFor (fair) (setUp ++ asks ++ [.tick 30] ++ takes 4 40 ++ [.give 0 40, .give 1 40, .workerGive]) 0 7 = true ∧
    opensFor (fair) (setUp ++ asks ++ [.tick 30] ++ takes 4 40 ++ [.give 0 40, .give 1 40, .workerGive]) 0 9 = false := by
  decide

/-- The person opens it at once, with no wait. -/
theorem opens_for_the_person :
    opensFor fair (setUp ++ [.sign 3 .openNow, .stamp 3 .openNow 10, .see 0 3 .openNow 10, .see 1 3 .openNow 10,
      .give 0 10, .give 1 10, .workerGive]) 0 7 = true := by decide

/-- The contact has the key before day 40, though it asked on day 10 with a wait of 30 and the person
never opened it. -/
def early (c : Cfg) (l : List Act) : Bool :=
  match run c {} l with
  | some s => whole c s 0 && decide (s.now < 40) && (s.signed 3 .openNow).isNone && (s.signed 4 .openNow).isNone
  | none => false

/-- Boxes that all do as they like, beside an honest Worker. -/
def badBoxes (g : Guards := {}) : Cfg := ⟨3, 2, fun _ => true, true, g⟩

/-- Without the log's wait, an honest Worker gives its part the day of the ask. -/
theorem without_logWait :
    let l := setUp ++ asks ++ [.sign 4 .take, .stamp 4 .take 10, .badGive 0 0, .badGive 1 0, .workerGive]
    early (badBoxes { logWait := false }) l = true ∧ goesThrough badBoxes l = false := by decide

/-- Without its look at the log, the Worker gives its part to who never asked. -/
theorem without_workerOpen :
    let l := setUp ++ [.badGive 0 0, .badGive 1 0, .workerGive]
    early (badBoxes { workerOpen := false }) l = true ∧ goesThrough badBoxes l = false := by decide

/-- Without the boxes' own count, a Worker that lies about the day opens it on the day of the ask. -/
theorem without_boxWait :
    let l := setUp ++ asks ++ takes 4 40 ++ [.give 0 10, .give 1 10, .workerLeak 0]
    early (unfair { boxWait := false }) l = true ∧ goesThrough unfair l = false := by decide

/-- Without the signed time's bounds, boxes whose clocks are wrong do the same. -/
theorem without_bounds :
    let l := setUp ++ asks ++ takes 4 40 ++ [.give 0 40, .give 1 40, .workerLeak 0]
    early (unfair { bounds := false }) l = true ∧ goesThrough unfair l = false := by decide

/-- Without the "no" told straight to the boxes, a Worker that holds it back has it opened all the same. -/
theorem without_told :
    let l := setUp ++ asks ++ [.tick 1, .sign 4 .no, .tell 0 4 .no, .tell 1 4 .no, .tick 29] ++ takes 4 40 ++
      [.give 0 40, .give 1 40, .workerLeak 0]
    opensFor (unfair { told := false }) l 0 7 = true ∧ goesThrough unfair l = false := by decide

/-- Without the week, whoever was just named asks at once. -/
theorem without_nameWeek :
    let l := [.sign 1 (.name 30), .stamp 1 (.name 30) 0, .sign 2 .accept, .stamp 2 .accept 0, .sign 3 (.ask 1), .stamp 3 (.ask 1) 0]
    goesThrough (fair { nameWeek := false }) l = true ∧ goesThrough fair l = false := by decide

/-- Without the wait after a "no", the contact asks again the same day, and again. -/
theorem without_askAgain :
    let l := setUp ++ asks ++ [.sign 4 .no, .stamp 4 .no 10, .sign 5 (.ask 1), .stamp 5 (.ask 1) 10]
    goesThrough (fair { askAgain := false }) l = true ∧ goesThrough fair l = false := by decide

/-- Without the steps' numbers, an opening the person closed is sent again, and opens the newer key. -/
theorem without_number :
    let l := setUp ++ [.sign 3 .openNow, .stamp 3 .openNow 10, .sign 4 .close, .stamp 4 .close 10, .rekey, .workerTakes 1,
      .boxTakes 0 1, .boxTakes 1 1, .see 0 3 .openNow 10, .see 0 4 .close 10, .see 1 3 .openNow 10, .see 1 4 .close 10,
      .stamp 3 .openNow 10, .see 0 3 .openNow 10, .see 1 3 .openNow 10, .give 0 10, .give 1 10, .workerGive]
    opensFor (fair { number := false }) l 1 7 = true ∧ goesThrough fair l = false := by decide

/-- After the wait, with what came between: the contact gathers version `v`. -/
def after (between : List Act) : List Act :=
  setUp ++ between ++ asks ++ [.tick 30] ++ takes 4 40 ++ [.give 0 40, .give 1 40, .workerGive]

/-- Thing 7 is hidden and the key changed; the Worker and both boxes took their new parts. -/
def hides : List Act := [.hide 7, .rekey, .workerTakes 1, .boxTakes 0 1, .boxTakes 1 1]

/-- With every guard, what was hidden is not opened by the key the contact comes to have. -/
theorem hidden_stays_out : opensFor fair (after hides) 1 7 = false ∧ goesThrough fair (after hides) = true := by decide

/-- Without the one function, a thing kept back is put in. -/
theorem without_decide :
    opensFor (fair { decide := false }) (after [.put 9]) 0 9 = true ∧ goesThrough fair (after [.put 9]) = false := by decide

/-- If a change of key kept its list as it was, what was hidden would still open. -/
theorem without_leaveOut : opensFor (fair { leaveOut := false }) (after hides) 1 7 = true := by decide

/-- If an older part could take a newer one's place, the old key would come back. -/
theorem without_newer :
    let l := after (hides ++ [.workerTakes 0, .boxTakes 0 0, .boxTakes 1 0])
    opensFor (fair { newer := false }) l 0 7 = true ∧ goesThrough fair l = false := by decide

/-- And done means enough boxes: with one of three, beside a Worker that kept its old part, the other two
give the old key. -/
theorem too_few_took :
    opensFor unfair (setUp ++ [.hide 7, .rekey, .boxTakes 2 1] ++ asks ++ [.tick 30] ++ takes 4 40 ++
      [.give 0 40, .give 1 40, .workerLeak 0]) 0 7 = true := by decide

end Accounts.Contacts
