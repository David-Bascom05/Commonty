import Mathlib

/-!
Replacing the recovery key (docs/design/storage.md, Replacing the recovery key;
storage/core/src/account.rs: chain_ok, root_at, pinned, may_replace; the box's put_account
and Signers).

An account is a list of links. Each names its signer, the devices after it, and may hand the
root over to a new key (`handTo`), co-signed by a witness device. The first link is the first
root's and hands nothing over. Every later link is signed by the root in force or a device of
the link before; a hand-over is signed by the root in force, to a key that was never a root nor
a device of the link before; no link lists a root, old or current, as a device (`ChainOk`). The
Rust takes the witness only from the devices vouched for there (`Vouched`; any device of the link
before when none is); `ChainOk` asks only that it be a device of the link before, a superset, so
every theorem here holds for every chain the Rust takes. A box takes an offered chain when it is
valid and extends the one it holds, or is a longer branch whose first link off it is signed by
the root in force there and leaves the held chain after its last hand-over, or wins the race at
the fork (`Accepts`, `RaceWins`): it hands over, and a device vouched for at the fork took part
in it (signed a link or witnessed a hand-over while still listed, `Backed`) and none in the held
branch. Anything may be offered, deleted or replayed, in any order.

* `run_keeps_hand_over`: once a box holds a hand-over at link `r`, every chain it holds later
  has the same first `r + 1` links, against any offers no device of the account (up to `r`) took
  part in: the old key alone, with devices of its own making, never displaces it. That covers a
  hand-over made on the recovery path (nothing vouched, every device lost) too.
* `second_hand_over_refused`, `one_successor`: so no other link at `r` (a second hand-over by
  the same root, or anything else) is ever accepted again: linear past it.
* `race_backed`, `unbacked_never_wins`: the race is won only when a device vouched for at the
  fork took part in the new branch; removing every vouched device with the root wins nothing.
* `backed_never_rolled_back`: a held branch such a device took part in is never displaced.
* `owner_wins_race`, `past_pin_only_race`: the owner's backed branch displaces a rival's
  unbacked hand-over, whichever arrived first; nothing else displaces a hand-over held.
* `old_root_signs_nothing_after`: in a valid chain, no link after a hand-over is signed by the
  root it handed over from.
* `old_root_refused`: whatever is offered later, the old root signs no link after the
  hand-over in any chain the box holds, and is neither the root in force nor a device of it:
  the box takes no record or request it signs (`SignerOk`).
* `run_valid`: what a box holds is always valid.
-/

namespace Storage.HandOver

variable {K : Type*}

structure Link (K : Type*) where
  signer : K
  devices : List K
  handTo : Option K
  /-- the device of the link before that co-signed a hand-over -/
  witness : K

/-- The roots named so far, after link `l`. -/
def bump (past : List K) (l : Link K) : List K :=
  match l.handTo with
  | some k => k :: past
  | none => past

/-- The root in force after link `l`. -/
def nextRoot (r : K) (l : Link K) : K := l.handTo.getD r

/-- Every link after `prev`: signed by the root in force `r` or a device of the link before; a
hand-over by `r`, to a key not in `past` (every root so far) nor a device of the link before;
no device ever a root. -/
def StepsOk : K → List K → Link K → List (Link K) → Prop
  | _, _, _, [] => True
  | r, past, prev, l :: rest =>
      (l.signer = r ∨ l.signer ∈ prev.devices) ∧
      (∀ k, l.handTo = some k → l.signer = r ∧ k ∉ past ∧ k ∉ prev.devices ∧ l.witness ∈ prev.devices) ∧
      (∀ d ∈ l.devices, d ∉ bump past l) ∧
      StepsOk (nextRoot r l) (bump past l) l rest

def ChainOk (first : K) : List (Link K) → Prop
  | [] => False
  | l :: rest => l.signer = first ∧ l.handTo = none ∧ first ∉ l.devices ∧
      StepsOk first [first] l rest

def rootAfter (r : K) : List (Link K) → K
  | [] => r
  | l :: rest => rootAfter (nextRoot r l) rest

def pastAfter (past : List K) : List (Link K) → List K
  | [] => past
  | l :: rest => pastAfter (bump past l) rest

/-- The root in force for link `f` of `n`. -/
def rootAt (first : K) (n : List (Link K)) (f : ℕ) : K := rootAfter first (n.take f)

/-- Links up to and including the last hand-over (core::account::pinned). -/
def pinned : List (Link K) → ℕ
  | [] => 0
  | l :: rest => if pinned rest ≠ 0 then pinned rest + 1 else if l.handTo.isSome then 1 else 0

