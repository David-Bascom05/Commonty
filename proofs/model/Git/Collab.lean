import Mathlib
import Git.Tips

/-!
Issues and pull requests as the fold of signed records (`commonty-git-core` `collab.rs`,
`protect.rs`, `stack.rs`; git.md, Collaboration).

Registers. A changing value (a title, an issue's state, a label being on, a ruleset) is a
register. A write names a number, one past the value its writer saw, and is judged at an index
the writer does not pick: the access record change the users Worker stamped its batch with, or,
unstamped, the newest the reader holds. It counts when its author is allowed there and its
number is 1 or a counted write holds the number before it; the value is the counted write last
in the order "number, then record".

* `unauthorized_ignored`, `never_loses_protection`: (a) writes that are not allowed change
  nothing, whatever their numbers; a ruleset never loses its rules to them.
* `demoted_never_counts`: (b) after a demotion or removal, the author's writes judged from then
  on never count.
* `next_write_counts`, `next_write_wins`, `first_write_counts`: (c) anyone allowed can always
  move the value on.
* `no_pinning`: a counted number is never more than the writes held, so no write pins a value.
* `winner_set`, `winner_unique`, `winner_exists`, `reg_no_rollback`, `box_cannot_forge`: the
  value is a function of the set held, more records never give an older one, and it is always a
  write someone allowed made: a lying box can only withhold.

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

variable {R A : Type*} [LinearOrder R]

/-- A register write: its record, its number, its author, and its judging index: the access
record change the users Worker stamped its batch with, or for an unstamped write the newest
change the reader holds. The writer picks neither. -/
structure W (R A : Type*) where
  id : R
  seq : ℕ
  author : A
  judged : ℕ

def key (w : W R A) : Lex (ℕ × R) := toLex (w.seq, w.id)

/-- The rule. `allowed a i`: the access record lets `a` make this write at index `i` (with its
signature checking out). A write counts when allowed at its judging index and its number is 1
or a counted write holds the number before it. -/
inductive Counted (allowed : A → ℕ → Bool) (S : List (W R A)) : W R A → Prop
  | first {w} : w ∈ S → allowed w.author w.judged = true → w.seq = 1 → Counted allowed S w
  | next {v w} : w ∈ S → allowed w.author w.judged = true → Counted allowed S v →
      w.seq = v.seq + 1 → Counted allowed S w

variable {al : A → ℕ → Bool}

omit [LinearOrder R] in
theorem counted_mem {S : List (W R A)} {w : W R A} (h : Counted al S w) :
    w ∈ S ∧ al w.author w.judged = true := by
  cases h with
  | first hm hok _ => exact ⟨hm, hok⟩
  | next hm hok _ _ => exact ⟨hm, hok⟩

omit [LinearOrder R] in
theorem counted_mono {S T : List (W R A)} (hST : S ⊆ T) {w : W R A} (h : Counted al S w) :
    Counted al T w := by
  induction h with
  | first hm hok hs => exact Counted.first (hST hm) hok hs
  | next hm hok _ hs ih => exact Counted.next (hST hm) hok ih hs

omit [LinearOrder R] in
theorem counted_set {S T : List (W R A)} (hs : ∀ x, x ∈ S ↔ x ∈ T) {w : W R A} :
    Counted al S w ↔ Counted al T w :=
  ⟨counted_mono (fun x h => (hs x).1 h), counted_mono (fun x h => (hs x).2 h)⟩

omit [LinearOrder R] in
theorem counted_chain {S : List (W R A)} {w : W R A} (h : Counted al S w) :
    ∀ k, 1 ≤ k → k ≤ w.seq → ∃ v, Counted al S v ∧ v.seq = k := by
  induction h with
  | @first w hm hok hs =>
    intro k h1 h2
    exact ⟨w, Counted.first hm hok hs, by omega⟩
  | @next v w hm hok hv hs ih =>
    intro k h1 h2
    rcases Nat.lt_or_ge k w.seq with hk | hk
    · exact ih k h1 (by omega)
    · exact ⟨w, Counted.next hm hok hv hs, by omega⟩

omit [LinearOrder R] in
/-- (a) Writes that are not allowed change nothing: whatever numbers they carry, the counted
writes are the same with them or without. -/
theorem unauthorized_ignored (S U : List (W R A)) (hU : ∀ u ∈ U, al u.author u.judged = false)
    (w : W R A) : Counted al (S ++ U) w ↔ Counted al S w := by
  constructor
  · intro h
    induction h with
    | first hm hok hs =>
      rcases List.mem_append.1 hm with hm | hm
      · exact Counted.first hm hok hs
      · simp [hU _ hm] at hok
    | next hm hok _ hs ih =>
      rcases List.mem_append.1 hm with hm | hm
      · exact Counted.next hm hok ih hs
      · simp [hU _ hm] at hok
  · exact counted_mono (fun x h => List.mem_append_left _ h)

omit [LinearOrder R] in
/-- (b) After a demotion or removal at change `d` (the author not allowed at any index from
`d` on), no write of theirs judged at or after `d` ever counts, whatever else is held. With an
honest Worker a batch it stamps after the demotion has a stamp of at least `d`, and an
unstamped write is judged at the reader's newest index, so the writer cannot judge it earlier. -/
theorem demoted_never_counts {S : List (W R A)} {a : A} {d : ℕ}
    (hd : ∀ i, d ≤ i → al a i = false) {w : W R A} (hw : w.author = a) (hj : d ≤ w.judged) :
    ¬ Counted al S w := by
  intro h
  have := (counted_mem h).2
  rw [hw, hd _ hj] at this
  exact Bool.false_ne_true this

/-- The register's value: a counted write no counted write comes after. -/
def IsWinner (al : A → ℕ → Bool) (S : List (W R A)) (w : W R A) : Prop :=
  Counted al S w ∧ ∀ v, Counted al S v → key v ≤ key w

/-- The value depends only on the set of records held. -/
theorem winner_set {S T : List (W R A)} (hs : ∀ x, x ∈ S ↔ x ∈ T) {a b : W R A}
    (ha : IsWinner al S a) (hb : IsWinner al T b) : key a = key b :=
  le_antisymm (hb.2 a ((counted_set hs).1 ha.1)) (ha.2 b ((counted_set hs).2 hb.1))

omit [LinearOrder R] in
theorem key_inj {a b : W R A} (h : key a = key b) : a.seq = b.seq ∧ a.id = b.id := by
  have h' : (a.seq, a.id) = (b.seq, b.id) := toLex.injective h
  simp only [Prod.mk.injEq] at h'
  exact h'

/-- With record ids naming records, the value itself is the same. -/
theorem winner_unique {S T : List (W R A)} (hs : ∀ x, x ∈ S ↔ x ∈ T)
    (hid : ∀ x ∈ T, ∀ y ∈ T, x.id = y.id → x = y) {a b : W R A}
    (ha : IsWinner al S a) (hb : IsWinner al T b) : a = b :=
  hid a ((hs a).1 (counted_mem ha.1).1) b (counted_mem hb.1).1 (key_inj (winner_set hs ha hb)).2

/-- A list with a counted write has a value. -/
theorem winner_exists {S : List (W R A)} {w : W R A} (h : Counted al S w) :
    ∃ a, IsWinner al S a := by
  classical
  let C := (S.filter fun x => decide (Counted al S x)).toFinset
  have hne : C.Nonempty := ⟨w, by simp [C, (counted_mem h).1, h]⟩
  obtain ⟨a, ha, hmax⟩ := Finset.exists_max_image C key hne
  have hca : Counted al S a := (by simpa [C] using ha : a ∈ S ∧ Counted al S a).2
  exact ⟨a, hca, fun v hv => hmax v (by simp [C, (counted_mem hv).1, hv])⟩

/-- (a) again, for the value: a reader that also holds writes that are not allowed keeps its
value; so a ruleset never loses its rules to them. -/
theorem never_loses_protection (S U : List (W R A)) (hU : ∀ u ∈ U, al u.author u.judged = false)
    {a : W R A} : IsWinner al (S ++ U) a ↔ IsWinner al S a := by
  simp only [IsWinner, unauthorized_ignored S U hU]

/-- Holding more records never gives an older value: a box that withholds can only hold a
reader back. -/
theorem reg_no_rollback {S T : List (W R A)} (hST : S ⊆ T) {a b : W R A} (ha : IsWinner al S a)
    (hb : IsWinner al T b) : key a ≤ key b :=
  hb.2 a (counted_mono hST ha.1)

/-- (c) Anyone allowed can always move the value on: a write one past it counts once held, and
the value becomes it or a later write. -/
theorem next_write_counts {S : List (W R A)} {w v : W R A} (hw : IsWinner al S w)
    (hok : al v.author v.judged = true) (hs : v.seq = w.seq + 1) : Counted al (S ++ [v]) v :=
  Counted.next (by simp) hok (counted_mono (fun x h => List.mem_append_left _ h) hw.1) hs

theorem next_write_wins {S : List (W R A)} {w v : W R A} (hw : IsWinner al S w)
    (hok : al v.author v.judged = true) (hs : v.seq = w.seq + 1) {b : W R A}
    (hb : IsWinner al (S ++ [v]) b) : key v ≤ key b :=
  hb.2 v (next_write_counts hw hok hs)

omit [LinearOrder R] in
/-- And the first write of a register counts too. -/
theorem first_write_counts {S : List (W R A)} {v : W R A} (hok : al v.author v.judged = true)
    (hs : v.seq = 1) : Counted al (S ++ [v]) v :=
  Counted.first (by simp) hok hs

omit [LinearOrder R] in
/-- Nobody pins a register: a counted number is never more than the writes held. -/
theorem no_pinning {S : List (W R A)} {w : W R A} (h : Counted al S w) : w.seq ≤ S.length := by
  classical
  have hsub : Finset.Icc 1 w.seq ⊆ S.toFinset.image W.seq := by
    intro k hk
    obtain ⟨h1, h2⟩ := Finset.mem_Icc.1 hk
    obtain ⟨v, hv, rfl⟩ := counted_chain h k h1 h2
    exact Finset.mem_image.2 ⟨v, List.mem_toFinset.2 (counted_mem hv).1, rfl⟩
  have := Finset.card_le_card hsub
  simp only [Nat.card_Icc, add_tsub_cancel_right] at this
  exact this.trans (Finset.card_image_le.trans (List.toFinset_card_le S))

omit [LinearOrder R] in
/-- Whatever a box sends, every counted write is allowed and was held. -/
theorem box_cannot_forge (own answer : List (W R A)) {w : W R A}
    (h : Counted al (own ++ answer) w) : al w.author w.judged = true ∧ (w ∈ own ∨ w ∈ answer) :=
  ⟨(counted_mem h).2, List.mem_append.1 (counted_mem h).1⟩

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
