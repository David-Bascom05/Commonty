import Mathlib

/-!
The account chain on a box (storage/core/src/account.rs: chain_ok, may_replace; the box's
put_account in storage/net/src/server.rs).

An account is a list of links, each naming its signer and the devices after it. It is valid
(`ChainOk`) when the first link is the root's and every later one is signed by the root or a
device of the link before. A box holds one chain per owner and changes it only when offered a
valid chain that extends it, or a longer branch whose first link off it the root signed
(`Accepts`). Deletes are refused, and anything may be offered again and again, old chains
included, in any order (`Event`).

* `run_valid`: what a box holds is always a valid chain.
* `run_prefix`: with no root-signed branch accepted, what a box held is a prefix of everything
  it holds later.
* `readmit_needs_other`: in a valid chain, a device absent from a link and present at the end
  came back by a link someone else signed (the root or another device): never by its own.
* `revoked_stays_out`: so a device a box saw revoked is listed again later only if a link after
  the revoke, signed by someone other than that device, brings it back, or the owner took the
  account back with the root key. Whatever order links, deletes and replays arrive in, a
  revoked device never regains acceptance by itself.
-/

namespace Storage.AccountChain

variable {K : Type*}

structure Link (K : Type*) where
  signer : K
  devices : List K

/-- Every link after `prev` signed by the root or a device of the link before it. -/
def StepsOk (root : K) : Link K → List (Link K) → Prop
  | _, [] => True
  | prev, l :: rest => (l.signer = root ∨ l.signer ∈ prev.devices) ∧ StepsOk root l rest

def ChainOk (root : K) : List (Link K) → Prop
  | [] => False
  | l :: rest => l.signer = root ∧ StepsOk root l rest

/-- What a box takes in place of the chain `h` it holds (core::account::may_replace). -/
def Accepts (root : K) (h n : List (Link K)) : Prop :=
  ChainOk root n ∧
    (h <+: n ∨
      ∃ f, f < h.length ∧ f < n.length ∧ h.take f = n.take f ∧ h[f]? ≠ n[f]? ∧
        (∃ l, n[f]? = some l ∧ l.signer = root) ∧ h.length < n.length)

inductive Event (K : Type*) where
  | offer (n : List (Link K))
  | delete

open Classical in
noncomputable def step (root : K) (h : List (Link K)) : Event K → List (Link K)
  | .offer n => if Accepts root h n then n else h
  | .delete => h

noncomputable def run (root : K) (h : List (Link K)) : List (Event K) → List (Link K)
  | [] => h
  | e :: es => run root (step root h e) es

theorem step_valid (root : K) {h : List (Link K)} (hv : ChainOk root h) (e : Event K) :
    ChainOk root (step root h e) := by
  cases e with
  | offer n =>
    by_cases ha : Accepts root h n
    · simp only [step, ha, ite_true]; exact ha.1
    · simp only [step, ha, ite_false]; exact hv
  | delete => exact hv

theorem run_valid (root : K) {h : List (Link K)} (hv : ChainOk root h) (es : List (Event K)) :
    ChainOk root (run root h es) := by
  induction es generalizing h with
  | nil => exact hv
  | cons e es ih => exact ih (step_valid root hv e)

/-- An accepted offer that is not an extension: the root took the account back. -/
def Forked (root : K) (h n : List (Link K)) : Prop := Accepts root h n ∧ ¬ h <+: n

/-- No accepted root branch anywhere in the run. -/
noncomputable def NoFork (root : K) : List (Link K) → List (Event K) → Prop
  | _, [] => True
  | h, e :: es =>
    (∀ n, e = .offer n → ¬ Forked root h n) ∧ NoFork root (step root h e) es

theorem step_prefix (root : K) {h : List (Link K)} {e : Event K}
    (hno : ∀ n, e = .offer n → ¬ Forked root h n) : h <+: step root h e := by
  cases e with
  | delete => exact List.prefix_refl h
  | offer n =>
    by_cases ha : Accepts root h n
    · simp only [step, ha, ite_true]
      by_contra hp
      exact hno n rfl ⟨ha, hp⟩
    · simp only [step, ha, ite_false]; exact List.prefix_refl h