open Classical in
/-- `vouched_step`: the devices of `devs` kept from `kept`, or new (not in `prev`) when a vouched
device signed. -/
noncomputable def vstep (kept prev devs : List K) (byDev : Prop) : List K :=
  devs.filter fun d => decide (d ∈ kept ∨ (byDev ∧ d ∉ prev))

open Classical in
/-- `vouched_after`: the vouched devices after link `l`, `v` before it, `r` in force for it. A
hand-over made with none vouched (the recovery path) vouches for its witness alone. -/
noncomputable def vouchedAfter (v : List K) (r : K) (prev l : Link K) : List K :=
  if l.handTo.isSome ∧ v = [] then vstep [l.witness] [] l.devices False
  else vstep v prev.devices l.devices (l.signer ≠ r ∧ l.signer ∈ v)

noncomputable def vouchedRun : List K → K → Link K → List (Link K) → List K
  | v, _, _, [] => v
  | v, r, prev, l :: rest => vouchedRun (vouchedAfter v r prev l) (nextRoot r l) l rest

/-- The devices vouched for after the links before `f` (core::account::vouched): the first
link's, and any a vouched device (not the root) added; a link the root alone signed only
removes. -/
noncomputable def Vouched (first : K) (h : List (Link K)) (f : ℕ) : List K :=
  match h.take f with
  | [] => []
  | l0 :: rest => vouchedRun l0.devices first l0 rest

open Classical in
/-- `backed_from`: a device of `v` signed a link of the branch, or witnessed a hand-over on it,
while still listed (the set follows the branch: a device dropped is gone). -/
noncomputable def Backed : List (Link K) → List K → Prop
  | [], _ => False
  | l :: rest, v => l.signer ∈ v ∨ (l.handTo.isSome ∧ l.witness ∈ v) ∨
      Backed rest (l.devices.filter fun d => decide (d ∈ v))

/-- Two branches from one old root (core::account::race_wins), at the fork `f` where they part:
`n` hands over after it and a device vouched for at the fork took part in `n` from there; none
took part in the held chain `h` from there. -/
def RaceWins (first : K) (h n : List (Link K)) (f : ℕ) : Prop :=
  0 < f ∧ f < h.length ∧ f < n.length ∧ h.take f = n.take f ∧ h[f]? ≠ n[f]? ∧
    (∃ x ∈ n.drop f, x.handTo.isSome) ∧
    Backed (n.drop f) (Vouched first h f) ∧ ¬ Backed (h.drop f) (Vouched first h f)

/-- What a box takes in place of the chain `h` it holds (core::account::may_replace): an
extension; a longer branch signed at the fork by the root in force, leaving after the last
hand-over held; or the race. -/
def Accepts (first : K) (h n : List (Link K)) : Prop :=
  ChainOk first n ∧
    (h <+: n ∨
      (∃ f, f < h.length ∧ f < n.length ∧ h.take f = n.take f ∧ h[f]? ≠ n[f]? ∧
        (∃ l, n[f]? = some l ∧ l.signer = rootAt first n f) ∧ pinned h ≤ f ∧
        h.length < n.length) ∨
      ∃ f, RaceWins first h n f)

inductive Event (K : Type*) where
  | offer (n : List (Link K))
  | delete

open Classical in
noncomputable def step (first : K) (h : List (Link K)) : Event K → List (Link K)
  | .offer n => if Accepts first h n then n else h
  | .delete => h

noncomputable def run (first : K) (h : List (Link K)) : List (Event K) → List (Link K)
  | [] => h
  | e :: es => run first (step first h e) es

/-- Who the box takes records and requests from: the root in force and the newest devices
(`Signers::accepts`). -/
def SignerOk (first : K) (ch : List (Link K)) (s : K) : Prop :=
  s = rootAfter first ch ∨ ∃ l, ch.getLast? = some l ∧ s ∈ l.devices

theorem run_valid (first : K) {h : List (Link K)} (hv : ChainOk first h) (es : List (Event K)) :
    ChainOk first (run first h es) := by
  induction es generalizing h with
  | nil => exact hv
  | cons e es ih =>
    apply ih
    cases e with
    | offer n =>
      by_cases ha : Accepts first h n
      · simp only [step, ha, ite_true]; exact ha.1
      · simp only [step, ha, ite_false]; exact hv
    | delete => exact hv

