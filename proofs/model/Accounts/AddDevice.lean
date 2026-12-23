/-!
Adding a device (accounts.md, Adding a device; `commonty_storage::adding`,
`app/device/src/account/add.rs`): the signed-in device's side.

The mailbox is anyone's who has the code: requests and numbers arrive with any
content, at any time, in any order. The commitment is taken as binding
(`commit` is injective) and the code's MACs as already checked.

* `admit_needs_press`: only a press lets a device in.
* `admitted_was_shown`: the device let in is the one whose request was on screen.
* `expired_admits_nothing`: a code past its time lets nothing in.
* `one_per_code`: one code lets in at most one device.
* `shown_code_needs_number`: a code this device showed lets nothing in without
  the number both screens compare.
* `number_fixed_before_theirs`: once this device has posted its number, what
  the new device's number will be is already decided: whatever arrives later,
  the digits shown are made of the number committed to before.
-/

namespace Accounts.AddDevice

variable {K N C : Type} [DecidableEq C]

/-- the one request this device holds, and how far the exchange has come -/
structure Ask (K C : Type) where
  key : K
  /-- none for an older app, which commits to nothing -/
  commit : Option C

inductive Phase (K N C : Type) where
  | idle
  | waiting (mine : Bool) (until_ : Nat)
  | asked (mine : Bool) (until_ : Nat) (ask : Ask K C)
  | compared (mine : Bool) (until_ : Nat) (ask : Ask K C) (number : N)

structure St (K N C : Type) where
  phase : Phase K N C
  admitted : List K

inductive Step (K N C : Type) where
  /-- a code shown (`mine`) or read from the new device -/
  | open_ (mine : Bool) (until_ : Nat)
  | request (key : K) (commit : Option C)
  | reveal (number : N)
  | press (now : Nat)
  | deny

/-- this device posts its number as it takes the request, never before -/
def step (commit : N → C) (s : St K N C) : Step K N C → St K N C
  | .open_ mine u => { s with phase := .waiting mine u }
  | .deny => { s with phase := .idle }
  | .request k c =>
    match s.phase with
    -- a code shown here only reaches new apps, which commit
    | .waiting mine u =>
      if mine && c.isNone then s else { s with phase := .asked mine u ⟨k, c⟩ }
    | _ => s
  | .reveal n =>
    match s.phase with
    | .asked mine u a =>
      if a.commit = some (commit n) then { s with phase := .compared mine u a n } else s
    | _ => s
  | .press now =>
    match s.phase with
    | .compared _ u a _ =>
      if now < u then { phase := .idle, admitted := a.key :: s.admitted }
      else { s with phase := .idle }
    | .asked false u a =>
      if a.commit.isNone && decide (now < u) then { phase := .idle, admitted := a.key :: s.admitted }
      else s
    | _ => s

def shownKey : Phase K N C → Option K
  | .asked _ _ a => some a.key
  | .compared _ _ a _ => some a.key
  | _ => none

theorem admit_needs_press (commit : N → C) (s : St K N C) (e : Step K N C)
    (h : (step commit s e).admitted ≠ s.admitted) : ∃ now, e = .press now := by
  cases e with
  | press now => exact ⟨now, rfl⟩
  | open_ m u => exact absurd rfl h
  | deny => exact absurd rfl h
  | request k c =>
    exfalso; apply h; simp only [step]
    split
    · split <;> rfl
    · rfl
  | reveal n =>
    exfalso; apply h; simp only [step]
    split
    · split <;> rfl
    · rfl

theorem admitted_was_shown (commit : N → C) (s : St K N C) (e : Step K N C) (k : K)
    (h : k ∈ (step commit s e).admitted) (hn : k ∉ s.admitted) : shownKey s.phase = some k := by
  obtain ⟨now, rfl⟩ := admit_needs_press commit s e (fun same => hn (same ▸ h))
  obtain ⟨phase, admitted⟩ := s
  cases phase with
  | idle => exact absurd h hn
  | waiting m u => exact absurd h hn
  | asked m u a =>
    cases m with
    | true => exact absurd h hn
    | false =>
      simp only [step] at h
      split at h
      · simp only [List.mem_cons] at h
        rcases h with h | h
        · simp [shownKey, h]
        · exact absurd h hn
      · exact absurd h hn
  | compared m u a n =>
    simp only [step] at h
    split at h
    · simp only [List.mem_cons] at h
      rcases h with h | h
      · simp [shownKey, h]
      · exact absurd h hn
    · exact absurd h hn

def deadline : Phase K N C → Nat
  | .idle => 0
  | .waiting _ u => u
  | .asked _ u _ => u
  | .compared _ u _ _ => u

theorem expired_admits_nothing (commit : N → C) (s : St K N C) (now : Nat)
    (late : deadline s.phase ≤ now) : (step commit s (.press now)).admitted = s.admitted := by
  obtain ⟨phase, admitted⟩ := s
  cases phase with
  | idle => rfl
  | waiting m u => rfl
  | asked m u a =>
    cases m with
    | true => rfl
    | false =>
      have : ¬ now < u := by simp only [deadline] at late; omega
      simp [step, this]
  | compared m u a n =>
    have : ¬ now < u := by simp only [deadline] at late; omega
    simp [step, this]

/-- after a press that let a device in, nothing more is let in until a new code -/
theorem one_per_code (commit : N → C) (s : St K N C) (now : Nat)
    (h : (step commit s (.press now)).admitted ≠ s.admitted) :
    (step commit s (.press now)).phase = .idle := by
  obtain ⟨phase, admitted⟩ := s
  cases phase with
  | idle => exact absurd rfl h
  | waiting m u => exact absurd rfl h
  | asked m u a =>
    cases m with
    | true => exact absurd rfl h
    | false =>
      simp only [step] at h ⊢
      split
      · rfl
      · rename_i no; simp [no] at h
  | compared m u a n =>
    simp only [step]
    split <;> rfl

theorem shown_code_needs_number (commit : N → C) (s : St K N C) (now u : Nat) (a : Ask K C)
    (h : s.phase = .asked true u a) : (step commit s (.press now)).admitted = s.admitted := by
  obtain ⟨phase, admitted⟩ := s
  simp only at h
  subst h
  rfl

/-- two numbers either of which would be shown after the same request are one -/
theorem number_fixed_before_theirs (commit : N → C) (binding : ∀ a b, commit a = commit b → a = b)
    (s : St K N C) (mine : Bool) (u : Nat) (a : Ask K C) (h : s.phase = .asked mine u a)
    (m n : N) (ms : (step commit s (.reveal m)).phase = .compared mine u a m)
    (ns : (step commit s (.reveal n)).phase = .compared mine u a n) : m = n := by
  obtain ⟨phase, admitted⟩ := s
  simp only at h
  subst h
  simp only [step] at ms ns
  split at ms
  · split at ns
    · rename_i hm hn
      exact binding _ _ (Option.some.inj (hm.symm.trans hn))
    · cases ns
  · cases ms

end Accounts.AddDevice