theorem run_prefix (root : K) (h : List (Link K)) (es : List (Event K))
    (hno : NoFork root h es) : h <+: run root h es := by
  induction es generalizing h with
  | nil => exact List.prefix_refl h
  | cons e es ih =>
    exact (step_prefix root hno.1).trans (ih _ hno.2)

/-- A root branch is signed by the root where it leaves the chain the box held. -/
theorem fork_by_root (root : K) {h n : List (Link K)} (hf : Forked root h n) :
    ∃ f l, h.take f = n.take f ∧ n[f]? = some l ∧ l.signer = root := by
  rcases hf.1.2 with hp | ⟨f, _, _, ht, _, ⟨l, hl, hs⟩, _⟩
  · exact absurd hp hf.2
  · exact ⟨f, l, ht, hl, hs⟩

theorem stepsOk_get (root : K) :
    ∀ (prev : Link K) (rest : List (Link K)), StepsOk root prev rest →
      ∀ i (hi : i < rest.length),
        (rest[i]).signer = root ∨
          (rest[i]).signer ∈ ((prev :: rest)[i]'(by simp; omega)).devices
  | _, [], _, i, hi => by simp at hi
  | prev, l :: rest, ⟨h1, h2⟩, 0, _ => by simpa using h1
  | _, l :: rest, ⟨_, h2⟩, i + 1, hi => by
    have := stepsOk_get root l rest h2 i (by simpa using hi)
    simpa using this

/-- In a valid chain, every link after the first is signed by the root or by a device of the
link before it. -/
theorem chain_signer (root : K) {ch : List (Link K)} (hc : ChainOk root ch) :
    ∀ i (hi : i + 1 < ch.length),
      (ch[i + 1]).signer = root ∨ (ch[i + 1]).signer ∈ (ch[i]).devices := by
  match ch, hc with
  | l :: rest, ⟨_, hs⟩ =>
    intro i hi
    have := stepsOk_get root l rest hs i (by simp at hi; omega)
    simpa using this

/-- A device absent from link `j` and present in link `k > j` came back at some link in
between, which someone other than the device signed. -/
theorem readmit_needs_other (root : K) {ch : List (Link K)} (hc : ChainOk root ch) (d : K)
    (hd : d ≠ root) :
    ∀ n j (hj : j < ch.length) (hk : j + n < ch.length),
      d ∉ (ch[j]).devices → d ∈ (ch[j + n]).devices →
      ∃ i, j < i ∧ ∃ (hi : i < ch.length), d ∉ (ch[i - 1]).devices ∧ d ∈ (ch[i]).devices ∧
        (ch[i]).signer ≠ d := by
  intro n
  induction n with
  | zero => intro j _ _ h1 h2; exact absurd h2 h1
  | succ n ih =>
    intro j hj hk h1 h2
    by_cases hn : d ∈ (ch[j + 1]).devices
    · refine ⟨j + 1, by omega, by omega, by simpa using h1, hn, ?_⟩
      rcases chain_signer root hc j (by omega) with hs | hs
      · rw [hs]; exact Ne.symm hd
      · intro he; rw [he] at hs; exact h1 hs
    · obtain ⟨i, hji, hi, r⟩ := ih (j + 1) (by omega) (by omega) hn
        (by simpa [Nat.add_assoc, Nat.add_comm 1 n] using h2)
      exact ⟨i, by omega, hi, r⟩

/-- The headline (security review, 2026-12-03): a box held a chain in which device `d` was
revoked at link `j`. Later, whatever was offered, deleted or replayed, if the box lists `d`
again, then either a link after `j` signed by someone other than `d` brought it back, or the
owner took the account back with the root key. -/
theorem revoked_stays_out (root : K) {h : List (Link K)} (hv : ChainOk root h) (d : K)
    (hd : d ≠ root) {j : ℕ} (hj : j < h.length) (hrev : d ∉ (h[j]).devices)
    (es : List (Event K)) (hno : NoFork root h es) {ch : List (Link K)}
    (hch : ch = run root h es) {l : Link K} (hl : ch.getLast? = some l) (hdl : d ∈ l.devices) :
    ∃ i, j < i ∧ ∃ (hi : i < ch.length), d ∉ (ch[i - 1]).devices ∧ d ∈ (ch[i]).devices ∧
      (ch[i]).signer ≠ d := by
  have hc : ChainOk root ch := hch ▸ run_valid root hv es
  have hp : h <+: ch := hch ▸ run_prefix root h es hno
  have hlen : h.length ≤ ch.length := hp.length_le
  have hcj : ch[j]'(by omega) = h[j] := (List.IsPrefix.getElem hp hj).symm
  rw [List.getLast?_eq_getElem?] at hl
  obtain ⟨hlt, hlast⟩ := List.getElem?_eq_some_iff.mp hl
  exact readmit_needs_other root hc d hd (ch.length - 1 - j) j (by omega) (by omega)
    (by rw [hcj]; exact hrev) (by
      have : j + (ch.length - 1 - j) = ch.length - 1 := by omega
      simp only [this, hlast]; exact hdl)

/-! A device: it knows its owner's root key from how it was set up (init, the recovery key, a
join answer), starts with no chain or one of its owner's, and takes an offered chain only when
it is valid for that root and, once it holds one, by the boxes' rule (`DeviceTakes`; the
code's `account::newer`). Whatever boxes offer, in any order, it only ever holds chains rooted
at its own owner. -/