/-- A hand-over at `r` pins the first `r + 1` links. -/
theorem pinned_ge : ∀ (h : List (Link K)) (r : ℕ) (l : Link K), h[r]? = some l →
    l.handTo.isSome → r + 1 ≤ pinned h
  | [], r, l, hr, _ => by simp at hr
  | x :: rest, 0, l, hr, hs => by
    simp only [List.getElem?_cons_zero, Option.some.injEq] at hr
    subst hr
    unfold pinned
    split_ifs <;> simp_all
  | x :: rest, r + 1, l, hr, hs => by
    simp only [List.getElem?_cons_succ] at hr
    have := pinned_ge rest r l hr hs
    unfold pinned
    split_ifs <;> omega

/-- Whatever a box takes keeps the links up to a hand-over it holds, but by the race at a fork at
or before it. -/
theorem accepts_keeps (first : K) {h n : List (Link K)} (ha : Accepts first h n) {r : ℕ}
    {l : Link K} (hr : h[r]? = some l) (hs : l.handTo.isSome) :
    n.take (r + 1) = h.take (r + 1) ∨ ∃ f, f ≤ r ∧ RaceWins first h n f := by
  have hlen : r < h.length := by
    by_contra hc
    rw [List.getElem?_eq_none (by omega)] at hr
    cases hr
  rcases ha.2 with hp | ⟨f, _, _, ht, _, _, hpin, _⟩ | ⟨f, hrw⟩
  · left
    obtain ⟨t, rfl⟩ := hp
    rw [List.take_append_of_le_length (by omega)]
  · left
    have hf : r + 1 ≤ f := (pinned_ge h r l hr hs).trans hpin
    have e1 : (h.take f).take (r + 1) = h.take (r + 1) := by
      rw [List.take_take]; congr 1; omega
    have e2 : (n.take f).take (r + 1) = n.take (r + 1) := by
      rw [List.take_take]; congr 1; omega
    rw [← e1, ← e2, ht]
  · by_cases hfr : f ≤ r
    · exact Or.inr ⟨f, hfr, hrw⟩
    · left
      have ht := hrw.2.2.2.1
      have e1 : (h.take f).take (r + 1) = h.take (r + 1) := by
        rw [List.take_take]; congr 1; omega
      have e2 : (n.take f).take (r + 1) = n.take (r + 1) := by
        rw [List.take_take]; congr 1; omega
      rw [← e1, ← e2, ht]

/-- Keys listed as devices in the first `r + 1` links of `h`: the account's devices up to a
hand-over at `r`. -/
def DevicesUpTo (h : List (Link K)) (r : ℕ) (k : K) : Prop := ∃ p ∈ h.take (r + 1), k ∈ p.devices

/-- An offer no key of `W` took part in: none signed a link of it nor witnessed a hand-over on
it. A holder of the old key alone (and of devices of its own making), with no device of the
account, makes only such offers (`W := DevicesUpTo h r`). -/
def NoPart (W : K → Prop) (n : List (Link K)) : Prop :=
  ∀ x ∈ n, ¬ W x.signer ∧ (x.handTo.isSome → ¬ W x.witness)

def Offers (W : K → Prop) : List (Event K) → Prop
  | [] => True
  | .offer n :: es => NoPart W n ∧ Offers W es
  | .delete :: es => Offers W es

theorem getElem?_of_take_eq {a b : List (Link K)} {r : ℕ} (he : a.take (r + 1) = b.take (r + 1)) :
    a[r]? = b[r]? := by
  have h1 : (a.take (r + 1))[r]? = a[r]? := by rw [List.getElem?_take]; simp
  have h2 : (b.take (r + 1))[r]? = b[r]? := by rw [List.getElem?_take]; simp
  rw [← h1, ← h2, he]

/-- The race takes place only at the one fork where the chains part: their links differ there. -/
theorem race_at_fork (first : K) {h n : List (Link K)} {f : ℕ} (hw : RaceWins first h n f) :
    h[f]? ≠ n[f]? := hw.2.2.2.2.1

theorem vouchedAfter_sub (v : List K) (r : K) (prev l : Link K) {x : K}
    (hx : x ∈ vouchedAfter v r prev l) : x ∈ l.devices := by
  unfold vouchedAfter at hx
  split at hx <;> (unfold vstep at hx; exact (List.mem_filter.mp hx).1)

theorem vouchedRun_sub : ∀ (v : List K) (r : K) (prev : Link K) (rest : List (Link K)) {x : K},
    x ∈ vouchedRun v r prev rest → x ∈ v ∨ ∃ p ∈ rest, x ∈ p.devices
  | _, _, _, [], _, hx => Or.inl hx
  | v, r, prev, l :: rest, x, hx => by
    rcases vouchedRun_sub _ _ _ rest hx with h | ⟨p, hp, hxp⟩
    · exact Or.inr ⟨l, List.mem_cons_self .., vouchedAfter_sub v r prev l h⟩
    · exact Or.inr ⟨p, List.mem_cons_of_mem _ hp, hxp⟩

