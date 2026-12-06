import Mathlib

/-!
Ways in (accounts.md, Signing in and Losing things; `accounts-core`'s `signin.rs`).

An account in the names log is a key: the key its invite named (the rules would also take the
fleet's key itself, which the Worker and clients refuse: it only signs the first invite). At
sign-up it registers its root (the storage owner key, held by the recovery key) and a first
way in; ways already in add and remove others. Once registered the account speaks only through
its root or a listed way (`SpeakerOk`, the Rust `speaker_ok`), which every names-log entry and
every later sign-in step must pass. The names log is abstracted to the keys it names (owner,
invited, asked for, accounts) and its accounts: invites and claims of keys in use are refused
(`check_entry`), as the Rust does.

Adversary: any events in any order, any signer; a step adding a key carries `proven`, whether
that key co-signed it (a signature the caller checks; unforgeability is the hypothesis that
`proven` is true only when it did).

* `speaks_for_one`: every key speaks for at most one account (c).
* `removed_never_speaks`, `revoked_entries_refused`: a removed way never speaks for its account
  again, so nothing it signs is taken in again, in any later state (d).
* `invite_key_silent`: once an account is registered with a root other than its own key, that
  key (the emailed invite's) no longer speaks for it (e).
* `revoke_succeeds`: a revoke of a listed way, by the root or another listed way with a fresh
  sequence number, is always taken, whatever the account's size (g). Vouched ways are left out
  here: the root or an unvouched way removing a vouched way first only asks and waits a week
  (`Accounts.Vouched`).
* `added_keys_proven`: a key becomes a way only through a step it co-signed, and only if no
  account uses it and the names log does not name it (h).
* `only_own_ways_change`: an account's ways change only through its own key (registering) or
  its root or a listed way; item 3 for sign-in.
-/

set_option linter.unusedSectionVars false

namespace Accounts.SignIn

def maxWays : ℕ := 32
def maxKeys : ℕ := 256

structure Reg (Key : Type) where
  account : Key
  root : Key
  ways : List Key
  removed : List Key
  last : ℕ

structure S (Key : Type) where
  /-- keys the names log names: the owner, invited, asked for, accounts -/
  named : Set Key
  accts : Set Key
  regs : Key → Option (Reg Key)

inductive Ev (Key : Type) where
  /-- an invite or an invite request for `k` -/
  | invite (k : Key)
  /-- `k` claims a name -/
  | claim (k : Key)
  | register (a by_ root w : Key) (proven : Bool)
  | add (a by_ w : Key) (seq : ℕ) (proven : Bool)
  | remove (a by_ k : Key) (seq : ℕ)

variable {Key : Type} [DecidableEq Key]

open Classical

def Speaks (r : Reg Key) (k : Key) : Prop := k = r.root ∨ k ∈ r.ways

def Uses (r : Reg Key) (k : Key) : Prop := k = r.account ∨ Speaks r k ∨ k ∈ r.removed

def Taken (s : S Key) (k : Key) : Prop := ∃ a r, s.regs a = some r ∧ Uses r k

def SpeakerOk (s : S Key) (a by_ : Key) : Prop :=
  match s.regs a with
  | some r => Speaks r by_
  | none => by_ = a

def FreeWay (s : S Key) (k : Key) : Prop := ¬ Taken s k ∧ k ∉ s.named

def Allowed (s : S Key) : Ev Key → Prop
  | .invite k => ¬ Taken s k ∧ k ∉ s.accts
  | .claim k => k ∈ s.named ∧ k ∉ s.accts ∧ ¬ Taken s k
  | .register a b root w p => a ∈ s.accts ∧ s.regs a = none ∧ b = a ∧ p = true ∧
      root ≠ w ∧ FreeWay s w ∧ (root = a ∨ FreeWay s root)
  | .add a b w q p => ∃ r, s.regs a = some r ∧ r.last < q ∧ Speaks r b ∧ p = true ∧ FreeWay s w ∧
      r.ways.length < maxWays ∧ r.ways.length + r.removed.length < maxKeys
  | .remove a b k q => ∃ r, s.regs a = some r ∧ r.last < q ∧ Speaks r b ∧ k ∈ r.ways ∧ k ≠ b

@[simp] def Reg.addWay (r : Reg Key) (w : Key) (q : ℕ) : Reg Key := { r with ways := r.ways ++ [w], last := q }

@[simp] def Reg.dropWay (r : Reg Key) (k : Key) (q : ℕ) : Reg Key :=
  { r with ways := r.ways.filter (· ≠ k), removed := r.removed ++ [k], last := q }

def effect (s : S Key) : Ev Key → S Key
  | .invite k => { s with named := insert k s.named }
  | .claim k => { s with accts := insert k s.accts }
  | .register a _ root w _ => { s with regs := Function.update s.regs a (some ⟨a, root, [w], [], 0⟩) }
  | .add a _ w q _ => { s with regs := Function.update s.regs a ((s.regs a).map (·.addWay w q)) }
  | .remove a _ k q => { s with regs := Function.update s.regs a ((s.regs a).map (·.dropWay k q)) }

noncomputable def step (s : S Key) (e : Ev Key) : S Key := if Allowed s e then effect s e else s

noncomputable def run (s : S Key) (es : List (Ev Key)) : S Key := es.foldl step s

/-- The fleet's key named; nothing registered. -/
def init (o : Key) : S Key := ⟨{o}, ∅, fun _ => none⟩

/-! ## The invariant -/

structure Inv (s : S Key) : Prop where
  acct : ∀ a r, s.regs a = some r → r.account = a ∧ a ∈ s.accts
  accts_named : s.accts ⊆ s.named
  /-- no key is used by two registrations -/
  apart : ∀ a b ra rb k, s.regs a = some ra → s.regs b = some rb → Uses ra k → Uses rb k → a = b
  /-- ways, removed ways and any root but the account's own are never named -/
  unnamed : ∀ a r, s.regs a = some r →
    (∀ k ∈ r.ways, k ∉ s.named) ∧ (∀ k ∈ r.removed, k ∉ s.named) ∧ (r.root = a ∨ r.root ∉ s.named)
  /-- a removed way is neither listed nor the root, and the root is not listed -/
  gone : ∀ a r, s.regs a = some r → (∀ k ∈ r.removed, k ∉ r.ways ∧ k ≠ r.root) ∧ r.root ∉ r.ways

theorem inv_init (o : Key) : Inv (init o) where
  acct := by simp [init]
  accts_named := by simp [init]
  apart := by simp [init]
  unnamed := by simp [init]
  gone := by simp [init]

theorem taken_of {s : S Key} {a : Key} {r : Reg Key} (h : s.regs a = some r) {k : Key}
    (hk : Uses r k) : Taken s k := ⟨a, r, h, hk⟩

theorem step_inv {s : S Key} (hi : Inv s) (e : Ev Key) : Inv (step s e) := by
  unfold step; split
  · rename_i hal
    cases e with
    | invite k =>
        obtain ⟨hnt, -⟩ := hal
        refine ⟨hi.acct, fun x hx => Set.mem_insert_of_mem _ (hi.accts_named hx), hi.apart,
          fun a r hr => ?_, hi.gone⟩
        obtain ⟨h1, h2, h3⟩ := hi.unnamed a r hr
        refine ⟨fun x hx hn => ?_, fun x hx hn => ?_, ?_⟩
        · rcases Set.mem_insert_iff.1 hn with rfl | hn
          · exact hnt (taken_of hr (Or.inr (Or.inl (Or.inr hx))))
          · exact h1 x hx hn
        · rcases Set.mem_insert_iff.1 hn with rfl | hn
          · exact hnt (taken_of hr (Or.inr (Or.inr hx)))
          · exact h2 x hx hn
        · rcases h3 with h3 | h3
          · exact Or.inl h3
          · refine Or.inr fun hn => ?_
            rcases Set.mem_insert_iff.1 hn with h | hn
            · exact hnt (h ▸ taken_of hr (Or.inr (Or.inl (Or.inl rfl))))
            · exact h3 hn
    | claim k =>
        obtain ⟨hn, -, -⟩ := hal
        refine ⟨fun a r hr => ⟨(hi.acct a r hr).1, Set.mem_insert_of_mem _ (hi.acct a r hr).2⟩,
          fun x hx => ?_, hi.apart, hi.unnamed, hi.gone⟩
        rcases Set.mem_insert_iff.1 hx with rfl | hx
        · exact hn
        · exact hi.accts_named hx
    | register a b root w p =>
        obtain ⟨ha, hnone, -, -, hrw, ⟨hwt, hwn⟩, hroot⟩ := hal
        -- the account's key is used by no registration
        have hat : ¬ Taken s a := by
          rintro ⟨b', rb, hb, hu⟩
          obtain ⟨hrb, -⟩ := hi.acct b' rb hb
          obtain ⟨hu1, hu2, hu3⟩ := hi.unnamed b' rb hb
          have han : a ∈ s.named := hi.accts_named ha
          rcases hu with h | (h | h) | h
          · have : b' = a := (h.trans hrb).symm
            rw [this, hnone] at hb; exact absurd hb (by simp)
          · rcases hu3 with h3 | h3
            · have : b' = a := (h.trans h3).symm
              rw [this, hnone] at hb; exact absurd hb (by simp)
            · exact h3 (by rw [← h]; exact han)
          · exact hu1 a h han
          · exact hu2 a h han
        have hroot_t : ¬ Taken s root := by
          rcases hroot with rfl | ⟨h, -⟩
          · exact hat
          · exact h
        have newuses : ∀ k, Uses (⟨a, root, [w], [], 0⟩ : Reg Key) k → ¬ Taken s k := by
          rintro k (rfl | ⟨rfl | hk⟩ | hk)
          · exact hat
          · exact hroot_t
          · simp at hk; subst hk; exact hwt
          · simp at hk
        refine ⟨fun x r hr => ?_, hi.accts_named, fun x y rx ry k hx hy ux uy => ?_,
          fun x r hr => ?_, fun x r hr => ?_⟩
        · simp only [effect] at hr
          by_cases hxa : x = a
          · subst hxa; simp at hr; subst hr; exact ⟨rfl, ha⟩
          · rw [Function.update_of_ne hxa] at hr; exact hi.acct x r hr
        · simp only [effect] at hx hy
          by_cases hxa : x = a <;> by_cases hya : y = a
          · rw [hxa, hya]
          · subst hxa; simp at hx; subst hx
            rw [Function.update_of_ne hya] at hy; exact absurd (taken_of hy uy) (newuses k ux)
          · subst hya; simp at hy; subst hy
            rw [Function.update_of_ne hxa] at hx; exact absurd (taken_of hx ux) (newuses k uy)
          · rw [Function.update_of_ne hxa] at hx; rw [Function.update_of_ne hya] at hy
            exact hi.apart x y rx ry k hx hy ux uy
        · simp only [effect] at hr ⊢
          by_cases hxa : x = a
          · subst hxa; simp at hr; subst hr
            refine ⟨by simpa using hwn, by simp, ?_⟩
            rcases hroot with h | ⟨-, h⟩
            · exact Or.inl h
            · exact Or.inr h
          · rw [Function.update_of_ne hxa] at hr; exact hi.unnamed x r hr
        · simp only [effect] at hr
          by_cases hxa : x = a
          · subst hxa; simp at hr; subst hr; simpa using hrw
          · rw [Function.update_of_ne hxa] at hr; exact hi.gone x r hr
    | add a b w q p =>
        obtain ⟨r0, hr0, -, -, -, ⟨hwt, hwn⟩, -, -⟩ := hal
        have look : ∀ x r, (effect s (.add a b w q p)).regs x = some r →
            (x = a ∧ r = r0.addWay w q) ∨ (x ≠ a ∧ s.regs x = some r) := by
          intro x r hr
          simp only [effect] at hr
          by_cases hxa : x = a
          · subst hxa; simp [hr0] at hr; exact Or.inl ⟨rfl, hr.symm⟩
          · rw [Function.update_of_ne hxa] at hr; exact Or.inr ⟨hxa, hr⟩
        have uses_new : ∀ k, Uses (r0.addWay w q) k →
            Uses r0 k ∨ k = w := by
          rintro k (h | ⟨h | h⟩ | h)
          · exact Or.inl (Or.inl h)
          · exact Or.inl (Or.inr (Or.inl (Or.inl h)))
          · simp at h; rcases h with h | h
            · exact Or.inl (Or.inr (Or.inl (Or.inr h)))
            · exact Or.inr h
          · exact Or.inl (Or.inr (Or.inr h))
        refine ⟨fun x r hr => ?_, hi.accts_named, fun x y rx ry k hx hy ux uy => ?_,
          fun x r hr => ?_, fun x r hr => ?_⟩
        · rcases look x r hr with ⟨rfl, rfl⟩ | ⟨-, h⟩
          · exact hi.acct x r0 hr0
          · exact hi.acct x r h
        · rcases look x rx hx with ⟨rfl, rfl⟩ | ⟨hxa, hx'⟩ <;>
            rcases look y ry hy with ⟨rfl, rfl⟩ | ⟨hya, hy'⟩
          · rfl
          · rcases uses_new k ux with h | rfl
            · exact hi.apart _ y _ ry k hr0 hy' h uy
            · exact absurd (taken_of hy' uy) hwt
          · rcases uses_new k uy with h | rfl
            · exact hi.apart x _ rx _ k hx' hr0 ux h
            · exact absurd (taken_of hx' ux) hwt
          · exact hi.apart x y rx ry k hx' hy' ux uy
        · rcases look x r hr with ⟨rfl, rfl⟩ | ⟨-, h⟩
          · obtain ⟨h1, h2, h3⟩ := hi.unnamed x r0 hr0
            refine ⟨fun k hk => ?_, h2, h3⟩
            simp at hk; rcases hk with hk | rfl
            · exact h1 k hk
            · exact hwn
          · exact hi.unnamed x r h
        · rcases look x r hr with ⟨rfl, rfl⟩ | ⟨-, h⟩
          · obtain ⟨h1, h2⟩ := hi.gone x r0 hr0
            refine ⟨fun k hk => ⟨?_, (h1 k hk).2⟩, ?_⟩
            · simp only [Reg.addWay, List.mem_append, List.mem_singleton, not_or]
              exact ⟨(h1 k hk).1, fun e => hwt (e ▸ taken_of hr0 (Or.inr (Or.inr hk)))⟩
            · simp only [Reg.addWay, List.mem_append, List.mem_singleton, not_or]
              exact ⟨h2, fun e => hwt (e ▸ taken_of hr0 (Or.inr (Or.inl (Or.inl rfl))))⟩
          · exact hi.gone x r h
    | remove a b k q =>
        obtain ⟨r0, hr0, -, -, hk, -⟩ := hal
        have look : ∀ x r, (effect s (.remove a b k q)).regs x = some r →
            (x = a ∧ r = r0.dropWay k q) ∨ (x ≠ a ∧ s.regs x = some r) := by
          intro x r hr
          simp only [effect] at hr
          by_cases hxa : x = a
          · subst hxa; simp [hr0] at hr; exact Or.inl ⟨rfl, hr.symm⟩
          · rw [Function.update_of_ne hxa] at hr; exact Or.inr ⟨hxa, hr⟩
        have uses_new : ∀ x, Uses (r0.dropWay k q) x → Uses r0 x := by
          rintro x (h | ⟨h | h⟩ | h)
          · exact Or.inl h
          · exact Or.inr (Or.inl (Or.inl h))
          · exact Or.inr (Or.inl (Or.inr (List.mem_of_mem_filter h)))
          · simp at h; rcases h with h | rfl
            · exact Or.inr (Or.inr h)
            · exact Or.inr (Or.inl (Or.inr hk))
        refine ⟨fun x r hr => ?_, hi.accts_named, fun x y rx ry z hx hy ux uy => ?_,
          fun x r hr => ?_, fun x r hr => ?_⟩
        · rcases look x r hr with ⟨rfl, rfl⟩ | ⟨-, h⟩
          · exact hi.acct x r0 hr0
          · exact hi.acct x r h
        · rcases look x rx hx with ⟨rfl, rfl⟩ | ⟨hxa, hx'⟩ <;>
            rcases look y ry hy with ⟨rfl, rfl⟩ | ⟨hya, hy'⟩
          · rfl
          · exact hi.apart _ y _ ry z hr0 hy' (uses_new z ux) uy
          · exact hi.apart x _ rx _ z hx' hr0 ux (uses_new z uy)
          · exact hi.apart x y rx ry z hx' hy' ux uy
        · rcases look x r hr with ⟨rfl, rfl⟩ | ⟨-, h⟩
          · obtain ⟨h1, h2, h3⟩ := hi.unnamed x r0 hr0
            refine ⟨fun z hz => h1 z (List.mem_of_mem_filter hz), fun z hz => ?_, h3⟩
            simp at hz; rcases hz with hz | rfl
            · exact h2 z hz
            · exact h1 z hk
          · exact hi.unnamed x r h
        · rcases look x r hr with ⟨rfl, rfl⟩ | ⟨-, h⟩
          · obtain ⟨h1, h2⟩ := hi.gone x r0 hr0
            refine ⟨fun z hz => ?_, fun hm => h2 (List.mem_of_mem_filter hm)⟩
            simp at hz; rcases hz with hz | rfl
            · exact ⟨fun hm => (h1 z hz).1 (List.mem_of_mem_filter hm), (h1 z hz).2⟩
            · refine ⟨fun hm => ?_, fun e => h2 (e ▸ hk)⟩
              simp at hm
          · exact hi.gone x r h
  · exact hi

theorem run_inv {s : S Key} (hi : Inv s) (es : List (Ev Key)) : Inv (run s es) := by
  induction es generalizing s with
  | nil => exact hi
  | cons e es ih => exact ih (step_inv hi e)

theorem reachable_inv (o : Key) (es : List (Ev Key)) : Inv (run (init o) es) :=
  run_inv (inv_init o) es

/-! ## (c) Every key speaks for at most one account -/

theorem speaks_for_one {s : S Key} (hi : Inv s) {a b k : Key} (ha : a ∈ s.accts) (hb : b ∈ s.accts)
    (hka : SpeakerOk s a k) (hkb : SpeakerOk s b k) : a = b := by
  -- a registered account's root or way is the account itself or nobody's name
  have reg_vs_plain : ∀ x y r, s.regs x = some r → s.regs y = none → y ∈ s.accts →
      Speaks r y → x = y := by
    intro x y r hr hy hyacc hs
    obtain ⟨hra, -⟩ := hi.acct x r hr
    obtain ⟨h1, -, h3⟩ := hi.unnamed x r hr
    rcases hs with h | h
    · rcases h3 with h3 | h3
      · rw [← h3, ← h]
      · exact absurd (h ▸ hi.accts_named hyacc) h3
    · exact absurd (hi.accts_named hyacc) (h1 y h)
  unfold SpeakerOk at hka hkb
  cases hra : s.regs a with
  | some ra =>
      simp only [hra] at hka
      cases hrb : s.regs b with
      | some rb =>
          simp only [hrb] at hkb
          exact hi.apart a b ra rb k hra hrb (Or.inr (Or.inl hka)) (Or.inr (Or.inl hkb))
      | none =>
          simp only [hrb] at hkb
          subst hkb
          exact reg_vs_plain a k ra hra hrb hb hka
  | none =>
      simp only [hra] at hka
      subst hka
      cases hrb : s.regs b with
      | some rb =>
          simp only [hrb] at hkb
          exact (reg_vs_plain b k rb hrb hra ha hkb).symm
      | none =>
          simp only [hrb] at hkb
          first | exact hkb | exact hkb.symm

theorem speaks_for_one_reachable (o : Key) (es : List (Ev Key)) {a b k : Key}
    (ha : a ∈ (run (init o) es).accts) (hb : b ∈ (run (init o) es).accts)
    (hka : SpeakerOk (run (init o) es) a k) (hkb : SpeakerOk (run (init o) es) b k) : a = b :=
  speaks_for_one (reachable_inv o es) ha hb hka hkb

/-! ## (d) A removed way never speaks again -/

def RemovedFrom (s : S Key) (a k : Key) : Prop := ∃ r, s.regs a = some r ∧ k ∈ r.removed

theorem step_removed {s : S Key} {a k : Key} (h : RemovedFrom s a k) (e : Ev Key) :
    RemovedFrom (step s e) a k := by
  obtain ⟨r, hr, hk⟩ := h
  unfold step; split
  · rename_i hal
    cases e with
    | invite _ => exact ⟨r, hr, hk⟩
    | claim _ => exact ⟨r, hr, hk⟩
    | register x _ _ _ _ =>
        obtain ⟨-, hnone, -⟩ := hal
        have hxa : a ≠ x := fun e => by rw [e, hnone] at hr; simp at hr
        exact ⟨r, by simp only [effect]; rw [Function.update_of_ne hxa]; exact hr, hk⟩
    | add x _ w q _ =>
        by_cases hxa : a = x
        · subst hxa; exact ⟨r.addWay w q, by simp [effect, hr], by simp [hk]⟩
        · exact ⟨r, by simp only [effect]; rw [Function.update_of_ne hxa]; exact hr, hk⟩
    | remove x _ z q =>
        by_cases hxa : a = x
        · subst hxa; exact ⟨r.dropWay z q, by simp [effect, hr], by simp [hk]⟩
        · exact ⟨r, by simp only [effect]; rw [Function.update_of_ne hxa]; exact hr, hk⟩
  · exact ⟨r, hr, hk⟩

theorem run_removed {s : S Key} {a k : Key} (h : RemovedFrom s a k) (es : List (Ev Key)) :
    RemovedFrom (run s es) a k := by
  induction es generalizing s with
  | nil => exact h
  | cons e es ih => exact ih (step_removed h e)

theorem removed_not_speaker {s : S Key} (hi : Inv s) {a k : Key} (h : RemovedFrom s a k) :
    ¬ SpeakerOk s a k := by
  obtain ⟨r, hr, hk⟩ := h
  unfold SpeakerOk; rw [hr]
  rintro (h | h)
  · exact ((hi.gone a r hr).1 k hk).2 h
  · exact ((hi.gone a r hr).1 k hk).1 h

/-- After a way is removed from an account, in every later state it does not speak for it. -/
theorem removed_never_speaks (o : Key) (es later : List (Ev Key)) {a k : Key}
    (h : RemovedFrom (run (init o) es) a k) : ¬ SpeakerOk (run (init o) (es ++ later)) a k := by
  have hi := reachable_inv o (es ++ later)
  rw [run, List.foldl_append] at hi ⊢
  exact removed_not_speaker hi (run_removed h later)

/-- A names-log entry signed as `a` by `by_` is taken in only when `SpeakerOk` (the Rust
`check_entry`, before `log::check`): one a removed way signs is refused in every later state. -/
theorem revoked_entries_refused (o : Key) (es later : List (Ev Key)) {a k : Key}
    (h : RemovedFrom (run (init o) es) a k) :
    ¬ SpeakerOk (run (init o) (es ++ later)) a k :=
  removed_never_speaks o es later h

/-! ## (e) The emailed invite key dies at sign-up -/

theorem invite_key_silent {s : S Key} (hi : Inv s) {a : Key} {r : Reg Key}
    (hr : s.regs a = some r) (hroot : r.root ≠ a) : ¬ SpeakerOk s a a := by
  unfold SpeakerOk; rw [hr]
  rintro (h | h)
  · exact hroot h.symm
  · exact (hi.unnamed a r hr).1 a h (hi.accts_named (hi.acct a r hr).2)

/-- A registration stays, with the same root. -/
theorem step_reg {s : S Key} {a : Key} {r : Reg Key} (hr : s.regs a = some r) (e : Ev Key) :
    ∃ r', (step s e).regs a = some r' ∧ r'.root = r.root := by
  unfold step; split
  · rename_i hal
    cases e with
    | invite _ => exact ⟨r, hr, rfl⟩
    | claim _ => exact ⟨r, hr, rfl⟩
    | register x _ _ _ _ =>
        obtain ⟨-, hnone, -⟩ := hal
        have hxa : a ≠ x := fun e => by rw [e, hnone] at hr; simp at hr
        exact ⟨r, by simp only [effect]; rw [Function.update_of_ne hxa]; exact hr, rfl⟩
    | add x _ w q _ =>
        by_cases hxa : a = x
        · subst hxa; exact ⟨r.addWay w q, by simp [effect, hr], rfl⟩
        · exact ⟨r, by simp only [effect]; rw [Function.update_of_ne hxa]; exact hr, rfl⟩
    | remove x _ z q =>
        by_cases hxa : a = x
        · subst hxa; exact ⟨r.dropWay z q, by simp [effect, hr], rfl⟩
        · exact ⟨r, by simp only [effect]; rw [Function.update_of_ne hxa]; exact hr, rfl⟩
  · exact ⟨r, hr, rfl⟩

theorem run_reg {s : S Key} {a : Key} {r : Reg Key} (hr : s.regs a = some r)
    (l : List (Ev Key)) : ∃ r', (l.foldl step s).regs a = some r' ∧ r'.root = r.root := by
  induction l generalizing s r with
  | nil => exact ⟨r, hr, rfl⟩
  | cons e l ih =>
      obtain ⟨r1, h1, h2⟩ := step_reg hr e
      obtain ⟨r2, h3, h4⟩ := ih h1
      exact ⟨r2, h3, h4.trans h2⟩

/-- Once registered with a root other than its own key, an account's own key (the invite's)
never speaks for it again. -/
theorem invite_key_silent_forever (o : Key) (es later : List (Ev Key)) {a : Key} {r : Reg Key}
    (hr : (run (init o) es).regs a = some r) (hroot : r.root ≠ a) :
    ¬ SpeakerOk (run (init o) (es ++ later)) a a := by
  have hi := reachable_inv o (es ++ later)
  rw [run, List.foldl_append] at hi ⊢
  obtain ⟨r', h1, h2⟩ := run_reg hr later
  exact invite_key_silent hi h1 (h2 ▸ hroot)

/-! ## (g) A revoke is never refused for room -/

/-- A revoke of a listed way by the root or another listed way, with a fresh sequence number,
is taken: afterwards the way is removed and does not speak. Nothing about the account's size
can refuse it. -/
theorem revoke_succeeds {s : S Key} (hi : Inv s) {a b k : Key} {r : Reg Key} {q : ℕ}
    (hr : s.regs a = some r) (hq : r.last < q) (hb : Speaks r b) (hk : k ∈ r.ways) (hkb : k ≠ b) :
    RemovedFrom (step s (.remove a b k q)) a k ∧ ¬ SpeakerOk (step s (.remove a b k q)) a k := by
  have hal : Allowed s (.remove a b k q) := ⟨r, hr, hq, hb, hk, hkb⟩
  have hrem : RemovedFrom (step s (.remove a b k q)) a k :=
    ⟨r.dropWay k q, by simp [step, hal, effect, hr], by simp⟩
  exact ⟨hrem, removed_not_speaker (step_inv hi _) hrem⟩

/-! ## (h) Only a key that co-signed, and nobody's, becomes a way -/

theorem added_keys_proven {s : S Key} (e : Ev Key) {a k : Key} {r' : Reg Key}
    (h' : (step s e).regs a = some r') (hk : k ∈ r'.ways)
    (hnew : ∀ r, s.regs a = some r → k ∉ r.ways) :
    (∃ b root, e = .register a b root k true) ∨ (∃ b q, e = .add a b k q true) ∧
      ¬ Taken s k ∧ k ∉ s.named := by
  unfold step at h'; split at h'
  · rename_i hal
    cases e with
    | invite _ => exact absurd hk (hnew r' h')
    | claim _ => exact absurd hk (hnew r' h')
    | register x b root w p =>
        obtain ⟨-, hnone, -, hp, -, ⟨hwt, hwn⟩, -⟩ := hal
        simp only [effect] at h'
        by_cases hxa : a = x
        · subst hxa; simp at h'; subst h'; simp at hk; subst hk; subst hp
          exact Or.inl ⟨b, root, rfl⟩
        · rw [Function.update_of_ne hxa] at h'; exact absurd hk (hnew r' h')
    | add x b w q p =>
        obtain ⟨r0, hr0, -, -, hp, ⟨hwt, hwn⟩, -⟩ := hal
        simp only [effect] at h'
        by_cases hxa : a = x
        · subst hxa; simp [hr0] at h'; subst h'
          simp at hk; rcases hk with hk | rfl
          · exact absurd hk (hnew r0 hr0)
          · subst hp; exact Or.inr ⟨⟨b, q, rfl⟩, hwt, hwn⟩
        · rw [Function.update_of_ne hxa] at h'; exact absurd hk (hnew r' h')
    | remove x b z q =>
        obtain ⟨r0, hr0, -⟩ := hal
        simp only [effect] at h'
        by_cases hxa : a = x
        · subst hxa; simp [hr0] at h'; subst h'
          exact absurd (List.mem_of_mem_filter hk) (hnew r0 hr0)
        · rw [Function.update_of_ne hxa] at h'; exact absurd hk (hnew r' h')
  · exact absurd hk (hnew r' h')

/-! ## Item 3 for sign-in: only an account's own keys change its ways -/

theorem only_own_ways_change {s : S Key} (e : Ev Key) {a : Key}
    (hc : (step s e).regs a ≠ s.regs a) :
    (∃ root w, e = .register a a root w true) ∨
      (∃ b w q, e = .add a b w q true ∧ SpeakerOk s a b) ∨
      (∃ b k q, e = .remove a b k q ∧ SpeakerOk s a b) := by
  unfold step at hc; split at hc
  · rename_i hal
    cases e with
    | invite _ => exact absurd rfl hc
    | claim _ => exact absurd rfl hc
    | register x b root w p =>
        obtain ⟨-, -, hb, hp, -⟩ := hal
        by_cases hxa : a = x
        · subst hxa; subst hb; subst hp; exact Or.inl ⟨root, w, rfl⟩
        · simp only [effect] at hc; rw [Function.update_of_ne hxa] at hc; exact absurd rfl hc
    | add x b w q p =>
        obtain ⟨r0, hr0, -, hb, hp, -⟩ := hal
        by_cases hxa : a = x
        · subst hxa; subst hp
          exact Or.inr (Or.inl ⟨b, w, q, rfl, by unfold SpeakerOk; rw [hr0]; exact hb⟩)
        · simp only [effect] at hc; rw [Function.update_of_ne hxa] at hc; exact absurd rfl hc
    | remove x b k q =>
        obtain ⟨r0, hr0, -, hb, -⟩ := hal
        by_cases hxa : a = x
        · subst hxa
          exact Or.inr (Or.inr ⟨b, k, q, rfl, by unfold SpeakerOk; rw [hr0]; exact hb⟩)
        · simp only [effect] at hc; rw [Function.update_of_ne hxa] at hc; exact absurd rfl hc
  · exact absurd rfl hc

end Accounts.SignIn