/-- What a device takes in place of the chain `h` it holds, its owner's root being `root`. -/
def DeviceTakes (root : K) (h n : List (Link K)) : Prop :=
  if h = [] then ChainOk root n else Accepts root h n

open Classical in
noncomputable def deviceStep (root : K) (h n : List (Link K)) : List (Link K) :=
  if DeviceTakes root h n then n else h

noncomputable def deviceRun (root : K) (h : List (Link K)) : List (List (Link K)) → List (Link K)
  | [] => h
  | n :: ns => deviceRun root (deviceStep root h n) ns

/-- Rooted at `root`: no chain yet, or a valid one whose first link `root` signed. -/
def Rooted (root : K) (h : List (Link K)) : Prop := h = [] ∨ ChainOk root h

theorem deviceStep_rooted (root : K) {h : List (Link K)} (hr : Rooted root h)
    (n : List (Link K)) : Rooted root (deviceStep root h n) := by
  unfold deviceStep
  by_cases ht : DeviceTakes root h n
  · simp only [ht, ite_true]
    right
    unfold DeviceTakes at ht
    split at ht
    · exact ht
    · exact ht.1
  · simp only [ht, ite_false]; exact hr

/-- A device only ever holds chains rooted at its own owner, whatever chains of other owners
(valid for them) or made-up ones boxes serve, in any order. -/
theorem device_holds_own_owner (root : K) {h : List (Link K)} (hr : Rooted root h)
    (offers : List (List (Link K))) : Rooted root (deviceRun root h offers) := by
  induction offers generalizing h with
  | nil => exact hr
  | cons n ns ih => exact ih (deviceStep_rooted root hr n)

/-- So a chain rooted at another owner's key is never what a device holds, unless the two
roots are one. -/
theorem device_never_holds_another_owners (root other : K) (hne : other ≠ root)
    {h : List (Link K)} (hr : Rooted root h) (offers : List (List (Link K)))
    (l : Link K) (rest : List (Link K)) (hl : deviceRun root h offers = l :: rest) :
    l.signer ≠ other := by
  have := device_holds_own_owner root hr offers
  rw [hl] at this
  rcases this with h0 | ⟨hs, _⟩
  · exact absurd h0 (List.cons_ne_nil _ _)
  · rw [hs]; exact Ne.symm hne

end Storage.AccountChain