/-- A device vouched for at `f` is a device of a link before `f`. -/
theorem vouched_sub (first : K) (h : List (Link K)) (f : ℕ) {x : K} (hx : x ∈ Vouched first h f) :
    ∃ p ∈ h.take f, x ∈ p.devices := by
  unfold Vouched at hx
  split at hx
  · simp at hx
  · rename_i l0 rest he
    rw [he]
    rcases vouchedRun_sub _ _ _ rest hx with h0 | ⟨p, hp, hxp⟩
    · exact ⟨l0, List.mem_cons_self .., h0⟩
    · exact ⟨p, List.mem_cons_of_mem _ hp, hxp⟩

/-- Backing is a key of the set signing a link of the branch or witnessing a hand-over on it. -/
theorem backed_mem : ∀ (n : List (Link K)) (v : List K), Backed n v →
    ∃ x ∈ n, x.signer ∈ v ∨ (x.handTo.isSome ∧ x.witness ∈ v)
  | [], _, hb => hb.elim
  | l :: rest, v, hb => by
    rcases hb with h | h | h
    · exact ⟨l, List.mem_cons_self .., Or.inl h⟩
    · exact ⟨l, List.mem_cons_self .., Or.inr h⟩
    · obtain ⟨x, hx, hxv⟩ := backed_mem rest _ h
      refine ⟨x, List.mem_cons_of_mem _ hx, ?_⟩
      rcases hxv with h1 | ⟨h1, h2⟩
      · exact Or.inl (by simpa using (List.mem_filter.mp h1).2)
      · exact Or.inr ⟨h1, by simpa using (List.mem_filter.mp h2).2⟩

/-- The race is won only when a device of a link before the fork, vouched for there, took part in
the new branch: signed a link of it or witnessed a hand-over on it. -/
theorem race_backed (first : K) {h n : List (Link K)} {f : ℕ} (hw : RaceWins first h n f) :
    ∃ x ∈ n.drop f, ∃ p ∈ h.take f, x.signer ∈ p.devices ∨ (x.handTo.isSome ∧ x.witness ∈ p.devices) := by
  obtain ⟨x, hx, hxv⟩ := backed_mem _ _ hw.2.2.2.2.2.2.1
  refine ⟨x, hx, ?_⟩
  rcases hxv with h1 | ⟨h1, h2⟩
  · obtain ⟨p, hp, hd⟩ := vouched_sub first h f h1; exact ⟨p, hp, Or.inl hd⟩
  · obtain ⟨p, hp, hd⟩ := vouched_sub first h f h2; exact ⟨p, hp, Or.inr ⟨h1, hd⟩⟩

/-- Removing every vouched device with the root wins nothing: a branch that no device vouched for
at the fork signed or witnessed on (the root's links, a thief's own devices) never wins the race. -/
theorem unbacked_never_wins (first : K) {h n : List (Link K)} {f : ℕ}
    (hn : ∀ x ∈ n.drop f, x.signer ∉ Vouched first h f ∧
      (x.handTo.isSome → x.witness ∉ Vouched first h f)) :
    ¬ RaceWins first h n f := by
  intro hw
  obtain ⟨x, hx, hxv⟩ := backed_mem _ _ hw.2.2.2.2.2.2.1
  rcases hxv with h1 | ⟨h1, h2⟩
  · exact (hn x hx).1 h1
  · exact (hn x hx).2 h1 h2

/-- Never rolled back: a held branch a device vouched for at the fork took part in is never
displaced by the race there, whatever the rival carries. -/
theorem backed_never_rolled_back (first : K) {h n : List (Link K)} {f : ℕ}
    (hb : Backed (h.drop f) (Vouched first h f)) : ¬ RaceWins first h n f :=
  fun hw => hw.2.2.2.2.2.2.2 hb

