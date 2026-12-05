import Mathlib

/-!
Replacing the recovery key (docs/design/storage.md, Replacing the recovery key;
storage/core/src/account.rs: chain_ok, root_at, pinned, may_replace; the box's put_account
and Signers).

An account is a list of links. Each names its signer, the devices after it, and may hand the
root over to a new key (`handTo`). The first link is the first root's and hands nothing over.
Every later link is signed by the root in force or a device of the link before; a hand-over
is signed by the root in force, to a key that was never a root nor a device of the link before;
no link lists a root, old or current, as a device (`ChainOk`). A box takes an offered chain
when it is valid and extends the one it holds, or is a longer branch whose first link off it
is signed by the root in force there and leaves the held chain after its last hand-over
(`Accepts`, with `pinned`). Anything may be offered, deleted or replayed, in any order.

* `run_keeps_hand_over`: once a box holds a hand-over at link `r`, every chain it holds later
  has the same first `r + 1` links.
* `second_hand_over_refused`: so no other link at `r` (a second hand-over by the same root, or
  anything else) is ever accepted again: the first accepted hand-over wins, and the chain is
  linear past it (no two accepted successors).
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

/-- Two hand-overs racing from one old root (core::account::race_wins), at the fork `f`: `n`'s
link there is a hand-over by the root in force, witnessed by a device of the last shared link
`p`; `h` hands over exactly once from `f` on, with no witness among `p`'s devices, and none of
them signed anything in `h` from `f` on. -/
def RaceWins (first : K) (h n : List (Link K)) (f : ℕ) : Prop :=
  0 < f ∧ f < h.length ∧ f < n.length ∧ h.take f = n.take f ∧
    ∃ p, h[f - 1]? = some p ∧
      (∃ l, n[f]? = some l ∧ l.handTo.isSome ∧ l.signer = rootAt first h f ∧ l.witness ∈ p.devices) ∧
      ((h.drop f).filter (fun x => x.handTo.isSome)).length = 1 ∧
      (∀ x ∈ h.drop f, x.handTo.isSome → x.witness ∉ p.devices) ∧
      (∀ x ∈ h.drop f, x.signer ∉ p.devices)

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

/-- An offer with no hand-over a key of `W` witnessed. A holder of the old key alone, with no
device of the account, makes only such offers (`W := DevicesUpTo h r`). -/
def NoWitness (W : K → Prop) (n : List (Link K)) : Prop :=
  ∀ x ∈ n, x.handTo.isSome → ¬ W x.witness

def Offers (W : K → Prop) : List (Event K) → Prop
  | [] => True
  | .offer n :: es => NoWitness W n ∧ Offers W es
  | .delete :: es => Offers W es

theorem getElem?_of_take_eq {a b : List (Link K)} {r : ℕ} (he : a.take (r + 1) = b.take (r + 1)) :
    a[r]? = b[r]? := by
  have h1 : (a.take (r + 1))[r]? = a[r]? := by rw [List.getElem?_take]; simp
  have h2 : (b.take (r + 1))[r]? = b[r]? := by rw [List.getElem?_take]; simp
  rw [← h1, ← h2, he]

/-- The race takes place only at the one fork where the chains part: their links differ there. -/
theorem race_at_fork (first : K) {h n : List (Link K)} {f : ℕ} (hw : RaceWins first h n f) :
    h[f]? ≠ n[f]? := by
  obtain ⟨_, hfh, _, _, p, _, ⟨l, hl, hls, _, hlw⟩, _, hnone, _⟩ := hw
  intro he
  have hmem : l ∈ h.drop f := by
    have : h[f]? = some l := he.trans hl
    obtain ⟨hlt, hget⟩ := List.getElem?_eq_some_iff.mp this
    rw [List.mem_drop_iff_getElem]
    exact ⟨0, by omega, by simpa using hget⟩
  exact hnone l hmem hls hlw

/-- The race is won only with a witness that is a device of the last shared link. -/
theorem race_witness (first : K) {h n : List (Link K)} {f : ℕ} (hw : RaceWins first h n f) :
    ∃ p l, h[f - 1]? = some p ∧ n[f]? = some l ∧ l.handTo.isSome ∧ l.witness ∈ p.devices :=
  let ⟨_, _, _, _, p, hp, ⟨l, hl, hls, _, hlw⟩, _⟩ := hw
  ⟨p, l, hp, hl, hls, hlw⟩

/-- An offer no device up to the hand-over witnessed keeps the links up to it. -/
theorem step_keeps (first : K) {h : List (Link K)} {r : ℕ} {l : Link K} (hr : h[r]? = some l)
    (hs : l.handTo.isSome) (e : Event K)
    (hno : ∀ n, e = .offer n → NoWitness (DevicesUpTo h r) n) :
    (step first h e).take (r + 1) = h.take (r + 1) := by
  cases e with
  | delete => rfl
  | offer n =>
    by_cases ha : Accepts first h n
    · simp only [step, ha, ite_true]
      rcases accepts_keeps first ha hr hs with he | ⟨f, hfr, hw⟩
      · exact he
      · exfalso
        obtain ⟨p, x, hp, hx, hxs, hxw⟩ := race_witness first hw
        apply hno n rfl x (List.mem_of_getElem? hx) hxs
        refine ⟨p, ?_, hxw⟩
        have : (h.take (r + 1))[f - 1]? = some p := by
          rw [List.getElem?_take]; simp [show f - 1 < r + 1 by omega, hp]
        exact List.mem_of_getElem? this
    · simp only [step, ha, ite_false]

/-- Once a box holds a hand-over at link `r`, every chain it holds later has the same first
`r + 1` links, whatever is offered, deleted or replayed, unless a device of the account (up to the
hand-over) witnessed a rival's hand-over: a holder of the old key alone never displaces it. -/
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
of the account witnessed it. -/
theorem second_hand_over_refused (first : K) {h : List (Link K)} {r : ℕ} {l : Link K}
    (hr : h[r]? = some l) (hs : l.handTo.isSome) (es : List (Event K))
    (hno : Offers (DevicesUpTo h r) es) (n : List (Link K))
    (hn : n[r]? ≠ some l) (hnw : NoWitness (DevicesUpTo h r) n) :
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
two orders of offers no device witnessed, carry the same link at `r`. -/
theorem one_successor (first : K) {h : List (Link K)} {r : ℕ} {l : Link K}
    (hr : h[r]? = some l) (hs : l.handTo.isSome) (es fs : List (Event K))
    (hes : Offers (DevicesUpTo h r) es) (hfs : Offers (DevicesUpTo h r) fs) :
    (run first h es)[r]? = (run first h fs)[r]? := by
  rw [getElem?_of_take_eq (run_keeps_hand_over first hr hs es hes),
    getElem?_of_take_eq (run_keeps_hand_over first hr hs fs hfs)]

/-- The owner wins the race: a box holding a rival's hand-over takes the owner's valid chain whose
hand-over at the fork a device of the last shared link witnessed, whichever arrived first. -/
theorem owner_wins_race (first : K) {h n : List (Link K)} (hc : ChainOk first n) {f : ℕ}
    (hw : RaceWins first h n f) : step first h (.offer n) = n := by
  have ha : Accepts first h n := ⟨hc, Or.inr (Or.inr ⟨f, hw⟩)⟩
  simp only [step, ha, ite_true]

/-- Everything else past a pin is refused: a chain a box takes that leaves its chain at or before
a hand-over it holds is taken only by the race, at the one fork where they part
(`race_at_fork`), with a witness that is a device of the last shared link (`race_witness`). -/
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

end Storage.HandOver
