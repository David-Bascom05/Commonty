import Mathlib
import Git.Tips

/-!
Issues and pull requests as the fold of signed records (`commonty-git-core` `collab.rs`,
`protect.rs`, `stack.rs`; git.md, Collaboration).

Registers. A changing value (a title, an issue's state, a label being on, a ruleset) is a
register: each write names a number and the access record it was made under, and counts only if
its writer's rung there allowed it (`ok`, with the signature). The register's value is its
allowed write last in the order "number, then record".

* `winner_set`, `winner_unique`, `winner_exists`: the value depends only on the set held.
* `reg_no_rollback`: holding more records never gives an older value; so a box that withholds
  records can only hold a reader back, never move it.
* `unauthorized_ignored`, `never_loses_protection`: writes their authors could not make change
  nothing, so a ruleset never loses its value to them.
* `box_cannot_forge`: the value is always a write someone allowed made.
* `next_write_wins`: a write one past the value a writer saw becomes it, or something later does.

Numbers (git.md, Numbers). The counter gives numbers per repository, one after another, and
signs each with the hash of the record it goes to.

* `counter_distinct`: the counter never gives a number twice in a repository, and never 0.
* `honest_never_disputed`: with a counter that signs one record per number and signatures that
  cannot be forged, no reader ever sees two records claim one number.
* `thread_unique`: whatever the counter does, a reader shows at most one thread per number.

Branch protection.

* `bypass_only_listed`: a broken rule is passed over only for someone its ruleset's bypass list
  names, for that rule, by person or rung (and only for a pull request when the entry says so).
* `allowed_iff`: a push goes ahead exactly when every rule it breaks is passed over that way or
  is only evaluated.
* `protected_no_rollback`, `protected_served`: with tips counted only when they pass the rules
  they name (rules a reader must hold, so more records only count more tips), the served tip
  passes them, and holding more records never gives an older tip: every reader enforces the
  rules from the signed records, and a modified client only fools itself.

Stacks.

* `merge_bottom_first`: a pull request based on another open one's branch cannot merge.
* `strangers_hold_nobody`: pull requests whose branch is not one to stack on (a stranger's
  "from main") never stop another merging.
* `retarget_unstacks`: once the one below merges, those based on it move to its base and are
  stacked only as far as it was.
* `approval_sticks`: an approval counts for a rebase that leaves the change as it was.
-/

namespace Git.Collab

/-! ## Registers -/

variable {R : Type*} [LinearOrder R]

/-- A register write: its record, its number, and whether its author's rung at the access record
it names allowed it (with its signature checking out). That is a fact of the write alone: the
access record is append-only, so the rung at an index never changes. -/
structure W (R : Type*) where
  id : R
  seq : ℕ
  ok : Bool

def key (w : W R) : Lex (ℕ × R) := toLex (w.seq, w.id)

/-- The register's value: an allowed write no allowed write comes after. -/
def IsWinner (S : List (W R)) (w : W R) : Prop :=
  w ∈ S ∧ w.ok = true ∧ ∀ v ∈ S, v.ok = true → key v ≤ key w

theorem winner_unique_key {S : List (W R)} {a b : W R} (ha : IsWinner S a) (hb : IsWinner S b) :
    key a = key b :=
  le_antisymm (hb.2.2 a ha.1 ha.2.1) (ha.2.2 b hb.1 hb.2.1)

/-- The value depends only on the set of records held, not their order or repeats. -/
theorem winner_set {S T : List (W R)} (hs : ∀ x, x ∈ S ↔ x ∈ T) {a b : W R}
    (ha : IsWinner S a) (hb : IsWinner T b) : key a = key b :=
  le_antisymm (hb.2.2 a ((hs a).1 ha.1) ha.2.1) (ha.2.2 b ((hs b).2 hb.1) hb.2.1)

omit [LinearOrder R] in
theorem key_inj {a b : W R} (h : key a = key b) : a.seq = b.seq ∧ a.id = b.id := by
  have h' : (a.seq, a.id) = (b.seq, b.id) := toLex.injective h
  simp only [Prod.mk.injEq] at h'
  exact h'

/-- With record ids naming records, the value itself is the same. -/
theorem winner_unique {S T : List (W R)} (hs : ∀ x, x ∈ S ↔ x ∈ T)
    (hid : ∀ x ∈ T, ∀ y ∈ T, x.id = y.id → x = y) {a b : W R}
    (ha : IsWinner S a) (hb : IsWinner T b) : a = b :=
  hid a ((hs a).1 ha.1) b hb.1 (key_inj (winner_set hs ha hb)).2

/-- A list with an allowed write has a value. -/
theorem winner_exists {S : List (W R)} {w : W R} (hw : w ∈ S) (hok : w.ok = true) :
    ∃ a, IsWinner S a := by
  classical
  let C := (S.filter fun x => x.ok).toFinset
  have hne : C.Nonempty := ⟨w, by simp [C, hw, hok]⟩
  obtain ⟨a, ha, hmax⟩ := Finset.exists_max_image C key hne
  have ha' : a ∈ S ∧ a.ok = true := by simpa [C] using ha
  exact ⟨a, ha'.1, ha'.2, fun v hv hvok => hmax v (by simp [C, hv, hvok])⟩

/-- Holding more records never gives an older value. A box that withholds records answers a
subset of what was written: the reader's value is never ahead of the truth, and once it holds
more it moves only forward. -/
theorem reg_no_rollback {S T : List (W R)} (hST : S ⊆ T) {a b : W R} (ha : IsWinner S a)
    (hb : IsWinner T b) : key a ≤ key b :=
  hb.2.2 a (hST ha.1) ha.2.1

/-- Writes their authors could not make are passed over, and nothing else changes: they never
move a value, nor make one fall back to an older. -/
theorem unauthorized_ignored (S U : List (W R)) (hU : ∀ u ∈ U, u.ok = false) (w : W R) :
    IsWinner (S ++ U) w ↔ IsWinner S w := by
  constructor
  · rintro ⟨hm, hok, hmax⟩
    rcases List.mem_append.1 hm with hm | hm
    · exact ⟨hm, hok, fun v hv hvok => hmax v (List.mem_append_left _ hv) hvok⟩
    · exact absurd hok (by simp [hU w hm])
  · rintro ⟨hm, hok, hmax⟩
    refine ⟨List.mem_append_left _ hm, hok, fun v hv hvok => ?_⟩
    rcases List.mem_append.1 hv with hv | hv
    · exact hmax v hv hvok
    · exact absurd hvok (by simp [hU v hv])

/-- So a ruleset (or any register) never loses its value to writes of people who may not make
them, whatever they hold, however numbered: a reader holding `S` and then also `U` keeps its
value; only an allowed write moves it, and only forward. -/
theorem never_loses_protection (S U : List (W R)) (hU : ∀ u ∈ U, u.ok = false) {a : W R}
    (ha : IsWinner S a) : IsWinner (S ++ U) a :=
  (unauthorized_ignored S U hU a).2 ha

/-- A write one past the value its writer saw becomes the value, or something after it does. -/
theorem next_write_wins {S : List (W R)} {w v : W R} (_hw : IsWinner S w) (hok : v.ok = true)
    {b : W R} (hb : IsWinner (S ++ [v]) b) : key v ≤ key b :=
  hb.2.2 v (by simp) hok

/-- What a reader folds: its own records and a box's answer. Whatever a box sends, the value is
a write someone allowed made, from one of the two. -/
theorem box_cannot_forge (own answer : List (W R)) {w : W R}
    (h : IsWinner (own ++ answer) w) : w.ok = true ∧ (w ∈ own ∨ w ∈ answer) :=
  ⟨h.2.1, List.mem_append.1 h.1⟩

/-! ## Numbers -/

/-- The counter: the next number of each repository (by its opaque id). -/
def issue {Rid : Type*} [DecidableEq Rid] (next : Rid → ℕ) (r : Rid) : ℕ × (Rid → ℕ) :=
  (next r + 1, Function.update next r (next r + 1))

/-- Running the counter over requests: the numbers given, with their repository. -/
def runCounter {Rid : Type*} [DecidableEq Rid] : (Rid → ℕ) → List Rid → List (Rid × ℕ)
  | _, [] => []
  | next, r :: rs =>
    let (n, next') := issue next r
    (r, n) :: runCounter next' rs

theorem runCounter_gt {Rid : Type*} [DecidableEq Rid] (next : Rid → ℕ) (rs : List Rid) :
    ∀ p ∈ runCounter next rs, next p.1 < p.2 := by
  induction rs generalizing next with
  | nil => simp [runCounter]
  | cons r rs ih =>
    intro p hp
    simp only [runCounter, issue, List.mem_cons] at hp
    rcases hp with rfl | hp
    · simp
    · have := ih _ p hp
      by_cases hr : p.1 = r
      · subst hr; simp at this; omega
      · simp [Function.update_of_ne hr] at this; exact this

/-- The counter never gives a number twice in one repository, and never 0. -/
theorem counter_distinct {Rid : Type*} [DecidableEq Rid] (next : Rid → ℕ) (rs : List Rid) :
    (runCounter next rs).Nodup ∧ ∀ p ∈ runCounter next rs, 0 < p.2 := by
  induction rs generalizing next with
  | nil => simp [runCounter]
  | cons r rs ih =>
    simp only [runCounter, issue]
    obtain ⟨hnd, hpos⟩ := ih (Function.update next r (next r + 1))
    refine ⟨List.nodup_cons.2 ⟨fun hm => ?_, hnd⟩, ?_⟩
    · have := runCounter_gt _ rs _ hm
      simp at this
    · intro p hp
      rcases List.mem_cons.1 hp with rfl | hp
      · simp
      · exact hpos p hp

/-- An opening record: its number and the hash of the record (what the ticket covers). -/
structure Opening (H : Type*) where
  number : ℕ
  subject : H

variable {H : Type*}

/-- Two records held claim one number. -/
def Disputed (held : List (Opening H)) (n : ℕ) : Prop :=
  ∃ a ∈ held, ∃ b ∈ held, a.number = n ∧ b.number = n ∧ a.subject ≠ b.subject

/-- With signatures that cannot be forged (a ticket that checks out was signed by the counter)
and an honest counter (it signs one record per number), no number is ever disputed. -/
theorem honest_never_disputed (signed : ℕ → H → Prop) (ticketOk : Opening H → Prop)
    (sound : ∀ o, ticketOk o → signed o.number o.subject)
    (honest : ∀ n s s', signed n s → signed n s' → s = s')
    (held : List (Opening H)) (hok : ∀ o ∈ held, ticketOk o) (n : ℕ) : ¬ Disputed held n := by
  rintro ⟨a, ha, b, hb, hna, hnb, hne⟩
  have sa := sound a (hok a ha)
  have sb := sound b (hok b hb)
  rw [hna] at sa
  rw [hnb] at sb
  exact hne (honest n _ _ sa sb)

/-- What a reader shows for a number: the one record claiming it, never one of two. -/
def shown [DecidableEq H] (held : List (Opening H)) (n : ℕ) : Option H :=
  match held.filter (fun o => o.number = n) with
  | [] => none
  | o :: os => if os.all (fun x => x.subject = o.subject) then some o.subject else none

/-- Whatever the counter does, a number shows at most one thread, and only when no other record
claims it. -/
theorem thread_unique [DecidableEq H] (held : List (Opening H)) (n : ℕ) {s : H}
    (h : shown held n = some s) : ∀ o ∈ held, o.number = n → o.subject = s := by
  unfold shown at h
  intro o ho hn
  have hmem : o ∈ held.filter (fun o => o.number = n) := List.mem_filter.2 ⟨ho, by simp [hn]⟩
  generalize hl : held.filter (fun o => o.number = n) = l at h hmem
  match l, h, hmem with
  | x :: xs, h, hmem =>
    simp only at h
    split_ifs at h with hall
    · cases h
      rcases List.mem_cons.1 hmem with rfl | hm
      · rfl
      · simpa using List.all_eq_true.1 hall o hm

/-! ## Branch protection -/

variable {A : Type*} [DecidableEq A]

inductive Who (A : Type*)
  | rung (r : ℕ)
  | person (a : A)

structure Entry (A : Type*) where
  who : Who A
  rule : Option ℕ
  pullsOnly : Bool

def entryAllows (e : Entry A) (rule : ℕ) (actor : A) (rung : ℕ) (viaPull : Bool) : Bool :=
  (match e.who with
    | .rung r => decide (r ≤ rung)
    | .person a => decide (a = actor)) &&
  (match e.rule with
    | none => true
    | some k => decide (k = rule)) &&
  (!e.pullsOnly || viaPull)

def mayBypass (bl : List (Entry A)) (rule : ℕ) (actor : A) (rung : ℕ) (viaPull : Bool) : Bool :=
  bl.any fun e => entryAllows e rule actor rung viaPull

structure Broken where
  rule : ℕ
  bypassed : Bool
  evaluated : Bool

/-- The check: the rules a push breaks (worked out from the push and the signed records), each
passed over only as the bypass list allows. -/
def check (bl : List (Entry A)) (evaluate : Bool) (breaks : List ℕ) (actor : A) (rung : ℕ)
    (viaPull : Bool) : List Broken :=
  breaks.map fun r => ⟨r, mayBypass bl r actor rung viaPull, evaluate⟩

def allowed (bs : List Broken) : Bool := bs.all fun b => b.bypassed || b.evaluated

theorem bypass_only_listed (bl : List (Entry A)) (ev : Bool) (breaks : List ℕ) (actor : A)
    (rung : ℕ) (viaPull : Bool) {b : Broken} (hb : b ∈ check bl ev breaks actor rung viaPull)
    (hby : b.bypassed = true) :
    ∃ e ∈ bl, (match e.who with | .rung r => r ≤ rung | .person a => a = actor) ∧
      (e.rule = none ∨ e.rule = some b.rule) ∧ (e.pullsOnly = false ∨ viaPull = true) := by
  simp only [check, List.mem_map] at hb
  obtain ⟨r, _, rfl⟩ := hb
  simp only [mayBypass, List.any_eq_true] at hby
  obtain ⟨e, he, hall⟩ := hby
  refine ⟨e, he, ?_, ?_, ?_⟩
  · simp only [entryAllows, Bool.and_eq_true] at hall
    cases hw : e.who <;> simp_all
  · simp only [entryAllows, Bool.and_eq_true] at hall
    cases hr : e.rule <;> simp_all
  · simp only [entryAllows, Bool.and_eq_true, Bool.or_eq_true, Bool.not_eq_true'] at hall
    exact hall.2

theorem allowed_iff (bl : List (Entry A)) (ev : Bool) (breaks : List ℕ) (actor : A)
    (rung : ℕ) (viaPull : Bool) :
    allowed (check bl ev breaks actor rung viaPull) = true ↔
      ∀ r ∈ breaks, mayBypass bl r actor rung viaPull = true ∨ ev = true := by
  simp [allowed, check, List.all_eq_true, Bool.or_eq_true]

open Git.Tips in
/-- A tip counts for a reader holding `S` when it is signed (`valid`) and passes the rules it
names (`passes`), and the reader holds those rules (`hasRules S`): holding more records only
counts more tips. -/
theorem protected_no_rollback {I : Type*} [LinearOrder I] (valid passes : Tip I → Prop)
    (hasRules : List (Tip I) → Tip I → Prop)
    [∀ t, Decidable (valid t)] [∀ t, Decidable (passes t)]
    [∀ S t, Decidable (hasRules S t)]
    (mono : ∀ S T t, S ⊆ T → hasRules S t → hasRules T t)
    {S T : List (Tip I)} (hST : S ⊆ T) {a : Tip I}
    (ha : winner (S.filter fun t => decide (valid t ∧ passes t ∧ hasRules S t)) = some a) :
    ∃ b, winner (T.filter fun t => decide (valid t ∧ passes t ∧ hasRules T t)) = some b ∧
      notBehind (mark a) (mark b) := by
  apply no_rollback _ ha
  intro x hx
  simp only [List.mem_filter, decide_eq_true_eq] at hx ⊢
  exact ⟨hST hx.1, hx.2.1, hx.2.2.1, mono S T x hST hx.2.2.2⟩

open Git.Tips in
/-- The tip served passes the rules it names, and was signed. -/
theorem protected_served {I : Type*} [LinearOrder I] (ok : Tip I → Prop) [∀ t, Decidable (ok t)]
    {S : List (Tip I)} {w : Tip I} (h : winner (S.filter fun t => decide (ok t)) = some w) :
    w ∈ S ∧ ok w := by
  have := (winner_spec h).1
  simp only [List.mem_filter, decide_eq_true_eq] at this
  exact this

/-! ## Stacks -/

structure Pr (B : Type*) where
  number : ℕ
  base : B
  head : Option B
  /-- its branch is one others may stack on: in this repository, not the default branch nor its
  base, unprotected, its tip written by its author (`stack::head_ok`) -/
  headOk : Bool

variable {B : Type*} [DecidableEq B]

/-- Based on another open pull request's branch. -/
def stacked (prs : List (Pr B)) (p : Pr B) : Prop :=
  ∃ q ∈ prs, q.number ≠ p.number ∧ q.headOk = true ∧ q.head = some p.base

/-- A pull request may merge only when nothing is below it. -/
def mayMerge (prs : List (Pr B)) (p : Pr B) : Prop := ¬ stacked prs p

omit [DecidableEq B] in
theorem merge_bottom_first {prs : List (Pr B)} {p q : Pr B} (hq : q ∈ prs)
    (hne : q.number ≠ p.number) (hok : q.headOk = true) (hhead : q.head = some p.base) :
    ¬ mayMerge prs p :=
  fun h => h ⟨q, hq, hne, hok, hhead⟩

omit [DecidableEq B] in
/-- Pull requests whose branch is not one to stack on hold nobody up: adding any number of them
(say, a stranger's "from main") never stops a pull request merging. -/
theorem strangers_hold_nobody (prs extra : List (Pr B)) (hx : ∀ q ∈ extra, q.headOk = false)
    (p : Pr B) : mayMerge (prs ++ extra) p ↔ mayMerge prs p := by
  unfold mayMerge stacked
  constructor
  · intro h ⟨q, hq, hne, hok, hh⟩
    exact h ⟨q, List.mem_append_left _ hq, hne, hok, hh⟩
  · intro h ⟨q, hq, hne, hok, hh⟩
    rcases List.mem_append.1 hq with hq | hq
    · exact h ⟨q, hq, hne, hok, hh⟩
    · simp [hx q hq] at hok

/-- After `m` merges: it leaves the open ones, and each based on its branch moves to its base. -/
def afterMerge (prs : List (Pr B)) (m : Pr B) : List (Pr B) :=
  (prs.filter fun p => p.number ≠ m.number).map fun p =>
    if m.head = some p.base then { p with base := m.base } else p

/-- One moved to `m`'s base is stacked afterwards only on what `m` itself was stacked on: an
open pull request other than `m` from the branch `m` was based on. -/
theorem retarget_unstacks {prs : List (Pr B)} {m p : Pr B}
    (hst : stacked (afterMerge prs m) { p with base := m.base }) :
    ∃ q ∈ prs, q.number ≠ m.number ∧ q.headOk = true ∧ q.head = some m.base := by
  obtain ⟨q', hq', _, hok, hh⟩ := hst
  simp only [afterMerge, List.mem_map, List.mem_filter, decide_eq_true_eq] at hq'
  obtain ⟨q, ⟨hq, hqm⟩, rfl⟩ := hq'
  refine ⟨q, hq, hqm, ?_, ?_⟩
  · split_ifs at hok <;> simpa using hok
  · split_ifs at hh <;> simpa using hh

/-- Whether an approval made at one revision counts now: stale approvals kept, or the same change. -/
def approvalHolds {P : Type*} [DecidableEq P] (approved now : P) (dismissStale : Bool) : Bool :=
  !dismissStale || decide (approved = now)

theorem approval_sticks {P : Type*} [DecidableEq P] (p : P) (d : Bool) : approvalHolds p p d = true := by
  simp [approvalHolds]

theorem approval_stale {P : Type*} [DecidableEq P] {a b : P} (h : a ≠ b) :
    approvalHolds a b true = false := by
  simp [approvalHolds, h]

end Git.Collab