/-- An offer no device up to the hand-over took part in keeps the links up to it. -/
theorem step_keeps (first : K) {h : List (Link K)} {r : ℕ} {l : Link K} (hr : h[r]? = some l)
    (hs : l.handTo.isSome) (e : Event K)
    (hno : ∀ n, e = .offer n → NoPart (DevicesUpTo h r) n) :
    (step first h e).take (r + 1) = h.take (r + 1) := by
  cases e with
  | delete => rfl
  | offer n =>
    by_cases ha : Accepts first h n
    · simp only [step, ha, ite_true]
      rcases accepts_keeps first ha hr hs with he | ⟨f, hfr, hw⟩
      · exact he
      · exfalso
        obtain ⟨x, hx, p, hp, hxp⟩ := race_backed first hw
        have hpr : p ∈ h.take (r + 1) := by
          have : h.take f = (h.take (r + 1)).take f := by rw [List.take_take]; congr 1; omega
          rw [this] at hp; exact List.mem_of_mem_take hp
        have hxn : x ∈ n := List.mem_of_mem_drop hx
        rcases hxp with h1 | ⟨h1, h2⟩
        · exact (hno n rfl x hxn).1 ⟨p, hpr, h1⟩
        · exact (hno n rfl x hxn).2 h1 ⟨p, hpr, h2⟩
    · simp only [step, ha, ite_false]

/-- Once a box holds a hand-over at link `r`, every chain it holds later has the same first
`r + 1` links, whatever is offered, deleted or replayed, unless a device of the account (up to the
hand-over) took part in a rival's branch: a holder of the old key alone never displaces it. -/
theorem run_keeps_hand_over (first : K) {h : List (Link K)} {r : ℕ} {l : Link K}
    (hr : h[r]? = some l) (hs : l.handTo.isSome) (es : List (Event K))
    (hno : Offers (DevicesUpTo h r) es) :
    (run first h es).take (r + 1) = h.take (r + 1) := by
  induction es generalizing h with
  | nil => rfl
  | cons e es ih =>
    have hk := step_keeps first hr hs e (fun n he => by
      subst he; exact hno.1)
    have hr' : (step first h e)[r]? = some l := by rw [getElem?_of_take_eq hk]; exact hr
    have hW : DevicesUpTo (step first h e) r = DevicesUpTo h r := by
      funext k; unfold DevicesUpTo; rw [hk]
    have hno' : Offers (DevicesUpTo (step first h e) r) es := by
      rw [hW]; cases e with
      | offer n => exact hno.2
      | delete => exact hno
    show (run first (step first h e) es).take (r + 1) = h.take (r + 1)
    rw [ih hr' hno', hk]

/-- Linear: after a box took a hand-over at link `r`, no chain with another link at `r` (a
second hand-over by the same root included) is ever accepted, in any later state, unless a device
of the account took part in it. -/
theorem second_hand_over_refused (first : K) {h : List (Link K)} {r : ℕ} {l : Link K}
    (hr : h[r]? = some l) (hs : l.handTo.isSome) (es : List (Event K))
    (hno : Offers (DevicesUpTo h r) es) (n : List (Link K))
    (hn : n[r]? ≠ some l) (hnw : NoPart (DevicesUpTo h r) n) :
    ¬ Accepts first (run first h es) n := by
  intro ha
  have hk := run_keeps_hand_over first hr hs es hno
  have hr' : (run first h es)[r]? = some l := by rw [getElem?_of_take_eq hk]; exact hr
  have hW : DevicesUpTo (run first h es) r = DevicesUpTo h r := by
    funext k; unfold DevicesUpTo; rw [hk]
  have := step_keeps first hr' hs (.offer n) (fun m he => by
    cases he; rw [hW]; exact hnw)
  simp only [step, ha, ite_true] at this
  exact hn (by rw [getElem?_of_take_eq this]; exact hr')

/-- No two accepted successors: any two chains a box holds after it took the hand-over, by any
two orders of offers no device took part in, carry the same link at `r`. -/
theorem one_successor (first : K) {h : List (Link K)} {r : ℕ} {l : Link K}
    (hr : h[r]? = some l) (hs : l.handTo.isSome) (es fs : List (Event K))
    (hes : Offers (DevicesUpTo h r) es) (hfs : Offers (DevicesUpTo h r) fs) :
    (run first h es)[r]? = (run first h fs)[r]? := by
  rw [getElem?_of_take_eq (run_keeps_hand_over first hr hs es hes),
    getElem?_of_take_eq (run_keeps_hand_over first hr hs fs hfs)]

/-- The owner wins the race: a box holding a rival's hand-over takes the owner's valid chain that
a device vouched for at the fork took part in, when none took part in the rival's, whichever
arrived first. -/
theorem owner_wins_race (first : K) {h n : List (Link K)} (hc : ChainOk first n) {f : ℕ}
    (hw : RaceWins first h n f) : step first h (.offer n) = n := by
  have ha : Accepts first h n := ⟨hc, Or.inr (Or.inr ⟨f, hw⟩)⟩
  simp only [step, ha, ite_true]

/-- Everything else past a pin is refused: a chain a box takes that leaves its chain at or before
a hand-over it holds is taken only by the race, at the one fork where they part
(`race_at_fork`), backed by a device vouched for there (`race_backed`). -/
theorem past_pin_only_race (first : K) {h n : List (Link K)} (ha : Accepts first h n) {r : ℕ}
    {l : Link K} (hr : h[r]? = some l) (hs : l.handTo.isSome)
    (hne : n.take (r + 1) ≠ h.take (r + 1)) : ∃ f, f ≤ r ∧ RaceWins first h n f := by
  rcases accepts_keeps first ha hr hs with he | hrace
  · exact absurd he hne
  · exact hrace

/-! The old root, after its hand-over, in one valid chain. -/

theorem bump_sub (past : List K) (l : Link K) {x : K} (hx : x ∈ past) : x ∈ bump past l := by
  unfold bump; split <;> simp_all

theorem nextRoot_mem {r : K} {past : List K} (l : Link K) (hr : r ∈ past) :
    nextRoot r l ∈ bump past l := by
  unfold nextRoot bump; split <;> simp_all

/-- The root in force is always among the roots named so far. -/
theorem steps_avoid {R : K} : ∀ (r : K) (past : List K) (prev : Link K) (rest : List (Link K)),
    StepsOk r past prev rest → R ∈ past → R ≠ r → R ∉ prev.devices →
    (∀ x ∈ rest, x.signer ≠ R ∧ R ∉ x.devices) ∧ rootAfter r rest ≠ R
  | r, _, _, [], _, _, hne, _ => ⟨by simp, by simpa [rootAfter] using Ne.symm hne⟩
  | r, past, prev, x :: rest, ⟨hsig, hho, hdev, hrest⟩, hR, hne, hprev => by
    have hxs : x.signer ≠ R := by
      rcases hsig with h | h
      · rw [h]; exact Ne.symm hne
      · intro he; rw [he] at h; exact hprev h
    have hxd : R ∉ x.devices := fun h => hdev R h (bump_sub past x hR)
    have hnext : R ≠ nextRoot r x := by
      unfold nextRoot
      cases hk : x.handTo with
      | none => simpa using hne
      | some k =>
        have := (hho k hk).2.1
        simp only [Option.getD_some]
        intro he; rw [← he] at this; exact this hR
    obtain ⟨h1, h2⟩ := steps_avoid (nextRoot r x) (bump past x) x rest hrest
      (bump_sub past x hR) hnext hxd
    refine ⟨?_, by simpa [rootAfter] using h2⟩
    intro y hy
    rcases List.mem_cons.mp hy with rfl | hy
    · exact ⟨hxs, hxd⟩
    · exact h1 y hy

/-- The root in force stays among the named roots. -/
theorem steps_split : ∀ (r : K) (past : List K) (prev : Link K) (a b : List (Link K)),
    StepsOk r past prev (a ++ b) →
    StepsOk (rootAfter r a) (pastAfter past a) ((prev :: a).getLast (by simp)) b
  | _, _, _, [], _, h => by simpa [rootAfter, pastAfter] using h
  | r, past, prev, x :: a, b, ⟨_, _, _, hrest⟩ => by
    have := steps_split (nextRoot r x) (bump past x) x a b hrest
    simpa [rootAfter, pastAfter, List.getLast_cons] using this

theorem rootAfter_append (r : K) : ∀ (a b : List (Link K)),
    rootAfter r (a ++ b) = rootAfter (rootAfter r a) b
  | [], _ => rfl
  | x :: a, b => by simp only [List.cons_append, rootAfter]; exact rootAfter_append _ a b

theorem steps_root_mem : ∀ (r : K) (past : List K) (_prev : Link K) (a : List (Link K)),
    r ∈ past → rootAfter r a ∈ pastAfter past a
  | _, _, _, [], h => h
  | r, past, _, x :: a, h => steps_root_mem (nextRoot r x) (bump past x) x a (nextRoot_mem x h)

/-- In a valid chain, a hand-over at link `i` is signed by the root in force there, which signs
no link after it and is never a device of one, nor the root in force after it. -/
theorem chain_after_hand_over (first : K) {ch : List (Link K)} (hc : ChainOk first ch) {i : ℕ}
    (hi : i < ch.length) {k : K} (hk : (ch[i]).handTo = some k) :
    (ch[i]).signer = rootAt first ch i ∧
      (∀ x ∈ ch.drop (i + 1), x.signer ≠ (ch[i]).signer ∧ (ch[i]).signer ∉ x.devices) ∧
      (ch[i]).signer ∉ (ch[i]).devices ∧ rootAfter first ch ≠ (ch[i]).signer := by
  match ch, hc with
  | l0 :: rest, ⟨h0s, h0h, _, hsteps⟩ =>
    cases i with
    | zero => simp [h0h] at hk
    | succ i =>
      have hi' : i < rest.length := by simpa using hi
      have hsplit : rest = rest.take i ++ (rest[i] :: rest.drop (i + 1)) := by
        rw [List.getElem_cons_drop hi', List.take_append_drop]
      have hs := hsteps
      rw [hsplit] at hs
      have hs2 := steps_split first [first] l0 (rest.take i) _ hs
      set r := rootAfter first (rest.take i)
      set past := pastAfter [first] (rest.take i)
      set prev := (l0 :: rest.take i).getLast (by simp)
      obtain ⟨hsig, hho, hdev, hrest⟩ := hs2
      have hki : (rest[i]).handTo = some k := by simpa using hk
      obtain ⟨hsr, hkp, hkd, -⟩ := hho k hki
      have hrp : r ∈ past := steps_root_mem first [first] l0 (rest.take i) (by simp)
      have hroot : rootAt first (l0 :: rest) (i + 1) = r := by
        simp only [rootAt, List.take_succ_cons, rootAfter, nextRoot, h0h, Option.getD_none, r]
      have hR : (rest[i]).signer ∈ bump past rest[i] := by rw [hsr]; exact bump_sub past _ hrp
      have hRne : (rest[i]).signer ≠ nextRoot r rest[i] := by
        unfold nextRoot; rw [hki, hsr]; simp only [Option.getD_some]
        intro he; rw [← he] at hkp; exact hkp hrp
      have hRd : (rest[i]).signer ∉ (rest[i]).devices := fun h => hdev _ h hR
      obtain ⟨hall, hroot2⟩ := steps_avoid _ _ _ _ hrest hR hRne hRd
      refine ⟨by simp [hsr, hroot], ?_, by simpa using hRd, ?_⟩
      · intro x hx
        simpa using hall x (by simpa using hx)
      · have : rootAfter first (l0 :: rest) =
            rootAfter (nextRoot r rest[i]) (rest.drop (i + 1)) := by
          conv_lhs => rw [hsplit]
          simp only [rootAfter, nextRoot, h0h, Option.getD_none]
          rw [rootAfter_append]
          rfl
        simpa [this] using hroot2

/-- In a valid chain, no link after a hand-over is signed by the root it handed over from. -/
theorem old_root_signs_nothing_after (first : K) {ch : List (Link K)} (hc : ChainOk first ch)
    {i j : ℕ} (hij : i < j) (hj : j < ch.length) {k : K}
    (hk : (ch[i]'(by omega)).handTo = some k) :
    (ch[j]).signer ≠ (ch[i]'(by omega)).signer := by
  have := (chain_after_hand_over first hc (by omega) hk).2.1 (ch[j]) (by
    rw [List.mem_drop_iff_getElem]
    exact ⟨j - (i + 1), by omega, by congr 1; omega⟩)
  exact this.1

/-- The old root is not who the box takes records from, in any chain holding its hand-over. -/
theorem old_root_not_signer (first : K) {ch : List (Link K)} (hc : ChainOk first ch) {i : ℕ}
    (hi : i < ch.length) {k : K} (hk : (ch[i]).handTo = some k) :
    ¬ SignerOk first ch (ch[i]).signer := by
  obtain ⟨_, hall, hown, hroot⟩ := chain_after_hand_over first hc hi hk
  rintro (h | ⟨l, hl, hd⟩)
  · exact hroot h.symm
  · rw [List.getLast?_eq_getElem?] at hl
    obtain ⟨hlt, hlast⟩ := List.getElem?_eq_some_iff.mp hl
    by_cases he : ch.length - 1 = i
    · subst hlast; simp only [he] at hd; exact hown hd
    · have hmem : ch[ch.length - 1] ∈ ch.drop (i + 1) := by
        rw [List.mem_drop_iff_getElem]
        exact ⟨ch.length - 1 - (i + 1), by omega, by congr 1; omega⟩
      rw [hlast] at hmem
      exact (hall l hmem).2 hd

/-- The headline: a box held a chain with a hand-over at link `r`, from the old root `R` (who
signed it). Whatever is offered, deleted or replayed after, in any chain the box holds no link
after `r` is signed by `R`, and the box takes no record or request `R` signs. A box that missed
the hand-over is covered from the moment it takes it: `h` is whatever it holds then. -/
theorem old_root_refused (first : K) {h : List (Link K)} (hv : ChainOk first h) {r : ℕ}
    (hr : r < h.length) {k : K} (hk : (h[r]).handTo = some k) (es : List (Event K))
    (hno : Offers (DevicesUpTo h r) es) :
    let ch := run first h es
    (∀ j (hj : j < ch.length), r < j → (ch[j]).signer ≠ (h[r]).signer) ∧
      ¬ SignerOk first ch (h[r]).signer := by
  intro ch
  have hc : ChainOk first ch := run_valid first hv es
  have hs : (h[r]).handTo.isSome := by rw [hk]; rfl
  have hkeep := run_keeps_hand_over first (List.getElem?_eq_getElem hr) hs es hno
  have hr' : ch[r]? = some h[r] := by
    rw [getElem?_of_take_eq hkeep]; exact List.getElem?_eq_getElem hr
  obtain ⟨hlt, hget⟩ := List.getElem?_eq_some_iff.mp hr'
  have hk' : (ch[r]).handTo = some k := by rw [hget]; exact hk
  refine ⟨fun j hj hrj => ?_, ?_⟩
  · have := old_root_signs_nothing_after first hc hrj hj hk'
    rwa [hget] at this
  · have := old_root_not_signer first hc hlt hk'
    rwa [hget] at this

/-! The users log's anchor (docs/design/storage.md, Replacing the recovery key): a box takes an
offered chain only when its root in force is the root the users log holds for the account
(`anchor`). The users service rotates only for the root in force with a vouched witness, so a
holder of the old key alone (with keys of its own) never moves the anchor to one of its keys. -/

open Classical in
/-- What a box with the anchor takes: what it took before, and only at the anchor's root. -/
noncomputable def astep (first anchor : K) (h : List (Link K)) : Event K → List (Link K)
  | .offer n => if Accepts first h n ∧ rootAfter first n = anchor then n else h
  | .delete => h

noncomputable def arun (first anchor : K) (h : List (Link K)) : List (Event K) → List (Link K)
  | [] => h
  | e :: es => arun first anchor (astep first anchor h e) es

/-- Offers whose root in force is a key of `T`: everything a holder of the old key alone can
make, with `T` its keys (the old root included). -/
def RootsIn (first : K) (T : K → Prop) : List (Event K) → Prop
  | [] => True
  | .offer n :: es => T (rootAfter first n) ∧ RootsIn first T es
  | .delete :: es => RootsIn first T es

/-- Whatever a holder of keys `T` offers, in any order, a box whose anchor is none of them
keeps what it holds: an empty box stays empty (a made-up history from the first root is never
taken), and a held chain is never displaced, by the race or otherwise (so a stolen device's
branch rolls nothing back). -/
theorem anchored_keeps (first anchor : K) (T : K → Prop) (hT : ¬ T anchor) :
    ∀ (h : List (Link K)) (es : List (Event K)), RootsIn first T es → arun first anchor h es = h
  | _, [], _ => rfl
  | h, .offer n :: es, ⟨hn, hes⟩ => by
    have : astep first anchor h (.offer n) = h := by
      simp only [astep]
      rw [if_neg]
      rintro ⟨-, hr⟩
      exact hT (hr ▸ hn)
    simp only [arun, this]
    exact anchored_keeps first anchor T hT h es hes
  | h, .delete :: es, hes => by
    simp only [arun, astep]
    exact anchored_keeps first anchor T hT h es hes

/-- The owner's chain is taken where the race or an extension takes it, once the anchor is its
root: the anchor only narrows what a box takes. -/
theorem anchored_takes_owner (first anchor : K) {h n : List (Link K)} (ha : Accepts first h n)
    (hr : rootAfter first n = anchor) : astep first anchor h (.offer n) = n := by
  simp only [astep]
  rw [if_pos ⟨ha, hr⟩]

/-- Anything a box with the anchor takes, a box without it takes too: every theorem above about
`run` (keeping a hand-over, the old root refused, linearity) holds for it. -/
theorem anchored_within (first anchor : K) (h n : List (Link K))
    (ht : astep first anchor h (.offer n) = n) (hne : n ≠ h) : step first h (.offer n) = n := by
  simp only [astep] at ht
  split at ht
  · rename_i hc; simp only [step, hc.1, ite_true]
  · exact absurd ht.symm hne

end Storage.HandOver
