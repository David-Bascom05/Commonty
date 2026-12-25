import AccountsProofs.Hold
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

/-!
`signin.rs`, ways in (the model is `proofs/model/Accounts/SignIn.lean`).

* `signin.speaker_ok_spec`: the model's `SpeakerOk`: a registered account's root or listed
  ways, else the account's own key.
* `signin.check_spec`: per change, exactly the model's rules (`RegisterOK`, `AddOK`, `RemoveOK`).
* `signin.check_remove_ok` (g): a revoke of a listed way that is not vouched, by the root or a
  listed way not barred, with a fresh sequence number, is never refused, whatever the account's
  size.
* `signin.check_remove_spec`: a temporary way removes itself at once; removing a vouched way is
  always asked first (`RemoveRules`) and
  done by the same step as `Completes` says: at once by the root when a vouched way asked;
  otherwise by the one that asked, once its wait is over (a day from a vouched way, a week from
  the root or an unvouched way, two weeks for the root's second ask after a contest), and never
  while disputed. The root or an unvouched way asks at most once an hour, and an unvouched way
  never again of a way whose removal was contested, and no way but the root asks more than 256
  removals between rotations, counted per asker (`MayAsk`, `may_ask_bounded`,
  `may_ask_root_not_counted`, `may_ask_own_count`). A way finishes its own ask (`Finish since`)
  even when its own removal was asked after it began (`may_finish_begun_before`).
* `signin.may_spec`: the one permission table (accounts.md, Who may do what) as `MayTable`: the
  root may do anything; a way whose removal is held only contests; otherwise every way uses and
  contests, signs in with a password only while no removal of it is asked, disputes unless an
  ask of its is held, removes only when no ask of its is held or disputed and no removal of it
  is asked, grants or redirects only when no ask of its is held, no ask of the account is held
  and no removal of it is asked, and witnesses only when no ask of its is held and no device's
  uncontestable removal of it is asked (`may_disputed_asker_only_loses_remove`). Corollaries: `may_root_all`,
  `may_target_cannot_escape`, `may_held_target_only_contests`, `may_held_asker_frozen`,
  `may_frozen_no_grant`, `may_one_device_silences_none`, `may_temporary_only_uses` (a temporary
  way, the Commonty USB, uses and nothing else), and `may_witness_not_asked_by_device`
  (a way whose removal a device asked, not to be contested, never witnesses a new root:
  `check_root_spec` requires the table's Witness row).
* `signin.check_contest_spec`: a vouched way's contest cancels the root's or an unvouched way's
  first asks, and only when there is one; `signin.check_dispute_spec`: another vouched way
  disputes a vouched way's ask, leaving it to the root; `signin.check_cancel_spec`: the root
  cancels any ask.
* `signin.target_cannot_escape`: a way whose removal is asked adds no way (`AddRules`) and, while
  barred, removes none; a completion by anyone but the root is by the asker, after the wait,
  never of a disputed ask.
* `signin.check_root_spec`: a hand-over of the root is by the root in force, co-signed by the
  new key, witnessed by a listed way that is vouched (any listed way when none is).
* `signin.root_hand_over` (with `move_root_spec`): after it the new root is in force, the old
  one is taken for good, nothing the old root asked is pending, and every way still listed is
  vouched (a way only the old root or an unvouched way added is dropped and kept as removed).
* `signin.check_adds_proven` (h): a step that adds a key passes only if the key co-signed it
  and no account uses it and the names log does not name it.
* `signin.check_entry_speaker`: a names-log entry passes only when its signer speaks for it.
* `signin.remove_way_spec`: a revoke takes the way off the list and keeps it as removed.
* `signin.unvouch_spec` (with `pending_free_of_spec`): a removed way is vouched and endorsed no
  more, and every ask of it or made by it is gone.
* `signin.apply_spec`: `Ok` exactly when `check` allows; a refused step changes nothing.
* `signin.speaker_ok_removed`, `signin.check_removed`: an account the names log removed has no
  speaker and every sign-in step of it is refused.
* `signin.drop_ways_drops`: after `drop_ways` the account lists no way and every taken key
  stays taken.
-/

namespace AccountsCore

def Speaks (w : signin.Ways) (k : Key) : Prop := w.root = k ∨ ∃ x ∈ w.ways.val, x.key = k

def Uses (w : signin.Ways) (k : Key) : Prop := w.account = k ∨ Speaks w k ∨ k ∈ w.removed.val

def Taken (s : signin.SignIn) (k : Key) : Prop := ∃ w ∈ s.accounts.val, Uses w k

def Named (n : log.Names) (k : Key) : Prop :=
  n.owner = k ∨ k ∈ n.invited.val ∨ (∃ r ∈ n.requests.val, r.key = k) ∨
    ∃ a ∈ n.accounts.val, a.key = k

def FreeWay (s : signin.SignIn) (n : log.Names) (k : Key) : Prop := ¬ Taken s k ∧ ¬ Named n k

/-- The first registration of this account key, as `find` finds it. -/
def FirstReg (l : List signin.Ways) (k : Key) (i : ℕ) : Prop :=
  ∃ h : i < l.length, l[i].account = k ∧ ∀ j (hj : j < i), (l[j]'(by omega)).account ≠ k

theorem firstReg_unique {l : List signin.Ways} {k : Key} {i j : ℕ}
    (hi : FirstReg l k i) (hj : FirstReg l k j) : i = j := by
  obtain ⟨hi1, hi2, hi3⟩ := hi
  obtain ⟨hj1, hj2, hj3⟩ := hj
  rcases Nat.lt_trichotomy i j with h | h | h
  · exact absurd hi2 (hj3 i h)
  · exact h
  · exact absurd hj2 (hi3 j h)

@[step]
theorem signin.way_is_spec (w : signin.Way) (k : Key) :
    signin.way_is w k ⦃ b => b = true ↔ w.key = k ⦄ := by
  unfold signin.way_is; step*

@[step]
theorem signin.listed_loop_spec (v : Slice signin.Way) (k : Key) (i : Usize) (hi : i.val ≤ v.length) :
    signin.listed_loop v k i ⦃ b => b = true ↔ ∃ x ∈ v.val.drop i.val, x.key = k ⦄ := by
  unfold signin.listed_loop
  simp only []
  split
  · step as ⟨ y, hy ⟩
    have hd : v.val.drop i.val = y :: v.val.drop (i.val + 1) := by
      rw [hy]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok, hd]; simp only [true_iff, List.mem_cons]; exact ⟨y, Or.inl rfl, hb.1 ‹_›⟩
    · step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi3]
      simp only [List.mem_cons]
      constructor
      · rintro ⟨x, hx, he⟩; exact ⟨x, Or.inr hx, he⟩
      · rintro ⟨x, hx | hx, he⟩
        · subst hx; exact absurd (hb.2 he) ‹_›
        · exact ⟨x, hx, he⟩
  · have : v.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.listed_spec (v : Slice signin.Way) (k : Key) :
    signin.listed v k ⦃ b => b = true ↔ ∃ x ∈ v.val, x.key = k ⦄ := by
  unfold signin.listed
  step*
  simp_all

@[step]
theorem signin.find_loop_spec (s : signin.SignIn) (k : Key) (i : Usize)
    (hi : i.val ≤ s.accounts.length)
    (hpre : ∀ j (hj : j < s.accounts.length), j < i.val → s.accounts.val[j].account ≠ k) :
    signin.find_loop s k i ⦃ r => match r with
      | none => ∀ w ∈ s.accounts.val, w.account ≠ k
      | some x => FirstReg s.accounts.val k x.val ⦄ := by
  unfold signin.find_loop
  simp only []
  split
  · step as ⟨ w, hw ⟩
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      rw [WP.spec_ok]
      refine ⟨by scalar_tac, ?_, fun j hj => hpre j (by scalar_tac) hj⟩
      rw [← hw]; exact hb.1 hbt
    · rename_i hbf
      step as ⟨ i2, hi2 ⟩
      have hpre' : ∀ j (hj : j < s.accounts.length), j < i2.val → s.accounts.val[j].account ≠ k := by
        intro j hj hji
        rcases Nat.lt_or_ge j i.val with h | h
        · exact hpre j hj h
        · have : j = i.val := by scalar_tac
          subst this; rw [← hw]; exact fun h => hbf (hb.2 h)
      step
      all_goals first | scalar_tac | exact hpre'
  · rw [WP.spec_ok]
    intro w hmem
    obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hmem
    exact hpre j hj (by scalar_tac)
termination_by s.accounts.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `find`: the account's first registration, or none when it has none. -/
@[step]
theorem signin.find_spec (s : signin.SignIn) (k : Key) :
    signin.find s k ⦃ r => match r with
      | none => ∀ w ∈ s.accounts.val, w.account ≠ k
      | some x => FirstReg s.accounts.val k x.val ⦄ := by
  unfold signin.find
  exact signin.find_loop_spec s k 0#usize (by simp) (fun j _ h => by simp at h)

@[step]
theorem signin.speaks_spec (w : signin.Ways) (k : Key) :
    signin.speaks w k ⦃ b => b = true ↔ Speaks w k ⦄ := by
  unfold signin.speaks Speaks
  step as ⟨ b, hb ⟩
  split
  · rw [WP.spec_ok]; simp only [true_iff]; exact Or.inl (hb.1 ‹_›)
  · step as ⟨ c, hc ⟩
    simp only [Vec.deref_val] at hc
    rw [hc]
    constructor
    · exact Or.inr
    · rintro (h | h)
      · exact absurd (hb.2 h) ‹_›
      · exact h

@[step]
theorem signin.uses_spec (w : signin.Ways) (k : Key) :
    signin.uses w k ⦃ b => b = true ↔ Uses w k ⦄ := by
  unfold signin.uses Uses
  step as ⟨ b, hb ⟩
  split
  · rw [WP.spec_ok]; simp only [true_iff]; exact Or.inl (hb.1 ‹_›)
  · step as ⟨ c, hc ⟩
    split
    · rw [WP.spec_ok]; simp only [true_iff]; exact Or.inr (Or.inl (hc.1 ‹_›))
    · step as ⟨ d, hd ⟩
      simp only [Vec.deref_val] at hd
      rw [hd]
      constructor
      · exact fun h => Or.inr (Or.inr h)
      · rintro (h | h | h)
        · exact absurd (hb.2 h) ‹_›
        · exact absurd (hc.2 h) ‹_›
        · exact h

@[step]
theorem signin.taken_loop_spec (s : signin.SignIn) (k : Key) (i : Usize)
    (hi : i.val ≤ s.accounts.length) :
    signin.taken_loop s k i ⦃ b => b = true ↔ ∃ w ∈ s.accounts.val.drop i.val, Uses w k ⦄ := by
  unfold signin.taken_loop
  simp only []
  split
  · step as ⟨ y, hy ⟩
    have hd : s.accounts.val.drop i.val = y :: s.accounts.val.drop (i.val + 1) := by
      rw [hy]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok, hd]; simp only [true_iff, List.mem_cons]; exact ⟨y, Or.inl rfl, hb.1 ‹_›⟩
    · step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi3]
      simp only [List.mem_cons]
      constructor
      · rintro ⟨x, hx, he⟩; exact ⟨x, Or.inr hx, he⟩
      · rintro ⟨x, hx | hx, he⟩
        · subst hx; exact absurd (hb.2 he) ‹_›
        · exact ⟨x, hx, he⟩
  · have : s.accounts.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by s.accounts.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.taken_spec (s : signin.SignIn) (k : Key) :
    signin.taken s k ⦃ b => b = true ↔ Taken s k ⦄ := by
  unfold signin.taken Taken
  step*
  simp_all

/-- The model's `SpeakerOk`, for an account the names log has not removed (a removed account
has no speaker at all). -/
def SpeakerOk (s : signin.SignIn) (n : log.Names) (a k : Key) : Prop :=
  a ∉ n.removed.val ∧
  ((∃ (i : ℕ) (h : FirstReg s.accounts.val a i), Speaks (s.accounts.val[i]'h.1) k) ∨
    ((∀ w ∈ s.accounts.val, w.account ≠ a) ∧ a = k))

@[step]
theorem signin.speaker_ok_spec (s : signin.SignIn) (n : log.Names) (a k : Key) :
    signin.speaker_ok s n a k ⦃ b => b = true ↔ SpeakerOk s n a k ⦄ := by
  unfold signin.speaker_ok SpeakerOk
  step as ⟨ r, hr ⟩
  split
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
    exact fun h => absurd (hr.1 ‹_›) h
  have hnr : a ∉ n.removed.val := fun h => ‹¬ r = true› (hr.2 h)
  step as ⟨ o, ho ⟩
  rcases o with _ | x
  · step as ⟨ b, hb ⟩
    rw [hb]
    constructor
    · exact fun h => ⟨hnr, Or.inr ⟨ho, h⟩⟩
    · rintro ⟨-, ⟨i, ⟨hi, hia, -⟩, -⟩ | ⟨-, h⟩⟩
      · exact absurd hia (ho _ (List.getElem_mem hi))
      · exact h
  · step as ⟨ w, hw ⟩
    step as ⟨ b, hb ⟩
    rw [hb, hw]
    constructor
    · exact fun h => ⟨hnr, Or.inl ⟨x.val, ho, h⟩⟩
    · rintro ⟨-, ⟨i, hi, h⟩ | ⟨hn, -⟩⟩
      · have := firstReg_unique hi ho; subst this; exact h
      · obtain ⟨hx, hxa, -⟩ := ho
        exact absurd hxa (hn _ (List.getElem_mem hx))

/-- A removed account has no speaker: `speaker_ok` is false for every key, so no names-log entry
it signs passes the sign-in rule. -/
theorem signin.speaker_ok_removed (s : signin.SignIn) (n : log.Names) (a k : Key)
    (h : a ∈ n.removed.val) : signin.speaker_ok s n a k ⦃ b => b = false ⦄ := by
  apply WP.spec_mono (signin.speaker_ok_spec s n a k)
  intro b hb
  cases b
  · rfl
  · exact absurd h (hb.1 rfl).1

@[step]
theorem signin.asked_for_loop_spec (n : log.Names) (k : Key) (i : Usize)
    (hi : i.val ≤ n.requests.length) :
    signin.asked_for_loop n k i ⦃ b => b = true ↔ ∃ r ∈ n.requests.val.drop i.val, r.key = k ⦄ := by
  unfold signin.asked_for_loop
  simp only []
  split
  · step as ⟨ y, hy ⟩
    have hd : n.requests.val.drop i.val = y :: n.requests.val.drop (i.val + 1) := by
      rw [hy]; exact List.drop_eq_getElem_cons (by scalar_tac)
    unfold signin.request_names
    step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok, hd]; simp only [true_iff, List.mem_cons]; exact ⟨y, Or.inl rfl, hb.1 ‹_›⟩
    · step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi3]
      simp only [List.mem_cons]
      constructor
      · rintro ⟨x, hx, he⟩; exact ⟨x, Or.inr hx, he⟩
      · rintro ⟨x, hx | hx, he⟩
        · subst hx; exact absurd (hb.2 he) ‹_›
        · exact ⟨x, hx, he⟩
  · have : n.requests.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by n.requests.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.asked_for_spec (n : log.Names) (k : Key) :
    signin.asked_for n k ⦃ b => b = true ↔ ∃ r ∈ n.requests.val, r.key = k ⦄ := by
  unfold signin.asked_for
  step*
  simp_all

@[step]
theorem signin.has_account_spec (n : log.Names) (k : Key) :
    signin.has_account n k ⦃ b => b = true ↔ ∃ a ∈ n.accounts.val, a.key = k ⦄ := by
  unfold signin.has_account
  step as ⟨ o, ho ⟩
  simp only [Vec.deref_val] at ho
  rcases o with _ | x
  · simp only [bind_ok, WP.spec_ok]
    constructor
    · intro h; simp at h
    · rintro ⟨a, ha, hak⟩; exact absurd hak (ho a ha)
  · obtain ⟨hx, hxk, -⟩ := ho
    simp only [bind_ok, WP.spec_ok]
    constructor
    · intro _; exact ⟨_, List.getElem_mem hx, hxk⟩
    · intro _; simp

@[step]
theorem signin.named_spec (n : log.Names) (k : Key) :
    signin.named n k ⦃ b => b = true ↔ Named n k ⦄ := by
  unfold signin.named Named
  step as ⟨ b, hb ⟩
  split
  · rw [WP.spec_ok]; simp only [true_iff]; exact Or.inl (hb.1 ‹_›)
  · step as ⟨ c, hc ⟩
    simp only [Vec.deref_val] at hc
    split
    · rw [WP.spec_ok]; simp only [true_iff]; exact Or.inr (Or.inl (hc.1 ‹_›))
    · step as ⟨ d, hd ⟩
      split
      · rw [WP.spec_ok]; simp only [true_iff]; exact Or.inr (Or.inr (Or.inl (hd.1 ‹_›)))
      · step as ⟨ e, he ⟩
        rw [he]
        constructor
        · exact fun h => Or.inr (Or.inr (Or.inr h))
        · rintro (h | h | h | h)
          · exact absurd (hb.2 h) ‹_›
          · exact absurd (hc.2 h) ‹_›
          · exact absurd (hd.2 h) ‹_›
          · exact h

@[step]
theorem signin.free_way_spec (s : signin.SignIn) (n : log.Names) (k : Key) :
    signin.free_way s n k ⦃ b => b = true ↔ FreeWay s n k ⦄ := by
  unfold signin.free_way FreeWay
  step as ⟨ b, hb ⟩
  split
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and, not_not]
    exact fun h => absurd (hb.1 ‹_›) h
  · step as ⟨ c, hc ⟩
    try rw [WP.spec_ok]
    simp only [decide_eq_true_eq]
    exact ⟨fun h => ⟨fun t => ‹¬ b = true› (hb.2 t), fun t => h (hc.2 t)⟩,
      fun h hc' => h.2 (hc.1 hc')⟩

@[step]
theorem signin.fresh_spec (s : signin.SignIn) (n : log.Names) (k : Key) :
    signin.fresh s n k ⦃ b => b = true ↔ ¬ Taken s k ∧ ∀ a ∈ n.accounts.val, a.key ≠ k ⦄ := by
  unfold signin.fresh
  step as ⟨ b, hb ⟩
  split
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
    exact fun h => absurd (hb.1 ‹_›) h
  · step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · rw [WP.spec_ok]; simp only [true_iff]
      exact ⟨fun t => ‹¬ b = true› (hb.2 t), ho⟩
    · obtain ⟨hx, hxk, -⟩ := ho
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
      exact fun _ h => h _ (List.getElem_mem hx) hxk

/-- The removal asked of `k`, if any (`pending_of`). -/
def PendingOf (l : List signin.Pending) (k : Key) : Option signin.Pending :=
  l.find? fun p => decide (p.key = k)

theorem pendingOf_none {l : List signin.Pending} {k : Key} :
    PendingOf l k = none ↔ ∀ p ∈ l, p.key ≠ k := by
  simp [PendingOf, List.find?_eq_none]

theorem pendingOf_some {l : List signin.Pending} {k : Key} {p : signin.Pending}
    (h : PendingOf l k = some p) : p ∈ l ∧ p.key = k :=
  ⟨List.mem_of_find?_eq_some h, by simpa using List.find?_some h⟩

@[step]
theorem signin.pending_of_loop_spec (v : Slice signin.Pending) (k : Key) (i : Usize)
    (hi : i.val ≤ v.length) :
    signin.pending_of_loop v k i ⦃ r => r = PendingOf (v.val.drop i.val) k ⦄ := by
  unfold signin.pending_of_loop
  simp only []
  split
  · have hil : i.val < v.val.length := by scalar_tac
    have hd : v.val.drop i.val = v.val[i.val] :: v.val.drop (i.val + 1) :=
      List.drop_eq_getElem_cons hil
    step as ⟨ p, hp ⟩
    unfold signin.pending_is
    step as ⟨ b, hb ⟩
    rw [hd]
    split
    · rename_i hbt
      rw [WP.spec_ok]; simp [PendingOf, ← hp, hb.mp hbt]
    · rename_i hbt
      have : ¬ p.key = k := fun h => hbt (hb.mpr h)
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hi2]; simp [PendingOf, ← hp, this]
  · have : v.val.drop i.val = [] := by simp; scalar_tac
    rw [WP.spec_ok, this]; rfl
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.pending_of_spec (v : Slice signin.Pending) (k : Key) :
    signin.pending_of v k ⦃ r => r = PendingOf v.val k ⦄ := by
  unfold signin.pending_of
  step as ⟨ r, hr ⟩
  simpa using hr

/-- Some removal of `k` is asked. -/
def AskedOf (l : List signin.Pending) (k : Key) : Prop := ∃ p ∈ l, p.key = k

@[step]
theorem signin.asked_of_spec (v : Slice signin.Pending) (k : Key) :
    signin.asked_of v k ⦃ b => b = true ↔ AskedOf v.val k ⦄ := by
  unfold signin.asked_of AskedOf
  step as ⟨ o, ho ⟩
  rcases o with _ | p
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists, not_and]
    exact pendingOf_none.mp ho.symm
  · rw [WP.spec_ok]; simp only [true_iff]
    exact ⟨p, (pendingOf_some ho.symm).1, (pendingOf_some ho.symm).2⟩

@[step]
theorem signin.vouched_or_endorsed_spec (w : signin.Ways) (k : Key) :
    signin.vouched_or_endorsed w k ⦃ b => b = true ↔ k ∈ w.vouched.val ∨ k ∈ w.endorsed.val ⦄ := by
  unfold signin.vouched_or_endorsed
  step as ⟨ b, hb ⟩
  simp only [Vec.deref_val] at hb
  split
  · rw [WP.spec_ok]; simp only [true_iff]; exact Or.inl (hb.mp ‹_›)
  · step as ⟨ c, hc ⟩
    simp only [Vec.deref_val] at hc
    rw [hc]
    constructor
    · exact Or.inr
    · rintro (h | h)
      · exact absurd (hb.mpr h) ‹_›
      · exact h

@[step]
theorem signin.any_contestable_loop_spec (v : Slice signin.Pending) (i : Usize)
    (hi : i.val ≤ v.length) :
    signin.any_contestable_loop v i ⦃ b => b = true ↔ ∃ p ∈ v.val.drop i.val, p.contestable = true ⦄ := by
  unfold signin.any_contestable_loop
  simp only []
  split
  · have hil : i.val < v.val.length := by scalar_tac
    have hd : v.val.drop i.val = v.val[i.val] :: v.val.drop (i.val + 1) :=
      List.drop_eq_getElem_cons hil
    step as ⟨ p, hp ⟩
    rw [hd]
    split
    · rename_i hc
      rw [WP.spec_ok]; simp only [true_iff]
      exact ⟨v.val[i.val], List.mem_cons_self .., by rw [← hp]; exact hc⟩
    · rename_i hc
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hi2]
      constructor
      · rintro ⟨q, hq, h⟩; exact ⟨q, List.mem_cons_of_mem _ hq, h⟩
      · rintro ⟨q, hq, h⟩
        rcases List.mem_cons.mp hq with rfl | hq
        · rw [← hp] at h; exact absurd h hc
        · exact ⟨q, hq, h⟩
  · have : v.val.drop i.val = [] := by simp; scalar_tac
    rw [WP.spec_ok, this]; simp
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.any_contestable_spec (v : Slice signin.Pending) :
    signin.any_contestable v ⦃ b => b = true ↔ ∃ p ∈ v.val, p.contestable = true ⦄ := by
  unfold signin.any_contestable
  step as ⟨ r, hr ⟩
  simpa using hr

/-! Who may do what (accounts.md): `may`, the one permission table. -/

@[simp] theorem empty_array_val (α : Type) : (Std.Array.empty α).val = [] := rfl

/-- A hold names this ask: its key, who asked and when. -/
def HeldIs (h : signin.HoldRef) (p : signin.Pending) : Prop :=
  h.key = p.key ∧ h.«by» = p.«by» ∧ h.since = p.since

def IsHeld (hs : List signin.HoldRef) (p : signin.Pending) : Prop := ∃ h ∈ hs, HeldIs h p

/-- Some ask of `k` is held. -/
def HeldTarget (l : List signin.Pending) (hs : List signin.HoldRef) (k : Key) : Prop :=
  ∃ p ∈ l, p.key = k ∧ IsHeld hs p

/-- Some ask `k` made is held. -/
def HeldAsker (l : List signin.Pending) (hs : List signin.HoldRef) (k : Key) : Prop :=
  ∃ p ∈ l, p.«by» = k ∧ IsHeld hs p

/-- Some ask `k` made was disputed. -/
def DisputedAsker (l : List signin.Pending) (k : Key) : Prop :=
  ∃ p ∈ l, p.«by» = k ∧ p.disputed = true

/-- A removal of `k` is asked, may not be contested, and is not the root's own ask: a device's
(`asked_not_contestable`). -/
def AskedHard (l : List signin.Pending) (root k : Key) : Prop :=
  ∃ p, PendingOf l k = some p ∧ p.contestable = false ∧ p.«by» ≠ root

@[step]
theorem signin.asked_not_contestable_spec (v : Slice signin.Pending) (root k : Key) :
    signin.asked_not_contestable v root k ⦃ b => b = true ↔ AskedHard v.val root k ⦄ := by
  unfold signin.asked_not_contestable AskedHard
  step as ⟨ o, ho ⟩
  rcases o with _ | p
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists, not_and]
    intro q hq; rw [← ho] at hq; cases hq
  · simp only []
    split
    · rename_i hc
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists, not_and]
      intro q hq; rw [← ho] at hq; cases hq; simp [hc]
    · rename_i hc
      step as ⟨ b, hb ⟩
      try rw [WP.spec_ok]
      constructor
      · intro h
        exact ⟨p, ho.symm, by simpa using hc, fun e => by simp [hb.mpr e] at h⟩
      · rintro ⟨q, hq, -, hr⟩; rw [← ho] at hq; cases hq
        have : b = false := by
          cases hbb : b
          · rfl
          · exact absurd (hb.mp hbb) hr
        simp [this]

/-- The removal of `k` was asked strictly after `since` (`asked_since`). -/
def AskedSince (l : List signin.Pending) (k : Key) (since : U64) : Prop :=
  ∃ p, PendingOf l k = some p ∧ since.val < p.since.val

@[step]
theorem signin.asked_since_spec (v : Slice signin.Pending) (k : Key) (since : U64) :
    signin.asked_since v k since ⦃ b => b = true ↔ AskedSince v.val k since ⦄ := by
  unfold signin.asked_since AskedSince
  step as ⟨ o, ho ⟩
  rcases o with _ | p
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists, not_and]
    intro q hq; rw [← ho] at hq; cases hq
  · rw [WP.spec_ok]
    constructor
    · intro h; exact ⟨p, ho.symm, by simp at h; scalar_tac⟩
    · rintro ⟨q, hq, hl⟩; rw [← ho] at hq; cases hq; simp; scalar_tac

/-- Some ask of the account is held. -/
def Frozen (l : List signin.Pending) (hs : List signin.HoldRef) : Prop := ∃ p ∈ l, IsHeld hs p

@[step]
theorem signin.held_is_spec (h : signin.HoldRef) (p : signin.Pending) :
    signin.held_is h p ⦃ b => b = true ↔ HeldIs h p ⦄ := by
  unfold signin.held_is HeldIs
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ c, hc ⟩
    split
    · rw [WP.spec_ok]; simp only [decide_eq_true_eq]
      exact ⟨fun e => ⟨hb.mp ‹_›, hc.mp ‹_›, e⟩, fun h => h.2.2⟩
    · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
      exact fun _ e => absurd (hc.mpr e) ‹_›
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
    exact fun e => absurd (hb.mpr e) ‹_›

/-- A search over a list's tail from index `i`: `true` exactly when some element meets `P`. -/
theorem search_step {α : Type} {l : List α} {i : ℕ} (hil : i < l.length) {P : α → Prop}
    (r : Bool) (hr : r = true ↔ ∃ x ∈ l.drop (i + 1), P x) (hx : ¬ P l[i]) :
    r = true ↔ ∃ x ∈ l.drop i, P x := by
  rw [hr, List.drop_eq_getElem_cons hil]
  constructor
  · rintro ⟨y, hy, h⟩; exact ⟨y, List.mem_cons_of_mem _ hy, h⟩
  · rintro ⟨y, hy, h⟩
    rcases List.mem_cons.mp hy with rfl | hy
    · exact absurd h hx
    · exact ⟨y, hy, h⟩

theorem search_here {α : Type} {l : List α} {i : ℕ} (hil : i < l.length) {P : α → Prop}
    (hx : P l[i]) : ∃ x ∈ l.drop i, P x :=
  ⟨l[i], by rw [List.drop_eq_getElem_cons hil]; exact List.mem_cons_self .., hx⟩

theorem search_end {α : Type} {l : List α} {i : ℕ} (h : l.length ≤ i) {P : α → Prop} :
    ¬ ∃ x ∈ l.drop i, P x := by
  rw [List.drop_eq_nil_of_le h]; simp

@[step]
theorem signin.is_held_loop_spec (hs : Slice signin.HoldRef) (p : signin.Pending) (i : Usize)
    (hi : i.val ≤ hs.length) :
    signin.is_held_loop hs p i ⦃ b => b = true ↔ ∃ h ∈ hs.val.drop i.val, HeldIs h p ⦄ := by
  unfold signin.is_held_loop
  simp only []
  split
  · have hil : i.val < hs.val.length := by scalar_tac
    step as ⟨ x, hx ⟩
    step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok]; simp only [true_iff]
      exact search_here hil (by rw [← hx]; exact hb.mp ‹_›)
    · step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hi2] at hr
      exact search_step hil r hr (by rw [← hx]; exact fun h => ‹¬ b = true› (hb.mpr h))
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
    exact search_end (by scalar_tac)
termination_by hs.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.is_held_spec (hs : Slice signin.HoldRef) (p : signin.Pending) :
    signin.is_held hs p ⦃ b => b = true ↔ IsHeld hs.val p ⦄ := by
  unfold signin.is_held IsHeld
  step as ⟨ r, hr ⟩
  simpa using hr

@[step]
theorem signin.held_target_loop_spec (v : Slice signin.Pending) (hs : Slice signin.HoldRef)
    (k : Key) (i : Usize) (hi : i.val ≤ v.length) :
    signin.held_target_loop v hs k i ⦃ b => b = true ↔
      ∃ p ∈ v.val.drop i.val, p.key = k ∧ IsHeld hs.val p ⦄ := by
  unfold signin.held_target_loop
  simp only []
  split
  · have hil : i.val < v.val.length := by scalar_tac
    step as ⟨ x, hx ⟩
    step as ⟨ b, hb ⟩
    split
    · step as ⟨ c, hc ⟩
      split
      · rw [WP.spec_ok]; simp only [true_iff]
        exact search_here hil (by rw [← hx]; exact ⟨hb.mp ‹_›, hc.mp ‹_›⟩)
      · step as ⟨ i2, hi2 ⟩
        step as ⟨ r, hr ⟩
        rw [hi2] at hr
        exact search_step hil r hr (by rw [← hx]; exact fun h => ‹¬ c = true› (hc.mpr h.2))
    · step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hi2] at hr
      exact search_step hil r hr (by rw [← hx]; exact fun h => ‹¬ b = true› (hb.mpr h.1))
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
    exact search_end (by scalar_tac)
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.held_target_spec (v : Slice signin.Pending) (hs : Slice signin.HoldRef) (k : Key) :
    signin.held_target v hs k ⦃ b => b = true ↔ HeldTarget v.val hs.val k ⦄ := by
  unfold signin.held_target HeldTarget
  step as ⟨ r, hr ⟩
  simpa using hr

@[step]
theorem signin.held_asker_loop_spec (v : Slice signin.Pending) (hs : Slice signin.HoldRef)
    (k : Key) (i : Usize) (hi : i.val ≤ v.length) :
    signin.held_asker_loop v hs k i ⦃ b => b = true ↔
      ∃ p ∈ v.val.drop i.val, p.«by» = k ∧ IsHeld hs.val p ⦄ := by
  unfold signin.held_asker_loop
  simp only []
  split
  · have hil : i.val < v.val.length := by scalar_tac
    step as ⟨ x, hx ⟩
    step as ⟨ b, hb ⟩
    split
    · step as ⟨ c, hc ⟩
      split
      · rw [WP.spec_ok]; simp only [true_iff]
        exact search_here hil (by rw [← hx]; exact ⟨hb.mp ‹_›, hc.mp ‹_›⟩)
      · step as ⟨ i2, hi2 ⟩
        step as ⟨ r, hr ⟩
        rw [hi2] at hr
        exact search_step hil r hr (by rw [← hx]; exact fun h => ‹¬ c = true› (hc.mpr h.2))
    · step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hi2] at hr
      exact search_step hil r hr (by rw [← hx]; exact fun h => ‹¬ b = true› (hb.mpr h.1))
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
    exact search_end (by scalar_tac)
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.held_asker_spec (v : Slice signin.Pending) (hs : Slice signin.HoldRef) (k : Key) :
    signin.held_asker v hs k ⦃ b => b = true ↔ HeldAsker v.val hs.val k ⦄ := by
  unfold signin.held_asker HeldAsker
  step as ⟨ r, hr ⟩
  simpa using hr

@[step]
theorem signin.disputed_asker_loop_spec (v : Slice signin.Pending) (k : Key) (i : Usize)
    (hi : i.val ≤ v.length) :
    signin.disputed_asker_loop v k i ⦃ b => b = true ↔
      ∃ p ∈ v.val.drop i.val, p.«by» = k ∧ p.disputed = true ⦄ := by
  unfold signin.disputed_asker_loop
  simp only []
  split
  · have hil : i.val < v.val.length := by scalar_tac
    step as ⟨ x, hx ⟩
    step as ⟨ b, hb ⟩
    split
    · split
      · rw [WP.spec_ok]; simp only [true_iff]
        exact search_here hil (by rw [← hx]; exact ⟨hb.mp ‹_›, ‹_›⟩)
      · step as ⟨ i2, hi2 ⟩
        step as ⟨ r, hr ⟩
        rw [hi2] at hr
        exact search_step hil r hr (by rw [← hx]; exact fun h => ‹¬ x.disputed = true› h.2)
    · step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hi2] at hr
      exact search_step hil r hr (by rw [← hx]; exact fun h => ‹¬ b = true› (hb.mpr h.1))
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
    exact search_end (by scalar_tac)
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.disputed_asker_spec (v : Slice signin.Pending) (k : Key) :
    signin.disputed_asker v k ⦃ b => b = true ↔ DisputedAsker v.val k ⦄ := by
  unfold signin.disputed_asker DisputedAsker
  step as ⟨ r, hr ⟩
  simpa using hr

@[step]
theorem signin.frozen_loop_spec (v : Slice signin.Pending) (hs : Slice signin.HoldRef) (i : Usize)
    (hi : i.val ≤ v.length) :
    signin.frozen_loop v hs i ⦃ b => b = true ↔ ∃ p ∈ v.val.drop i.val, IsHeld hs.val p ⦄ := by
  unfold signin.frozen_loop
  simp only []
  split
  · have hil : i.val < v.val.length := by scalar_tac
    step as ⟨ x, hx ⟩
    step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok]; simp only [true_iff]
      exact search_here hil (by rw [← hx]; exact hb.mp ‹_›)
    · step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hi2] at hr
      exact search_step hil r hr (by rw [← hx]; exact fun h => ‹¬ b = true› (hb.mpr h))
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
    exact search_end (by scalar_tac)
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.frozen_spec (v : Slice signin.Pending) (hs : Slice signin.HoldRef) :
    signin.frozen v hs ⦃ b => b = true ↔ Frozen v.val hs.val ⦄ := by
  unfold signin.frozen Frozen
  step as ⟨ r, hr ⟩
  simpa using hr

/-- A listed way of kind `TEMPORARY` (the Commonty USB). -/
def TempWay (w : signin.Ways) (k : Key) : Prop :=
  ∃ x ∈ w.ways.val, x.key = k ∧ x.kind = signin.TEMPORARY

@[step]
theorem signin.temporary_way_loop_spec (v : Slice signin.Way) (k : Key) (i : Usize)
    (hi : i.val ≤ v.length) :
    signin.temporary_way_loop v k i ⦃ b => b = true ↔
      ∃ x ∈ v.val.drop i.val, x.key = k ∧ x.kind = signin.TEMPORARY ⦄ := by
  unfold signin.temporary_way_loop
  simp only []
  split
  · have hil : i.val < v.val.length := by scalar_tac
    have hd : v.val.drop i.val = v.val[i.val] :: v.val.drop (i.val + 1) := List.drop_eq_getElem_cons hil
    step as ⟨ x, hx ⟩
    step as ⟨ b, hb ⟩
    rw [hd]
    split
    · rename_i hbt
      split
      · rename_i hk
        rw [WP.spec_ok]; simp only [true_iff]
        exact ⟨x, by rw [hx]; exact List.mem_cons_self .., hb.mp hbt, hk⟩
      · rename_i hk
        step as ⟨ i2, hi2 ⟩
        step as ⟨ r, hr ⟩
        rw [hr, hi2]
        constructor
        · rintro ⟨y, hy, h1, h2⟩; exact ⟨y, List.mem_cons_of_mem _ hy, h1, h2⟩
        · rintro ⟨y, hy, h1, h2⟩
          rcases List.mem_cons.mp hy with rfl | hy
          · rw [← hx] at h2; exact absurd h2 hk
          · exact ⟨y, hy, h1, h2⟩
    · rename_i hbt
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hi2]
      constructor
      · rintro ⟨y, hy, h1, h2⟩; exact ⟨y, List.mem_cons_of_mem _ hy, h1, h2⟩
      · rintro ⟨y, hy, h1, h2⟩
        rcases List.mem_cons.mp hy with rfl | hy
        · rw [← hx] at h1; exact absurd (hb.mpr h1) hbt
        · exact ⟨y, hy, h1, h2⟩
  · have : v.val.drop i.val = [] := by simp; scalar_tac
    rw [WP.spec_ok, this]; simp
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.temporary_way_spec (v : Slice signin.Way) (k : Key) :
    signin.temporary_way v k ⦃ b => b = true ↔ ∃ x ∈ v.val, x.key = k ∧ x.kind = signin.TEMPORARY ⦄ := by
  unfold signin.temporary_way
  step as ⟨ r, hr ⟩
  simpa using hr

/-- The table (accounts.md, Who may do what). The root may do anything. A temporary way uses
and nothing else. A way whose removal is held only contests. Otherwise every way uses and contests; signs in with a password only while
no removal of it is asked; disputes unless an ask of its is held or was disputed; removes only
when none of that holds and no removal of it is asked; grants and redirects only when, besides,
no ask of the account is held. -/
def MayTable (w : signin.Ways) (hs : List signin.HoldRef) (by_ : Key) (pw : signin.Power) : Prop :=
  by_ = w.root ∨ (TempWay w by_ ∧ pw = .Use) ∨ (¬ TempWay w by_ ∧
    ((HeldTarget w.pending.val hs by_ → pw = .Contest) ∧
     (¬ HeldTarget w.pending.val hs by_ →
      match pw with
      | .Use => True
      | .Contest => True
      | .SignIn => ¬ AskedOf w.pending.val by_
      | .Dispute => ¬ HeldAsker w.pending.val hs by_
      | .Remove => ¬ HeldAsker w.pending.val hs by_ ∧ ¬ AskedOf w.pending.val by_ ∧
          ¬ DisputedAsker w.pending.val by_
      | .Grant => ¬ HeldAsker w.pending.val hs by_ ∧ ¬ Frozen w.pending.val hs ∧
          ¬ AskedOf w.pending.val by_
      | .Redirect => ¬ HeldAsker w.pending.val hs by_ ∧ ¬ Frozen w.pending.val hs ∧
          ¬ AskedOf w.pending.val by_
      | .Witness => ¬ HeldAsker w.pending.val hs by_ ∧ ¬ AskedHard w.pending.val w.root by_
      | .Finish since => ¬ HeldAsker w.pending.val hs by_ ∧ ¬ DisputedAsker w.pending.val by_ ∧
          (AskedOf w.pending.val by_ → AskedSince w.pending.val by_ since))))

@[step]
theorem signin.may_spec (w : signin.Ways) (hs : Slice signin.HoldRef) (by_ : Key) (pw : signin.Power) :
    signin.may w hs by_ pw ⦃ r => r = .Ok () ↔ MayTable w hs.val by_ pw ⦄ := by
  unfold signin.may MayTable
  step as ⟨ b, hb ⟩
  split
  · rw [WP.spec_ok]; simp only [true_iff]; exact Or.inl (hb.mp ‹_›)
  · have hnr : by_ ≠ w.root := fun h => ‹¬ b = true› (hb.mpr h)
    step as ⟨ tw, htw ⟩
    simp only [Vec.deref_val] at htw
    split
    · have hW : TempWay w by_ := htw.mp ‹_›
      cases pw <;> (rw [WP.spec_ok]; simp [hnr, hW])
    have hN : ¬ TempWay w by_ := fun h => ‹¬ tw = true› (htw.mpr h)
    step as ⟨ t, ht ⟩
    simp only [Vec.deref_val] at ht
    split
    · have hT := ht.mp ‹_›
      cases pw <;> (rw [WP.spec_ok]; simp [hnr, hT, hN])
    · have hT : ¬ HeldTarget w.pending.val hs.val by_ := fun h => ‹¬ t = true› (ht.mpr h)
      step as ⟨ a1, ha1 ⟩
      step as ⟨ a2, ha2 ⟩
      step as ⟨ a3, ha3 ⟩
      step as ⟨ a4, ha4 ⟩
      simp only [Vec.deref_val] at ha1 ha2 ha3 ha4
      cases pw
      all_goals simp only []
      all_goals repeat' first
        | (rw [WP.spec_ok]; simp_all)
        | split
        | (step as ⟨ f, hf ⟩; simp only [Vec.deref_val] at hf)

@[step]
theorem signin.may_in_spec (s : signin.SignIn) (a : Key) (hs : Slice signin.HoldRef) (by_ : Key)
    (pw : signin.Power) :
    signin.may_in s a hs by_ pw ⦃ r => r = .Ok () ↔ ∀ i (h : FirstReg s.accounts.val a i),
      MayTable (s.accounts.val[i]'h.1) hs.val by_ pw ⦄ := by
  unfold signin.may_in
  step as ⟨ o, ho ⟩
  rcases o with _ | i
  · rw [WP.spec_ok]; simp only [true_iff]
    intro j hj; exact absurd hj.2.1 (ho _ (List.getElem_mem hj.1))
  · step as ⟨ w, hw ⟩
    apply WP.spec_mono (signin.may_spec w hs by_ pw)
    intro r hr; rw [hr, hw]
    constructor
    · intro h j hj; have := firstReg_unique hj ho; subst this; exact h
    · intro h; exact h i.val ho

/-- `remove_power`: finishing its own ask of `k`, begun at its `since`, or else removing. -/
def RemovePower (w : signin.Ways) (k by_ : Key) : signin.Power :=
  match PendingOf w.pending.val k with
  | some p => if p.«by» = by_ then .Finish p.since else .Remove
  | none => .Remove

@[step]
theorem signin.remove_power_spec (w : signin.Ways) (k by_ : Key) :
    signin.remove_power w k by_ ⦃ r => r = RemovePower w k by_ ⦄ := by
  unfold signin.remove_power RemovePower
  step as ⟨ o, ho ⟩
  simp only [Vec.deref_val] at ho
  rw [← ho]
  rcases o with _ | p
  · rw [WP.spec_ok]
  · step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok]; simp [hb.mp ‹_›]
    · have hne : ¬ p.«by» = by_ := fun h => ‹¬ b = true› (hb.mpr h)
      rw [WP.spec_ok]; simp [hne]

/-! The table's headline rows. -/

theorem may_root_all (w : signin.Ways) (hs : List signin.HoldRef) (pw : signin.Power) :
    MayTable w hs w.root pw := Or.inl rfl

/-- A way whose removal is asked grants and removes nothing: it never escapes its removal. -/
theorem may_target_cannot_escape (w : signin.Ways) (hs : List signin.HoldRef) (by_ : Key)
    (hr : by_ ≠ w.root) (ha : AskedOf w.pending.val by_) :
    ¬ MayTable w hs by_ .Grant ∧ ¬ MayTable w hs by_ .Remove ∧ ¬ MayTable w hs by_ .Redirect := by
  unfold MayTable
  by_cases hT : HeldTarget w.pending.val hs by_ <;> simp [hr, hT, ha]

/-- A way whose removal is held from email only contests. -/
theorem may_held_target_only_contests (w : signin.Ways) (hs : List signin.HoldRef) (by_ : Key)
    (pw : signin.Power) (hr : by_ ≠ w.root) (hN : ¬ TempWay w by_) (hT : HeldTarget w.pending.val hs by_) :
    MayTable w hs by_ pw ↔ pw = .Contest := by
  unfold MayTable
  simp [hr, hT, hN]

/-- A way whose ask is held from email removes, grants, redirects and disputes nothing. -/
theorem may_held_asker_frozen (w : signin.Ways) (hs : List signin.HoldRef) (by_ : Key)
    (hr : by_ ≠ w.root) (hA : HeldAsker w.pending.val hs by_) :
    ¬ MayTable w hs by_ .Remove ∧ ¬ MayTable w hs by_ .Grant ∧ ¬ MayTable w hs by_ .Redirect ∧
      ¬ MayTable w hs by_ .Dispute := by
  unfold MayTable
  by_cases hT : HeldTarget w.pending.val hs by_ <;> simp [hr, hT, hA]

/-- While any ask of the account is held, no way but the root grants or redirects. -/
theorem may_frozen_no_grant (w : signin.Ways) (hs : List signin.HoldRef) (by_ : Key)
    (hr : by_ ≠ w.root) (hF : Frozen w.pending.val hs) :
    ¬ MayTable w hs by_ .Grant ∧ ¬ MayTable w hs by_ .Redirect := by
  unfold MayTable
  by_cases hT : HeldTarget w.pending.val hs by_ <;> simp [hr, hT, hF]

/-- A way whose ask was disputed loses only the power to remove (and to finish its own asks):
(its removal not asked or held, no ask of its held, the account not frozen), it still uses, signs
in, contests, disputes, grants, redirects and witnesses. -/
theorem may_disputed_asker_only_loses_remove (w : signin.Ways) (hs : List signin.HoldRef)
    (by_ : Key) (hr : by_ ≠ w.root) (hN : ¬ TempWay w by_) (hD : DisputedAsker w.pending.val by_)
    (hT : ¬ HeldTarget w.pending.val hs by_) (hA : ¬ HeldAsker w.pending.val hs by_)
    (hF : ¬ Frozen w.pending.val hs) (hQ : ¬ AskedOf w.pending.val by_) :
    ¬ MayTable w hs by_ .Remove ∧ (∀ since, ¬ MayTable w hs by_ (.Finish since)) ∧
      ∀ pw, pw ≠ .Remove → (∀ since, pw ≠ .Finish since) → MayTable w hs by_ pw := by
  have hH : ¬ AskedHard w.pending.val w.root by_ := by
    rintro ⟨p, hp, -, -⟩; exact hQ ⟨p, (pendingOf_some hp).1, (pendingOf_some hp).2⟩
  refine ⟨?_, fun since => ?_, fun pw hpw hfin => ?_⟩
  · unfold MayTable; simp [hr, hT, hD, hN]
  · unfold MayTable; simp [hr, hT, hD, hN]
  · cases pw
    case Finish since => exact absurd rfl (hfin since)
    all_goals (unfold MayTable; right; right; refine ⟨hN, fun h => absurd h hT, fun _ => ?_⟩; simp_all)

/-- A way whose removal a device asked (not to be contested) never witnesses a new root. -/
theorem may_witness_not_asked_by_device (w : signin.Ways) (hs : List signin.HoldRef) (by_ : Key)
    (hr : by_ ≠ w.root) (hA : AskedHard w.pending.val w.root by_) : ¬ MayTable w hs by_ .Witness := by
  unfold MayTable
  by_cases hT : HeldTarget w.pending.val hs by_ <;> simp [hr, hT, hA]

/-- A way asked of after it asked still finishes its own ask: its removal of another, begun at
`since`, completes when its own removal was asked later (unless an ask of its is held or
disputed, or its own removal is held). -/
theorem may_finish_begun_before (w : signin.Ways) (hs : List signin.HoldRef) (by_ : Key)
    (since : U64) (hN : ¬ TempWay w by_) (hT : ¬ HeldTarget w.pending.val hs by_)
    (hA : ¬ HeldAsker w.pending.val hs by_)
    (hD : ¬ DisputedAsker w.pending.val by_) (hL : AskedSince w.pending.val by_ since) :
    MayTable w hs by_ (.Finish since) := by
  unfold MayTable
  right; right
  exact ⟨hN, fun h => absurd h hT, fun _ => ⟨hA, hD, fun _ => hL⟩⟩

/-- No single device silences another: a way whose removal is not held may always use the
account and contest, whatever removal of it is asked or disputed (a temporary way only uses). -/
theorem may_one_device_silences_none (w : signin.Ways) (hs : List signin.HoldRef) (by_ : Key)
    (hN : ¬ TempWay w by_) (hT : ¬ HeldTarget w.pending.val hs by_) :
    MayTable w hs by_ .Use ∧ MayTable w hs by_ .Contest := by
  unfold MayTable
  simp [hT, hN]

/-- A temporary way (the Commonty USB) uses, and grants, removes, redirects, witnesses,
contests, disputes and signs in with a password nothing, whatever its state. -/
theorem may_temporary_only_uses (w : signin.Ways) (hs : List signin.HoldRef) (by_ : Key)
    (pw : signin.Power) (hr : by_ ≠ w.root) (hW : TempWay w by_) :
    MayTable w hs by_ pw ↔ pw = .Use := by
  unfold MayTable
  simp [hr, hW]

/-- A names-log entry passes the sign-in rule only when its signer speaks for it. -/
theorem signin.check_entry_speaker (s : signin.SignIn) (n : log.Names) (e : log.Entry) (k : Key) :
    signin.check_entry s n e k ⦃ r => r = .Ok () → SpeakerOk s n e.signer k ⦄ := by
  unfold signin.check_entry
  step as ⟨ b, hb ⟩
  split
  · have hs := hb.1 ‹_›
    step as ⟨ c, hc ⟩
    simp only [signin.entry_power]
    cases hact : e.action <;> simp only [hact, bind_ok]
    all_goals
      step as ⟨ r, hr ⟩
      rcases r with ⟨⟩ | er
      · simp only [core.result.Result.Insts.CoreOpsTry.branch, bind_ok]
        repeat' first
          | (rw [WP.spec_ok]; exact fun _ => hs)
          | (simp only [bind_ok, Bool.false_eq_true, ↓reduceIte])
          | split
          | (step as ⟨ c2, hc2 ⟩)
      · simp only [core.result.Result.Insts.CoreOpsTry.branch, bind_ok]
        rw [from_residual_err_any, WP.spec_ok]; simp
  · rw [WP.spec_ok]; simp

/-- `check_register`, as the model's `register`. -/
def RegisterOK (s : signin.SignIn) (n : log.Names) (st : signin.Step) (root : Key)
    (w : signin.Way) : Prop :=
  (Member n st.account ∨ GuestMember n st.account) ∧
    (∀ x ∈ s.accounts.val, x.account ≠ st.account) ∧
    st.«by» = st.account ∧ w.kind.val ≤ 3 ∧ st.proven = true ∧ root ≠ w.key ∧ FreeWay s n w.key ∧
    (root = st.account ∨ FreeWay s n root)

@[step]
theorem signin.check_register_spec (s : signin.SignIn) (n : log.Names) (st : signin.Step)
    (root : Key) (w : signin.Way) :
    signin.check_register s n st root w ⦃ r => r = .Ok () ↔ RegisterOK s n st root w ⦄ := by
  unfold signin.check_register RegisterOK signin.kind_ok
  step as ⟨ m, hm ⟩
  by_cases hmt : m = true
  · rw [if_pos hmt]
    have hacc : Member n st.account ∨ GuestMember n st.account := Or.inl (hm.1 ‹_›)
    try simp only [bind_ok, bind_tc_ok, ↓reduceIte, Bool.false_eq_true]
    step as ⟨ o1, ho1 ⟩
    rcases o1 with _ | y
    · dsimp only; try simp only [bind_ok, bind_tc_ok, ↓reduceIte, Bool.false_eq_true]
      step as ⟨ b2, hb2 ⟩
      split
      · have hby := hb2.1 ‹_›
        simp only [signin.TEMPORARY]
        split
        · rename_i hk
          split
          · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
            rename_i hk4; exact fun _ _ _ h => absurd h (by scalar_tac)
          rename_i hk4
          split
          · rename_i hp
            step as ⟨ b4, hb4 ⟩
            split
            · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
              exact fun _ _ _ _ _ h => absurd (hb4.1 ‹_›) h
            · step as ⟨ b5, hb5 ⟩
              split
              · step as ⟨ b6, hb6 ⟩
                split
                · rw [WP.spec_ok]; simp only [true_iff]
                  exact ⟨hacc, ho1, hby, by scalar_tac, hp, fun h => ‹¬ b4 = true› (hb4.2 h),
                    hb5.1 ‹_›, Or.inl (hb6.1 ‹_›)⟩
                · step as ⟨ b7, hb7 ⟩
                  split
                  · rw [WP.spec_ok]; simp only [true_iff]
                    exact ⟨hacc, ho1, hby, by scalar_tac, hp, fun h => ‹¬ b4 = true› (hb4.2 h),
                      hb5.1 ‹_›, Or.inr (hb7.1 ‹_›)⟩
                  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
                    intro _ _ _ _ _ _ _ h
                    rcases h with h | h
                    · exact ‹¬ b6 = true› (hb6.2 h)
                    · exact ‹¬ b7 = true› (hb7.2 h)
              · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
                exact fun _ _ _ _ _ _ h => absurd (hb5.2 h) ‹_›
          · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
            rename_i hp; exact fun _ _ _ _ h => absurd h (by simpa using hp)
        · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
          rename_i hk; exact fun _ _ _ h => absurd h (by scalar_tac)
      · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
        exact fun _ _ h => absurd (hb2.2 h) ‹_›
    · obtain ⟨hy, hya, -⟩ := ho1
      dsimp only; try simp only [bind_ok, bind_tc_ok, ↓reduceIte, Bool.false_eq_true]
      simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]
      exact fun _ h => absurd hya (h _ (List.getElem_mem hy))
  · rw [if_neg hmt]
    step as ⟨ g, hg ⟩
    by_cases hgt : g = true
    · rw [if_pos hgt]
      have hacc : Member n st.account ∨ GuestMember n st.account := Or.inr (hg.1 ‹_›)
      try simp only [bind_ok, bind_tc_ok, ↓reduceIte, Bool.false_eq_true]
      step as ⟨ o1, ho1 ⟩
      rcases o1 with _ | y
      · dsimp only; try simp only [bind_ok, bind_tc_ok, ↓reduceIte, Bool.false_eq_true]
        step as ⟨ b2, hb2 ⟩
        split
        · have hby := hb2.1 ‹_›
          simp only [signin.TEMPORARY]
          split
          · rename_i hk
            split
            · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
              rename_i hk4; exact fun _ _ _ h => absurd h (by scalar_tac)
            rename_i hk4
            split
            · rename_i hp
              step as ⟨ b4, hb4 ⟩
              split
              · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
                exact fun _ _ _ _ _ h => absurd (hb4.1 ‹_›) h
              · step as ⟨ b5, hb5 ⟩
                split
                · step as ⟨ b6, hb6 ⟩
                  split
                  · rw [WP.spec_ok]; simp only [true_iff]
                    exact ⟨hacc, ho1, hby, by scalar_tac, hp, fun h => ‹¬ b4 = true› (hb4.2 h),
                      hb5.1 ‹_›, Or.inl (hb6.1 ‹_›)⟩
                  · step as ⟨ b7, hb7 ⟩
                    split
                    · rw [WP.spec_ok]; simp only [true_iff]
                      exact ⟨hacc, ho1, hby, by scalar_tac, hp, fun h => ‹¬ b4 = true› (hb4.2 h),
                        hb5.1 ‹_›, Or.inr (hb7.1 ‹_›)⟩
                    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
                      intro _ _ _ _ _ _ _ h
                      rcases h with h | h
                      · exact ‹¬ b6 = true› (hb6.2 h)
                      · exact ‹¬ b7 = true› (hb7.2 h)
                · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
                  exact fun _ _ _ _ _ _ h => absurd (hb5.2 h) ‹_›
            · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
              rename_i hp; exact fun _ _ _ _ h => absurd h (by simpa using hp)
          · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
            rename_i hk; exact fun _ _ _ h => absurd h (by scalar_tac)
        · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
          exact fun _ _ h => absurd (hb2.2 h) ‹_›
      · obtain ⟨hy, hya, -⟩ := ho1
        dsimp only; try simp only [bind_ok, bind_tc_ok, ↓reduceIte, Bool.false_eq_true]
        simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]
        exact fun _ h => absurd hya (h _ (List.getElem_mem hy))
    · rw [if_neg hgt, WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
      intro h1; rcases h1 with h1 | h1
      · exact absurd (hm.2 h1) ‹_›
      · exact absurd (hg.2 h1) ‹_›

/-- Room in memory: no registration's removed list near `usize::MAX` (inputs fit in memory). -/
def WaysCaps (s : signin.SignIn) : Prop := ∀ w ∈ s.accounts.val, w.removed.val.length + 32 ≤ Usize.max

/-- `check_add` (with the registration found, a fresh sequence number): the model's `add`. -/
def AddRules (s : signin.SignIn) (n : log.Names) (w : signin.Ways) (x : signin.Way) (by_ : Key)
    (proven : Bool) : Prop :=
  Speaks w by_ ∧ MayTable w [] by_ .Grant ∧ x.kind.val ≤ 4 ∧ proven = true ∧ FreeWay s n x.key ∧
    w.ways.val.length < 32 ∧
    (if by_ ∈ w.vouched.val then w.vouched_adds.val else w.other_adds.val) < 256

@[step]
theorem signin.check_add_spec (s : signin.SignIn) (n : log.Names) (a : Usize) (x : signin.Way)
    (k : Key) (p : Bool) (ha : a.val < s.accounts.length) (hc : WaysCaps s) :
    signin.check_add s n a x k p ⦃ r =>
      r = .Ok () ↔ AddRules s n (s.accounts.val[a.val]'(by scalar_tac)) x k p ⦄ := by
  unfold signin.check_add AddRules signin.kind_ok
  step as ⟨ w, hw ⟩
  have hroom : w.removed.val.length + 32 ≤ Usize.max := by
    rw [hw]; exact hc _ (List.getElem_mem _)
  rw [← hw]
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ s1, hs1 ⟩
    step as ⟨ q, hq ⟩
    rcases q with ⟨⟩ | er
    swap
    · have hm : ¬ MayTable w [] k .Grant := fun h => by
        have := hq.mpr (by simpa [hs1] using h); cases this
      step as ⟨ cf, hcf ⟩
      rw [hcf]; dsimp only
      rw [from_residual_err_any, WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
      exact fun _ h => absurd h hm
    have hna : MayTable w [] k .Grant := by simpa [hs1] using hq.mp rfl
    step as ⟨ cf, hcf ⟩
    rw [hcf]; dsimp only
    simp only [signin.TEMPORARY]
    split
    · split
      · step as ⟨ b2, hb2 ⟩
        split
        · simp only [alloc.vec.Vec.len, signin.MAX_WAYS, signin.MAX_ADDS]
          split
          · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
            intro _ _ _ _ _ h; scalar_tac
          · step as ⟨ b3, hb3 ⟩
            simp only [Vec.deref_val] at hb3
            have hadds : (if b3 = true then ok w.vouched_adds else ok w.other_adds) =
                ok (if k ∈ w.vouched.val then w.vouched_adds else w.other_adds) := by
              by_cases h : b3 = true
              · simp [h, hb3.mp h]
              · have : k ∉ w.vouched.val := fun e => h (hb3.mpr e)
                simp [h, this]
            rw [hadds]; simp only [bind_ok]
            by_cases hk : k ∈ w.vouched.val
            all_goals simp only [hk, ↓reduceIte]
            all_goals split
            all_goals first
              | (rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
                 intro _ _ _ _ _ _ h; scalar_tac)
              | (rw [WP.spec_ok]; simp only [true_iff]
                 exact ⟨hb.1 ‹_›, hna, by scalar_tac, by assumption, hb2.1 ‹_›, by scalar_tac, by scalar_tac⟩)
        · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
          exact fun _ _ _ _ h => absurd (hb2.2 h) ‹_›
      · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
        rename_i hp; exact fun _ _ _ h => absurd h (by simpa using hp)
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
      exact fun _ _ h => absurd h (by scalar_tac)
  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
    exact fun h => absurd (hb.2 h) ‹_›

/-- When the removal of `k` was asked, if it was (`pending_since`). -/
def PendingSince (l : List signin.Pending) (k : Key) : Option U64 :=
  (l.find? fun p => decide (p.key = k)).map (·.since)

@[step]
theorem signin.pending_since_loop_spec (v : Slice signin.Pending) (k : Key) (i : Usize)
    (hi : i.val ≤ v.length) :
    signin.pending_since_loop v k i ⦃ r => r = PendingSince (v.val.drop i.val) k ⦄ := by
  unfold signin.pending_since_loop
  simp only []
  split
  · have hil : i.val < v.val.length := by scalar_tac
    have hd : v.val.drop i.val = v.val[i.val] :: v.val.drop (i.val + 1) :=
      List.drop_eq_getElem_cons hil
    step as ⟨ p, hp ⟩
    unfold signin.pending_is
    step as ⟨ b, hb ⟩
    rw [hd]
    split
    · rename_i hbt
      rw [WP.spec_ok]; simp [PendingSince, ← hp, hb.mp hbt]
    · rename_i hbt
      have : ¬ p.key = k := fun h => hbt (hb.mpr h)
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hi2]; simp [PendingSince, ← hp, this]
  · have : v.val.drop i.val = [] := by simp; scalar_tac
    rw [WP.spec_ok, this]; rfl
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.pending_since_spec (v : Slice signin.Pending) (k : Key) :
    signin.pending_since v k ⦃ r => r = PendingSince v.val k ⦄ := by
  unfold signin.pending_since
  step as ⟨ r, hr ⟩
  simpa using hr

@[step]
theorem signin.ROTATION_MOST_spec : signin.ROTATION_MOST ⦃ x => x.val = 172800 ⦄ := by
  unfold signin.ROTATION_MOST; step*

@[step]
theorem signin.WAIT_spec : signin.WAIT ⦃ x => x.val = 604800 ⦄ := by
  unfold signin.WAIT; step*


/-- A removal asked at `since` is still waiting at log time `at`: less than a week (604800 s)
later (`WAIT`, saturating). -/
def Waits (since «at» : U64) : Prop := «at».val < min U64.max (since.val + 604800)

-- An ask at log time `at` waits for the hour since the last one (`ASK_EVERY`).
def AskWaits (asked «at» : U64) : Prop := asked.val ≠ 0 ∧ «at».val < min U64.max (asked.val + 3600)

/-- `completes`: an asked removal completes at once by the root when a vouched way asked (not
the root's own, not an unvouched way's: the root never hurries those); otherwise, not disputed,
once its wait is over (saturating), by the one that asked. -/
def Completes (w : signin.Ways) (p : signin.Pending) (by_ : Key) («at» : U64) : Prop :=
  (by_ = w.root ∧ p.contestable = false ∧ p.«by» ≠ w.root) ∨
    (p.disputed = false ∧ min U64.max (p.since.val + p.wait.val) ≤ «at».val ∧ by_ = p.«by»)

/-- How many removals `k` asked since the last rotation (`asks_of`): its count, else none. -/
def AsksOf (l : List signin.AskCount) (k : Key) : U64 :=
  match l.find? (fun c => decide (c.«by» = k)) with
  | some c => c.n
  | none => 0#u64

@[step]
theorem signin.asks_of_loop_spec (v : Slice signin.AskCount) (k : Key) (i : Usize)
    (hi : i.val ≤ v.length) :
    signin.asks_of_loop v k i ⦃ r => r = AsksOf (v.val.drop i.val) k ⦄ := by
  unfold signin.asks_of_loop
  simp only []
  split
  · have hil : i.val < v.val.length := by scalar_tac
    have hd : v.val.drop i.val = v.val[i.val] :: v.val.drop (i.val + 1) :=
      List.drop_eq_getElem_cons hil
    step as ⟨ c, hc ⟩
    step as ⟨ b, hb ⟩
    rw [hd]
    split
    · rename_i hbt
      rw [WP.spec_ok]; simp [AsksOf, ← hc, hb.mp hbt]
    · rename_i hbt
      have : ¬ c.«by» = k := fun h => hbt (hb.mpr h)
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hi2]; simp [AsksOf, ← hc, this]
  · have : v.val.drop i.val = [] := by simp; scalar_tac
    rw [WP.spec_ok, this]; rfl
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.asks_of_spec (v : Slice signin.AskCount) (k : Key) :
    signin.asks_of v k ⦃ r => r = AsksOf v.val k ⦄ := by
  unfold signin.asks_of
  step as ⟨ r, hr ⟩
  simpa using hr

/-- `may_ask`: a vouched way (or one a vouched way added) asks at any time; the root or an
unvouched way at most once an hour, and an unvouched way never again of a way whose removal was
contested. -/
def MayAsk (w : signin.Ways) (k by_ : Key) («at» : U64) : Prop :=
  (by_ ≠ w.root → (AsksOf w.asks.val by_).val < 256) ∧ ((by_ ∈ w.vouched.val ∨ by_ ∈ w.endorsed.val) ∨
    ((by_ = w.root ∨ k ∉ w.contested.val) ∧ ¬ AskWaits w.asked_at «at»))

/-- The asker's own completion of `p`, once its wait is over: the right half of `Completes`. -/
theorem completes_tail (p : signin.Pending) (by_ : Key) («at» : U64) (L : Prop) (hL : ¬ L) :
    (do
      if p.disputed then ok (core.result.Result.Err signin.SignInRefused.Waiting)
      else
        let i ← lift (core.num.U64.saturating_add p.since p.wait)
        if «at» < i then ok (core.result.Result.Err signin.SignInRefused.Waiting)
        else
          let b1 ← log.same_key by_ p.«by»
          if b1 then ok (core.result.Result.Ok ())
          else ok (core.result.Result.Err signin.SignInRefused.Waiting)) ⦃ r =>
      r = .Ok () ↔ L ∨ (p.disputed = false ∧ min U64.max (p.since.val + p.wait.val) ≤ «at».val ∧
        by_ = p.«by») ⦄ := by
  have hsat := saturating_add_val p.since p.wait
  split
  · rename_i hd
    rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_or, not_and]
    exact ⟨hL, fun h => by simp [hd] at h⟩
  · rename_i hd
    simp only [lift, bind_ok]
    split
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_or, not_and]
      exact ⟨hL, fun _ h => by scalar_tac⟩
    · step as ⟨ b1, hb1 ⟩
      split
      · rw [WP.spec_ok]; simp only [true_iff]
        exact Or.inr ⟨by simpa using hd, by scalar_tac, hb1.mp ‹_›⟩
      · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_or, not_and]
        exact ⟨hL, fun _ _ h => ‹¬ b1 = true› (hb1.mpr h)⟩

@[step]
theorem signin.completes_spec (w : signin.Ways) (p : signin.Pending) (by_ : Key) («at» : U64) :
    signin.completes w p by_ «at» ⦃ r => r = .Ok () ↔ Completes w p by_ «at» ⦄ := by
  unfold signin.completes Completes
  step as ⟨ b, hb ⟩
  split
  · rename_i hbt
    have hbr := hb.mp hbt
    split
    · rename_i hc
      exact completes_tail p by_ «at» _ (fun h => by simp [hc] at h)
    · rename_i hc
      step as ⟨ b1, hb1 ⟩
      split
      · rename_i hb1t
        exact completes_tail p by_ «at» _ (fun h => h.2.2 (hb1.mp hb1t))
      · rename_i hb1t
        rw [WP.spec_ok]; simp only [true_iff]
        exact Or.inl ⟨hbr, by simpa using hc, fun h => hb1t (hb1.mpr h)⟩
  · rename_i hbt
    exact completes_tail p by_ «at» _ (fun h => hbt (hb.mpr h.1))

theorem ask_hour (w : signin.Ways) («at» : U64) :
    (if w.asked_at = 0#u64 then ok (core.result.Result.Ok ())
     else do
       let i ← lift (core.num.U64.saturating_add w.asked_at signin.ASK_EVERY)
       if «at» < i then ok (core.result.Result.Err signin.SignInRefused.Waiting)
       else ok (core.result.Result.Ok ())) ⦃ r =>
      r = .Ok () ↔ ¬ AskWaits w.asked_at «at» ⦄ := by
  unfold AskWaits
  split
  · rename_i h0
    rw [WP.spec_ok]; simp only [true_iff]
    exact fun h => h.1 (by simp [h0])
  · rename_i h0
    simp only [signin.ASK_EVERY, lift, bind_ok]
    have hsat := saturating_add_val w.asked_at 3600#u64
    split
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and, not_not]
      exact fun _ => by scalar_tac
    · rw [WP.spec_ok]; simp only [true_iff]
      exact fun h => by scalar_tac

@[step]
theorem signin.may_ask_spec (w : signin.Ways) (k by_ : Key) («at» : U64) :
    signin.may_ask w k by_ «at» ⦃ r => r = .Ok () ↔ MayAsk w k by_ «at» ⦄ := by
  unfold signin.may_ask MayAsk
  step as ⟨ b, hb ⟩
  split
  · rename_i hbt
    have hr := hb.mp hbt
    step as ⟨ c, hc ⟩
    split
    · rw [WP.spec_ok]; exact ⟨fun _ => ⟨fun h => absurd hr h, Or.inl (hc.mp ‹_›)⟩, fun _ => rfl⟩
    · have hnv : ¬ (by_ ∈ w.vouched.val ∨ by_ ∈ w.endorsed.val) := fun h => ‹¬ c = true› (hc.mpr h)
      try simp only [hbt, ↓reduceIte]
      apply WP.spec_mono (ask_hour w «at»)
      intro r h; rw [h]
      exact ⟨fun h => ⟨fun e => absurd hr e, Or.inr ⟨Or.inl hr, h⟩⟩,
        fun h => h.2.elim (fun h => absurd h hnv) (fun h => h.2)⟩
  · rename_i hbt
    have hr : by_ ≠ w.root := fun h => hbt (hb.mpr h)
    have hbf : b = false := by simpa using hbt
    step as ⟨ i, hi ⟩
    simp only [Vec.deref_val] at hi
    simp only [signin.MAX_ADDS]
    split
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
      intro h; have := h hr; rw [← hi] at this; scalar_tac
    · have hroom : (AsksOf w.asks.val by_).val < 256 := by rw [← hi]; scalar_tac
      step as ⟨ c, hc ⟩
      split
      · rw [WP.spec_ok]; exact ⟨fun _ => ⟨fun _ => hroom, Or.inl (hc.mp ‹_›)⟩, fun _ => rfl⟩
      · have hnv : ¬ (by_ ∈ w.vouched.val ∨ by_ ∈ w.endorsed.val) := fun h => ‹¬ c = true› (hc.mpr h)
        try simp only [hbf, Bool.false_eq_true, ↓reduceIte]
        step as ⟨ d, hd ⟩
        simp only [Vec.deref_val] at hd
        split
        · have hkc : k ∈ w.contested.val := hd.mp ‹_›
          rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
          rintro ⟨-, h | ⟨h | h, -⟩⟩
          · exact hnv h
          · exact hr h
          · exact h hkc
        · have hk : k ∉ w.contested.val := fun h => ‹¬ d = true› (hd.mpr h)
          apply WP.spec_mono (ask_hour w «at»)
          intro r h; rw [h]
          exact ⟨fun h => ⟨fun _ => hroom, Or.inr ⟨Or.inr hk, h⟩⟩,
            fun h => h.2.elim (fun h => absurd h hnv) (fun h => h.2)⟩

/-- The root is never refused by the count: whatever the counts, it may ask exactly when a
way that asks without one could (`MayAsk` without its first condition). -/
theorem may_ask_root_not_counted (w : signin.Ways) (k : Key) («at» : U64) (c : alloc.vec.Vec signin.AskCount) :
    MayAsk w k w.root «at» ↔ MayAsk { w with asks := c } k w.root «at» := by
  simp [MayAsk]

/-- A way's count stops only that way: with other counts changed but its own the same, it may
ask exactly as before. Each way other than the root asks at most `MAX_ADDS` (256) removals
between rotations (a rotation empties the counts: `RootMovedAt`). -/
theorem may_ask_own_count (w : signin.Ways) (k by_ : Key) («at» : U64)
    (c : alloc.vec.Vec signin.AskCount) (h : AsksOf c.val by_ = AsksOf w.asks.val by_) :
    MayAsk w k by_ «at» ↔ MayAsk { w with asks := c } k by_ «at» := by
  simp [MayAsk, h]

theorem may_ask_bounded (w : signin.Ways) (k by_ : Key) («at» : U64) (hr : by_ ≠ w.root)
    (h : MayAsk w k by_ «at») : (AsksOf w.asks.val by_).val < 256 := h.1 hr

/-- `check_remove`: speaks, listed; a temporary way removing itself, taken at once; otherwise
not itself, not barred (its own removal asked, or an ask of its disputed); and a vouched way only
by an ask: completed as `Completes` says, or asked when `MayAsk`. Nothing about room. -/
def RemoveRules (w : signin.Ways) (k by_ : Key) («at» : U64) : Prop :=
  Speaks w by_ ∧ (∃ x ∈ w.ways.val, x.key = k) ∧
    ((k = by_ ∧ TempWay w k) ∨
     (k ≠ by_ ∧ MayTable w [] by_ (RemovePower w k by_) ∧
      (k ∈ w.vouched.val → match PendingOf w.pending.val k with
        | some p => Completes w p by_ «at»
        | none => MayAsk w k by_ «at»)))

@[step]
theorem signin.check_remove_spec (s : signin.SignIn) (a : Usize) (k by_ : Key) («at» : U64)
    (ha : a.val < s.accounts.length) :
    signin.check_remove s a k by_ «at» ⦃ r => r = .Ok () ↔
      RemoveRules (s.accounts.val[a.val]'(by scalar_tac)) k by_ «at» ⦄ := by
  unfold signin.check_remove RemoveRules
  step as ⟨ w, hw ⟩
  rw [← hw]
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ c, hc ⟩
    simp only [Vec.deref_val] at hc
    split
    · step as ⟨ d, hd ⟩
      split
      · have hkb : k = by_ := hd.1 ‹_›
        step as ⟨ tw, htw ⟩
        simp only [Vec.deref_val] at htw
        split
        · rw [WP.spec_ok]; simp only [true_iff]
          exact ⟨hb.1 ‹_›, hc.1 ‹_›, Or.inl ⟨hkb, htw.mp ‹_›⟩⟩
        · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
          refine fun _ _ h => h.elim (fun h => ‹¬ tw = true› (htw.mpr h.2)) (fun h => h.1 hkb)
      · have hkb : k ≠ by_ := fun h => ‹¬ d = true› (hd.2 h)
        step as ⟨ s2, hs2 ⟩
        step as ⟨ pw, hpw ⟩
        subst hpw
        step as ⟨ e, he ⟩
        rcases e with ⟨⟩ | er
        swap
        · have hm : ¬ MayTable w [] by_ (RemovePower w k by_) := fun h => by
            have := he.mpr (by simpa [hs2] using h); cases this
          step as ⟨ cf, hcf ⟩
          rw [hcf]; dsimp only
          rw [from_residual_err_any, WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
          exact fun _ _ h => h.elim (fun h => hkb h.1) (fun h => hm h.2.1)
        · have hnb : MayTable w [] by_ (RemovePower w k by_) := by simpa [hs2] using he.mp rfl
          step as ⟨ cf, hcf ⟩
          rw [hcf]; dsimp only
          step as ⟨ f, hf ⟩
          simp only [Vec.deref_val] at hf
          split
          · rename_i hft
            have hkv : k ∈ w.vouched.val := hf.mp hft
            step as ⟨ o, ho ⟩
            simp only [Vec.deref_val] at ho
            rcases o with _ | p
            · apply WP.spec_mono (signin.may_ask_spec w k by_ «at»)
              intro r hr; rw [hr, ← ho]
              exact ⟨fun h => ⟨hb.1 ‹_›, hc.1 ‹_›, Or.inr ⟨hkb, hnb, fun _ => h⟩⟩,
                fun h => h.2.2.elim (fun h => absurd h.1 hkb) (fun h => h.2.2 hkv)⟩
            · apply WP.spec_mono (signin.completes_spec w p by_ «at»)
              intro r hr; rw [hr, ← ho]
              exact ⟨fun h => ⟨hb.1 ‹_›, hc.1 ‹_›, Or.inr ⟨hkb, hnb, fun _ => h⟩⟩,
                fun h => h.2.2.elim (fun h => absurd h.1 hkb) (fun h => h.2.2 hkv)⟩
          · rename_i hft
            rw [WP.spec_ok]; simp only [true_iff]
            exact ⟨hb.1 ‹_›, hc.1 ‹_›, Or.inr ⟨hkb, hnb, fun h => absurd (hf.mpr h) hft⟩⟩
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
      exact fun _ h => absurd (hc.2 h) ‹_›
  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
    exact fun h => absurd (hb.2 h) ‹_›

/-- `check_cancel`: the root in force, of a removal asked. -/
def CancelRules (w : signin.Ways) (k by_ : Key) : Prop :=
  w.root = by_ ∧ ∃ p, PendingOf w.pending.val k = some p

@[step]
theorem signin.check_cancel_spec (s : signin.SignIn) (a : Usize) (k by_ : Key)
    (ha : a.val < s.accounts.length) :
    signin.check_cancel s a k by_ ⦃ r =>
      r = .Ok () ↔ CancelRules (s.accounts.val[a.val]'(by scalar_tac)) k by_ ⦄ := by
  unfold signin.check_cancel CancelRules
  step as ⟨ w, hw ⟩
  rw [← hw]
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | p
    · simp only [↓reduceIte, bind_ok]
      rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and, not_exists]
      intro _ q hq; rw [← ho] at hq; cases hq
    · simp only [Bool.false_eq_true, ↓reduceIte, bind_ok]
      rw [WP.spec_ok]; simp only [true_iff]
      exact ⟨hb.mp ‹_›, p, ho.symm⟩
  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
    exact fun h => absurd (hb.mpr h) ‹_›

/-- `check_dispute`: a vouched way, of a vouched way's ask (not the root's, not contestable),
not disputed yet, and not its own. -/
def DisputeRules (w : signin.Ways) (k by_ : Key) : Prop :=
  by_ ∈ w.vouched.val ∧ MayTable w [] by_ .Dispute ∧ ∃ p, PendingOf w.pending.val k = some p ∧ p.contestable = false ∧
    p.disputed = false ∧ p.«by» ≠ w.root ∧ p.«by» ≠ by_ ∧ p.key ≠ by_

@[step]
theorem signin.check_dispute_spec (s : signin.SignIn) (a : Usize) (k by_ : Key)
    (ha : a.val < s.accounts.length) :
    signin.check_dispute s a k by_ ⦃ r =>
      r = .Ok () ↔ DisputeRules (s.accounts.val[a.val]'(by scalar_tac)) k by_ ⦄ := by
  unfold signin.check_dispute DisputeRules
  step as ⟨ w, hw ⟩
  rw [← hw]
  step as ⟨ b, hb ⟩
  simp only [Vec.deref_val] at hb
  split
  · step as ⟨ s2, hs2 ⟩
    step as ⟨ e, he ⟩
    rcases e with ⟨⟩ | er
    swap
    · have hm : ¬ MayTable w [] by_ .Dispute := fun h => by
        have := he.mpr (by simpa [hs2] using h); cases this
      step as ⟨ cf, hcf ⟩
      rw [hcf]; dsimp only
      rw [from_residual_err_any, WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
      exact fun _ h => absurd h hm
    have hmay : MayTable w [] by_ .Dispute := by simpa [hs2] using he.mp rfl
    step as ⟨ cf, hcf ⟩
    rw [hcf]; dsimp only
    step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | p
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and, not_exists]
      intro _ _ q hq; rw [← ho] at hq; cases hq
    · simp only []
      have hb' := hb.mp ‹_›
      split
      · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
        rintro ⟨_, _, q, hq, h1, -⟩; rw [← ho] at hq; cases hq; simp_all
      · split
        · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
          rintro ⟨_, _, q, hq, -, h2, -⟩; rw [← ho] at hq; cases hq; simp_all
        · step as ⟨ b1, hb1 ⟩
          split
          · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
            rintro ⟨_, _, q, hq, -, -, h3, -⟩; rw [← ho] at hq; cases hq; exact h3 (hb1.mp ‹_›)
          · step as ⟨ b2, hb2 ⟩
            split
            · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
              rintro ⟨_, _, q, hq, -, -, -, h4, -⟩; rw [← ho] at hq; cases hq; exact h4 (hb2.mp ‹_›)
            · step as ⟨ b3, hb3 ⟩
              split
              · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
                rintro ⟨_, _, q, hq, -, -, -, -, h5⟩; rw [← ho] at hq; cases hq; exact h5 (hb3.mp ‹_›)
              · rw [WP.spec_ok]; simp only [true_iff]
                refine ⟨hb', hmay, p, ho.symm, by simpa using ‹¬ p.contestable = true›,
                  by simpa using ‹¬ p.disputed = true›, fun h => ‹¬ b1 = true› (hb1.mpr h),
                  fun h => ‹¬ b2 = true› (hb2.mpr h), fun h => ‹¬ b3 = true› (hb3.mpr h)⟩
  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
    exact fun h => absurd (hb.mpr h) ‹_›

/-- `check_root` (with the registration found, a fresh sequence number): only the root in force,
co-signed by the new root, witnessed by a listed way that is vouched (any listed way when none
is), to a key nobody uses or waits for, with room for the old root among the removed. -/
@[step]
theorem signin.device_way_loop_spec (v : Slice signin.Way) (k : Key) (i : Usize) (hi : i.val ≤ v.length) :
    signin.device_way_loop v k i ⦃ b => b = true ↔
      ∃ x ∈ v.val.drop i.val, x.key = k ∧ x.kind = signin.DEVICE ⦄ := by
  unfold signin.device_way_loop
  simp only []
  split
  · have hil : i.val < v.val.length := by scalar_tac
    have hd : v.val.drop i.val = v.val[i.val] :: v.val.drop (i.val + 1) := List.drop_eq_getElem_cons hil
    step as ⟨ x, hx ⟩
    step as ⟨ b, hb ⟩
    rw [hd]
    split
    · rename_i hbt
      split
      · rename_i hk
        rw [WP.spec_ok]; simp only [true_iff]
        exact ⟨x, by rw [hx]; exact List.mem_cons_self .., hb.mp hbt, hk⟩
      · rename_i hk
        step as ⟨ i2, hi2 ⟩
        step as ⟨ r, hr ⟩
        rw [hr, hi2]
        constructor
        · rintro ⟨y, hy, h1, h2⟩; exact ⟨y, List.mem_cons_of_mem _ hy, h1, h2⟩
        · rintro ⟨y, hy, h1, h2⟩
          rcases List.mem_cons.mp hy with rfl | hy
          · rw [← hx] at h2; exact absurd h2 hk
          · exact ⟨y, hy, h1, h2⟩
    · rename_i hbt
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hi2]
      constructor
      · rintro ⟨y, hy, h1, h2⟩; exact ⟨y, List.mem_cons_of_mem _ hy, h1, h2⟩
      · rintro ⟨y, hy, h1, h2⟩
        rcases List.mem_cons.mp hy with rfl | hy
        · rw [← hx] at h1; exact absurd (hb.mpr h1) hbt
        · exact ⟨y, hy, h1, h2⟩
  · have : v.val.drop i.val = [] := by simp; scalar_tac
    rw [WP.spec_ok, this]; simp
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.device_way_spec (v : Slice signin.Way) (k : Key) :
    signin.device_way v k ⦃ b => b = true ↔ ∃ x ∈ v.val, x.key = k ∧ x.kind = signin.DEVICE ⦄ := by
  unfold signin.device_way
  step as ⟨ r, hr ⟩
  simpa using hr

def RootRules (s : signin.SignIn) (n : log.Names) (w : signin.Ways) (k wit by_ : Key)
    (proven : Bool) («at» «until» : U64) : Prop :=
  w.root = by_ ∧ proven = true ∧ «at».val ≤ «until».val ∧ «until».val - «at».val ≤ 172800 ∧
    (∃ x ∈ w.ways.val, x.key = wit ∧ x.kind = signin.DEVICE) ∧
    (w.vouched.val ≠ [] → wit ∈ w.vouched.val) ∧ MayTable w [] wit .Witness ∧ FreeWay s n k ∧
    w.rotations.val < 32

set_option maxHeartbeats 1000000 in
@[step]
theorem signin.check_root_spec (s : signin.SignIn) (n : log.Names) (a : Usize) (k wit by_ : Key)
    (p : Bool) («at» «until» : U64) (ha : a.val < s.accounts.length) (hc : WaysCaps s) :
    signin.check_root s n a k wit by_ p «at» «until» false ⦃ r =>
      r = .Ok () ↔ RootRules s n (s.accounts.val[a.val]'(by scalar_tac)) k wit by_ p «at» «until» ⦄ := by
  unfold signin.check_root RootRules
  step as ⟨ w, hw ⟩
  have hroom : w.removed.val.length + 32 ≤ Usize.max := by
    rw [hw]; exact hc _ (List.getElem_mem _)
  rw [← hw]
  step as ⟨ b, hb ⟩
  split
  · split
    · split
      · rename_i hgt
        rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
        intro _ _ h; scalar_tac
      rename_i hgt
      have hle : «at».val ≤ «until».val := by scalar_tac
      simp only [Bool.false_eq_true, ↓reduceIte]
      step as ⟨ d, hd ⟩
      step as ⟨ m, hm ⟩
      split
      · rename_i hfar
        rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
        intro _ _ _ h; scalar_tac
      rename_i hfar
      have hnear : «until».val - «at».val ≤ 172800 := by scalar_tac
      step as ⟨ l, hl ⟩
      simp only [Vec.deref_val] at hl
      split
      · rename_i hlt
        step as ⟨ e, he ⟩
        split
        · rename_i het
          have hv0 : w.vouched.val = [] := by simpa using he.mp het
          step as ⟨ s2, hs2 ⟩
          step as ⟨ q, hq ⟩
          have hs2v : s2.val = [] := by rw [hs2]; rfl
          rw [hs2v] at hq
          rcases q with ⟨⟩ | er
          swap
          · have hm : ¬ MayTable w [] wit .Witness := fun h => by
              have := hq.mpr h; cases this
            step as ⟨ cf, hcf ⟩
            rw [hcf]; dsimp only
            rw [from_residual_err_any, WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
            exact fun _ _ _ _ _ _ h => absurd h hm
          have hmay : MayTable w [] wit .Witness := hq.mp rfl
          step as ⟨ cf, hcf ⟩
          rw [hcf]; dsimp only
          step as ⟨ b1, hb1 ⟩
          split
          · simp only [signin.MAX_ROTATIONS]
            split
            · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
              intro _ _ _ _ _ _ _ _ h; scalar_tac
            · rw [WP.spec_ok]; simp only [true_iff]
              exact ⟨hb.1 ‹_›, by assumption, hle, hnear, hl.1 hlt, fun h => absurd hv0 h, hmay, hb1.1 ‹_›, by scalar_tac⟩
          · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
            exact fun _ _ _ _ _ _ _ h => absurd (hb1.2 h) ‹_›
        · rename_i het
          have hv0 : w.vouched.val ≠ [] := fun h => het (he.mpr (by simp [h]))
          step as ⟨ c, hcw ⟩
          split
          · rename_i hct
            have hwv : wit ∈ w.vouched.val := by simpa [Vec.deref_val] using hcw.mp hct
            step as ⟨ s2, hs2 ⟩
            step as ⟨ q, hq ⟩
            have hs2v : s2.val = [] := by rw [hs2]; rfl
            rw [hs2v] at hq
            rcases q with ⟨⟩ | er
            swap
            · have hm : ¬ MayTable w [] wit .Witness := fun h => by
                have := hq.mpr h; cases this
              step as ⟨ cf, hcf ⟩
              rw [hcf]; dsimp only
              rw [from_residual_err_any, WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
              exact fun _ _ _ _ _ _ h => absurd h hm
            have hmay : MayTable w [] wit .Witness := hq.mp rfl
            step as ⟨ cf, hcf ⟩
            rw [hcf]; dsimp only
            step as ⟨ b1, hb1 ⟩
            split
            · simp only [signin.MAX_ROTATIONS]
              split
              · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
                intro _ _ _ _ _ _ _ _ h; scalar_tac
              · rw [WP.spec_ok]; simp only [true_iff]
                exact ⟨hb.1 ‹_›, by assumption, hle, hnear, hl.1 hlt, fun _ => hwv, hmay, hb1.1 ‹_›, by scalar_tac⟩
            · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
              exact fun _ _ _ _ _ _ _ h => absurd (hb1.2 h) ‹_›
          · rename_i hct
            rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
            exact fun _ _ _ _ _ h => absurd (hcw.mpr (by simpa [Vec.deref_val] using h hv0)) hct
      · rename_i hlt
        rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
        exact fun _ _ _ _ h => absurd (hl.2 h) hlt
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
      rename_i hp; exact fun _ h => absurd h (by simpa using hp)
  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
    exact fun h => absurd (hb.2 h) ‹_›

@[step]
theorem signin.check_contest_spec (s : signin.SignIn) (a : Usize) (by_ : Key)
    (ha : a.val < s.accounts.length) :
    signin.check_contest s a by_ ⦃ r =>
      r = .Ok () ↔ by_ ∈ (s.accounts.val[a.val]'(by scalar_tac)).vouched.val ∧
        ∃ p ∈ (s.accounts.val[a.val]'(by scalar_tac)).pending.val, p.contestable = true ⦄ := by
  unfold signin.check_contest
  step as ⟨ w, hw ⟩
  rw [← hw]
  step as ⟨ b, hb ⟩
  simp only [Vec.deref_val] at hb
  split
  · step as ⟨ e, he ⟩
    simp only [Vec.deref_val] at he
    split
    · rename_i het
      rw [WP.spec_ok]; simp only [true_iff]
      exact ⟨hb.1 ‹_›, he.mp het⟩
    · rename_i het
      rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
      exact fun _ h => het (he.mpr h)
  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]; exact fun h => absurd (hb.2 h) ‹_›

/-- `next_seq`: the step after the last, no gaps (none skips ahead and freezes the account). -/
def NextSeq (last seq : U64) : Prop := last.val + 1 = seq.val

@[step]
theorem signin.next_seq_spec (last seq : U64) :
    signin.next_seq last seq ⦃ b => b = true ↔ NextSeq last seq ⦄ := by
  unfold signin.next_seq NextSeq
  split
  · rename_i h
    rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
    intro e; subst h; simp [core.num.U64.MAX] at e
    rw [show U64.rMax = U64.max by simp [U64.rMax, U64.max_eq]] at e; scalar_tac
  · rename_i h
    have : last.val < U64.max := by
      by_contra hc; apply h; apply UScalar.eq_of_val_eq; simp [core.num.U64.MAX]
      rw [show U64.rMax = U64.max by simp [U64.rMax, U64.max_eq]]; scalar_tac
    step as ⟨ i, hi ⟩
    simp only [decide_eq_true_eq]
    constructor
    · intro e; subst e; scalar_tac
    · intro e; apply UScalar.eq_of_val_eq; scalar_tac

@[step]
theorem signin.seq_ok_today_spec (last seq : U64) :
    signin.seq_ok last seq false ⦃ b => b = true ↔ NextSeq last seq ⦄ := by
  unfold signin.seq_ok
  simp only [Bool.false_eq_true, ↓reduceIte]
  exact signin.next_seq_spec last seq

/-! A lost recovery key replaced from a device (accounts.md, Losing things): a vouched device
asks (`check_ask_root`), any device or the root calls it off (`check_cancel_root`), and after
`WAIT` the device that asked completes it (`check_root_by_device`). -/

/-- An ask still standing: asked of the root in force, by a device still listed. -/
def AskLive (w : signin.Ways) : Prop :=
  match w.root_ask with
  | none => False
  | some r => r.old = w.root ∧ ∃ x ∈ w.ways.val, x.key = r.«by» ∧ x.kind = signin.DEVICE

@[step]
theorem signin.ask_live_spec (w : signin.Ways) :
    signin.ask_live w ⦃ b => b = true ↔ AskLive w ⦄ := by
  unfold signin.ask_live AskLive
  split
  · rename_i h; rw [WP.spec_ok]; simp [h]
  · rename_i r h
    simp only [h]
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      step as ⟨ d, hd ⟩
      rw [hd]; simp [Vec.deref_val, hb.mp hbt]
    · rename_i hbt
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
      exact fun h => absurd (hb.mpr h) hbt

/-- `check_ask_root`: a listed device that is vouched and may grant, the new key co-signing,
no ask standing, the key free, rotations left. -/
def AskRootRules (s : signin.SignIn) (n : log.Names) (w : signin.Ways) (k by_ : Key)
    (proven : Bool) : Prop :=
  (∃ x ∈ w.ways.val, x.key = by_ ∧ x.kind = signin.DEVICE) ∧ by_ ∈ w.vouched.val ∧
    MayTable w [] by_ .Grant ∧ proven = true ∧ ¬ AskLive w ∧ FreeWay s n k ∧ w.rotations.val < 32

set_option maxHeartbeats 1000000 in
@[step]
theorem signin.check_ask_root_spec (s : signin.SignIn) (n : log.Names) (a : Usize) (k by_ : Key)
    (p : Bool) (ha : a.val < s.accounts.length) :
    signin.check_ask_root s n a k by_ p ⦃ r =>
      r = .Ok () ↔ AskRootRules s n (s.accounts.val[a.val]'(by scalar_tac)) k by_ p ⦄ := by
  unfold signin.check_ask_root AskRootRules
  step as ⟨ w, hw ⟩
  rw [← hw]
  step as ⟨ d, hd ⟩
  simp only [Vec.deref_val] at hd
  split
  · rename_i hdt
    step as ⟨ c, hc ⟩
    simp only [Vec.deref_val] at hc
    split
    · rename_i hct
      step as ⟨ s3, hs3 ⟩
      step as ⟨ q, hq ⟩
      have hs3v : s3.val = [] := by rw [hs3]; rfl
      rw [hs3v] at hq
      rcases q with ⟨⟩ | er
      swap
      · have hm : ¬ MayTable w [] by_ .Grant := fun h => by
          have := hq.mpr h; cases this
        step as ⟨ cf, hcf ⟩
        rw [hcf]; dsimp only
        rw [from_residual_err_any, WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
        exact fun _ _ h => absurd h hm
      have hmay : MayTable w [] by_ .Grant := hq.mp rfl
      step as ⟨ cf, hcf ⟩
      rw [hcf]; dsimp only
      split
      · rename_i hp
        step as ⟨ l, hl ⟩
        split
        · rename_i hlt
          rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
          exact fun _ _ _ _ h => absurd (hl.mp hlt) h
        · rename_i hlt
          step as ⟨ f, hf ⟩
          split
          · rename_i hft
            simp only [signin.MAX_ROTATIONS]
            split
            · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
              intro _ _ _ _ _ _ h; scalar_tac
            · rw [WP.spec_ok]; simp only [true_iff]
              exact ⟨hd.mp hdt, hc.mp hct, hmay, hp, fun h => hlt (hl.mpr h), hf.mp hft, by scalar_tac⟩
          · rename_i hft
            rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
            exact fun _ _ _ _ _ h => absurd (hf.mpr h) hft
      · rename_i hp
        rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
        exact fun _ _ _ h => absurd h (by simpa using hp)
    · rename_i hct
      rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
      exact fun _ h => absurd (hc.mpr h) hct
  · rename_i hdt
    rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
    exact fun h => absurd (hd.mpr h) hdt

/-- `check_cancel_root`: the root or a listed device, while an ask is kept. -/
def CancelRootRules (w : signin.Ways) (by_ : Key) : Prop :=
  (w.root = by_ ∨ ∃ x ∈ w.ways.val, x.key = by_ ∧ x.kind = signin.DEVICE) ∧ w.root_ask.isSome

@[step]
theorem signin.check_cancel_root_spec (s : signin.SignIn) (a : Usize) (by_ : Key)
    (ha : a.val < s.accounts.length) :
    signin.check_cancel_root s a by_ ⦃ r =>
      r = .Ok () ↔ CancelRootRules (s.accounts.val[a.val]'(by scalar_tac)) by_ ⦄ := by
  unfold signin.check_cancel_root CancelRootRules
  step as ⟨ w, hw ⟩
  rw [← hw]
  step as ⟨ b, hb ⟩
  split
  · rename_i hbt
    cases h : w.root_ask <;> simp [h, hb.mp hbt]
  · rename_i hbt
    step as ⟨ d, hd ⟩
    simp only [Vec.deref_val] at hd
    split
    · rename_i hdt
      cases h : w.root_ask <;> simp [h, hd.mp hdt]
    · rename_i hdt
      rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
      rintro (h | h) _
      · exact hbt (hb.mpr h)
      · exact hdt (hd.mpr h)

/-- `check_root_by_device`: the ask kept, by this device, for this key, of the root in force;
the device listed, vouched and may witness; the wait over; the new key co-signing; good until
no earlier than now and at most `ROTATION_MOST` ahead; the key free; rotations left. -/
def RootByDeviceRules (s : signin.SignIn) (n : log.Names) (w : signin.Ways) (k by_ : Key)
    (proven : Bool) («at» «until» : U64) : Prop :=
  ∃ r, w.root_ask = some r ∧ r.«by» = by_ ∧ r.new = k ∧ r.old = w.root ∧
    (∃ x ∈ w.ways.val, x.key = by_ ∧ x.kind = signin.DEVICE) ∧ by_ ∈ w.vouched.val ∧
    min U64.max (r.since.val + 604800) ≤ «at».val ∧ proven = true ∧
    «at».val ≤ «until».val ∧ «until».val - «at».val ≤ 172800 ∧
    MayTable w [] by_ .Witness ∧ FreeWay s n k ∧ w.rotations.val < 32

set_option maxHeartbeats 2000000 in
@[step]
theorem signin.check_root_by_device_spec (s : signin.SignIn) (n : log.Names) (a : Usize)
    (k by_ : Key) (p : Bool) («at» «until» : U64) (ha : a.val < s.accounts.length) :
    signin.check_root_by_device s n a k by_ p «at» «until» ⦃ r =>
      r = .Ok () ↔ RootByDeviceRules s n (s.accounts.val[a.val]'(by scalar_tac)) k by_ p «at» «until» ⦄ := by
  unfold signin.check_root_by_device RootByDeviceRules
  step as ⟨ w, hw ⟩
  rw [← hw]
  split
  · rename_i h
    rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists, not_and]
    intro r hr; rw [h] at hr; cases hr
  rename_i r h
  -- every refusal below: the rules fail on the one condition that failed
  have no : ∀ (c : Prop), ¬ c → (∀ r', w.root_ask = some r' → r'.«by» = by_ → r'.new = k →
      r'.old = w.root → (∃ x ∈ w.ways.val, x.key = by_ ∧ x.kind = signin.DEVICE) → by_ ∈ w.vouched.val →
      min U64.max (r'.since.val + 604800) ≤ «at».val → p = true → «at».val ≤ «until».val →
      «until».val - «at».val ≤ 172800 → MayTable w [] by_ .Witness → FreeWay s n k → c) →
      ¬ ∃ r', w.root_ask = some r' ∧ r'.«by» = by_ ∧ r'.new = k ∧ r'.old = w.root ∧
        (∃ x ∈ w.ways.val, x.key = by_ ∧ x.kind = signin.DEVICE) ∧ by_ ∈ w.vouched.val ∧
        min U64.max (r'.since.val + 604800) ≤ «at».val ∧ p = true ∧
        «at».val ≤ «until».val ∧ «until».val - «at».val ≤ 172800 ∧
        MayTable w [] by_ .Witness ∧ FreeWay s n k ∧ w.rotations.val < 32 := by
    rintro c hc himp ⟨r', h1, h2, h3, h4, h5, h6, h7, h8, h9, h10, h11, h12, -⟩
    exact hc (himp r' h1 h2 h3 h4 h5 h6 h7 h8 h9 h10 h11 h12)
  have hr' : ∀ r', w.root_ask = some r' → r' = r := fun r' h' => by rw [h] at h'; cases h'; rfl
  step as ⟨ b, hb ⟩
  split
  swap
  · rename_i hbt
    rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
    exact no _ (fun h => hbt (hb.mpr h)) (fun r' h1 h2 _ _ _ _ _ _ _ _ _ _ => by rw [hr' r' h1] at h2; exact h2)
  rename_i hbt
  step as ⟨ b1, hb1 ⟩
  split
  swap
  · rename_i hb1t
    rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
    exact no _ (fun h => hb1t (hb1.mpr h)) (fun r' h1 _ h3 _ _ _ _ _ _ _ _ _ => by rw [hr' r' h1] at h3; exact h3)
  rename_i hb1t
  step as ⟨ b2, hb2 ⟩
  split
  swap
  · rename_i hb2t
    rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
    exact no _ (fun h => hb2t (hb2.mpr h)) (fun r' h1 _ _ h4 _ _ _ _ _ _ _ _ => by rw [hr' r' h1] at h4; exact h4)
  rename_i hb2t
  step as ⟨ b3, hb3 ⟩
  simp only [Vec.deref_val] at hb3
  split
  swap
  · rename_i hb3t
    rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
    exact no _ (fun h => hb3t (hb3.mpr h)) (fun _ _ _ _ _ h5 _ _ _ _ _ _ _ => h5)
  rename_i hb3t
  step as ⟨ b4, hb4 ⟩
  simp only [Vec.deref_val] at hb4
  split
  swap
  · rename_i hb4t
    rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
    exact no _ (fun h => hb4t (hb4.mpr h)) (fun _ _ _ _ _ _ h6 _ _ _ _ _ _ => h6)
  rename_i hb4t
  step as ⟨ i, hi ⟩
  have hsat := saturating_add_val r.since i
  simp only [lift, bind_ok]
  split
  · rename_i hlt
    rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
    refine no _ (fun h : False => h) (fun r' h1 _ _ _ _ _ h7 _ _ _ _ _ => ?_)
    rw [hr' r' h1] at h7; scalar_tac
  rename_i hlt
  split
  swap
  · rename_i hp
    rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
    exact no _ (fun h : p = true => hp h) (fun _ _ _ _ _ _ _ _ h8 _ _ _ _ => h8)
  rename_i hp
  split
  · rename_i hgt
    rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
    exact no _ (fun h : False => h) (fun _ _ _ _ _ _ _ _ _ h9 _ _ _ => by scalar_tac)
  rename_i hgt
  step as ⟨ i2, hi2 ⟩
  step as ⟨ i3, hi3 ⟩
  split
  · rename_i hfar
    rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
    exact no _ (fun h : False => h) (fun _ _ _ _ _ _ _ _ _ _ h10 _ _ => by scalar_tac)
  rename_i hfar
  step as ⟨ q, hq0 ⟩
  have hq : q = .Ok () ↔ MayTable w [] by_ .Witness := by rw [hq0]; exact Iff.rfl
  rcases q with ⟨⟩ | er
  swap
  · have hm : ¬ MayTable w [] by_ .Witness := fun h => by
      have := hq.mpr h; cases this
    step as ⟨ cf, hcf ⟩
    rw [hcf]; dsimp only
    rw [from_residual_err_any, WP.spec_ok]; simp only [reduceCtorEq, false_iff]
    exact no _ hm (fun _ _ _ _ _ _ _ _ _ _ _ h11 _ => h11)
  have hmay : MayTable w [] by_ .Witness := hq.mp rfl
  step as ⟨ cf, hcf ⟩
  rw [hcf]; dsimp only
  step as ⟨ f, hf ⟩
  split
  swap
  · rename_i hft
    rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
    exact no _ (fun h => hft (hf.mpr h)) (fun _ _ _ _ _ _ _ _ _ _ _ _ h12 => h12)
  rename_i hft
  simp only [signin.MAX_ROTATIONS]
  split
  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
    rintro ⟨_, _, _, _, _, _, _, _, _, _, _, _, _, hrot⟩; scalar_tac
  · rw [WP.spec_ok]; simp only [true_iff]
    exact ⟨r, h, hb.mp hbt, hb1.mp hb1t, hb2.mp hb2t, hb3.mp hb3t, hb4.mp hb4t, by scalar_tac, hp,
      by scalar_tac, by scalar_tac, hmay, hf.mp hft, by scalar_tac⟩

/-- `check`: per change, exactly the model's rules. -/
def StepOK (s : signin.SignIn) (n : log.Names) (st : signin.Step) : Prop :=
  st.account ∉ n.removed.val ∧
  match st.change with
  | .Register root w => RegisterOK s n st root w
  | .Add x => ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      NextSeq (s.accounts.val[i]'h.1).last st.seq ∧
      AddRules s n (s.accounts.val[i]'h.1) x st.«by» st.proven
  | .Remove k => ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      NextSeq (s.accounts.val[i]'h.1).last st.seq ∧
      RemoveRules (s.accounts.val[i]'h.1) k st.«by» st.«at»
  | .Root k wit => ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      RootRules s n (s.accounts.val[i]'h.1) k wit st.«by» st.proven st.«at» st.seq
  | .Contest => ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      NextSeq (s.accounts.val[i]'h.1).last st.seq ∧
      st.«by» ∈ (s.accounts.val[i]'h.1).vouched.val ∧
      ∃ p ∈ (s.accounts.val[i]'h.1).pending.val, p.contestable = true
  | .Cancel k => ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      NextSeq (s.accounts.val[i]'h.1).last st.seq ∧ CancelRules (s.accounts.val[i]'h.1) k st.«by»
  | .Dispute k => ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      NextSeq (s.accounts.val[i]'h.1).last st.seq ∧ DisputeRules (s.accounts.val[i]'h.1) k st.«by»
  | .AskRoot k => ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      NextSeq (s.accounts.val[i]'h.1).last st.seq ∧
      AskRootRules s n (s.accounts.val[i]'h.1) k st.«by» st.proven
  | .CancelRoot => ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      NextSeq (s.accounts.val[i]'h.1).last st.seq ∧ CancelRootRules (s.accounts.val[i]'h.1) st.«by»
  | .RootByDevice k => ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      RootByDeviceRules s n (s.accounts.val[i]'h.1) k st.«by» st.proven st.«at» st.seq

@[step]
theorem signin.check_spec (s : signin.SignIn) (n : log.Names) (st : signin.Step) (hcap : WaysCaps s) :
    signin.check s n st ⦃ r => r = .Ok () ↔ StepOK s n st ⦄ := by
  unfold signin.check signin.check_rules StepOK
  step as ⟨ b, hb ⟩
  split
  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
    exact fun h => absurd (hb.1 ‹_›) h
  have hnr : st.account ∉ n.removed.val := fun h => ‹¬ b = true› (hb.2 h)
  simp only [hnr, not_false_eq_true, true_and]
  split
  · rename_i root w hc
    step as ⟨ r, hr ⟩
    simp only [hc]; exact hr
  · rename_i x hc
    simp only [hc]
    step as ⟨ o, ho ⟩
    rcases o with _ | i
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists]
      intro j hj; exact absurd hj.2.1 (ho _ (List.getElem_mem hj.1))
    · step as ⟨ w, hw ⟩
      step as ⟨ nb, hnb ⟩
      split
      · rename_i hnbt
        step with signin.check_add_spec s n i x st.«by» st.proven ho.1 hcap as ⟨ r, hr ⟩
        rw [hr]
        constructor
        · intro h; exact ⟨i.val, ho, by rw [← hw]; exact hnb.mp hnbt, h⟩
        · rintro ⟨j, hj, -, h⟩
          have := firstReg_unique hj ho; subst this; exact h
      · rename_i hnbt
        rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists, not_and]
        intro j hj hl
        have := firstReg_unique hj ho; subst this
        rw [← hw] at hl; exact absurd (hnb.mpr hl) hnbt
  · rename_i k hc
    simp only [hc]
    step as ⟨ o, ho ⟩
    rcases o with _ | i
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists]
      intro j hj; exact absurd hj.2.1 (ho _ (List.getElem_mem hj.1))
    · step as ⟨ w, hw ⟩
      step as ⟨ nb, hnb ⟩
      split
      · rename_i hnbt
        simp only [Bool.false_eq_true, ↓reduceIte]
        step with signin.check_remove_spec s i k st.«by» st.«at» ho.1 as ⟨ r, hr ⟩
        rw [hr]
        constructor
        · intro h; exact ⟨i.val, ho, by rw [← hw]; exact hnb.mp hnbt, h⟩
        · rintro ⟨j, hj, -, h⟩
          have := firstReg_unique hj ho; subst this; exact h
      · rename_i hnbt
        rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists, not_and]
        intro j hj hl
        have := firstReg_unique hj ho; subst this
        rw [← hw] at hl; exact absurd (hnb.mpr hl) hnbt
  · rename_i k wit hc
    simp only [hc]
    step as ⟨ o, ho ⟩
    rcases o with _ | i
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists]
      intro j hj; exact absurd hj.2.1 (ho _ (List.getElem_mem hj.1))
    · step with signin.check_root_spec s n i k wit st.«by» st.proven st.«at» st.seq ho.1 hcap as ⟨ r, hr ⟩
      rw [hr]
      constructor
      · intro h; exact ⟨i.val, ho, h⟩
      · rintro ⟨j, hj, h⟩
        have := firstReg_unique hj ho; subst this; exact h
  · rename_i hc
    simp only [hc]
    step as ⟨ o, ho ⟩
    rcases o with _ | i
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists]
      intro j hj; exact absurd hj.2.1 (ho _ (List.getElem_mem hj.1))
    · step as ⟨ w, hw ⟩
      step as ⟨ nb, hnb ⟩
      split
      · rename_i hnbt
        step with signin.check_contest_spec s i st.«by» ho.1 as ⟨ r, hr ⟩
        rw [hr]
        constructor
        · intro h; exact ⟨i.val, ho, by rw [← hw]; exact hnb.mp hnbt, h⟩
        · rintro ⟨j, hj, -, h⟩
          have := firstReg_unique hj ho; subst this; exact h
      · rename_i hnbt
        rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists, not_and]
        intro j hj hl
        have := firstReg_unique hj ho; subst this
        rw [← hw] at hl; exact absurd (hnb.mpr hl) hnbt
  · rename_i k hc
    simp only [hc]
    step as ⟨ o, ho ⟩
    rcases o with _ | i
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists]
      intro j hj; exact absurd hj.2.1 (ho _ (List.getElem_mem hj.1))
    · step as ⟨ w, hw ⟩
      step as ⟨ nb, hnb ⟩
      split
      · rename_i hnbt
        step with signin.check_cancel_spec s i k st.«by» ho.1 as ⟨ r, hr ⟩
        rw [hr]
        constructor
        · intro h; exact ⟨i.val, ho, by rw [← hw]; exact hnb.mp hnbt, h⟩
        · rintro ⟨j, hj, -, h⟩
          have := firstReg_unique hj ho; subst this; exact h
      · rename_i hnbt
        rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists, not_and]
        intro j hj hl
        have := firstReg_unique hj ho; subst this
        rw [← hw] at hl; exact absurd (hnb.mpr hl) hnbt
  · rename_i k hc
    simp only [hc]
    step as ⟨ o, ho ⟩
    rcases o with _ | i
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists]
      intro j hj; exact absurd hj.2.1 (ho _ (List.getElem_mem hj.1))
    · step as ⟨ w, hw ⟩
      step as ⟨ nb, hnb ⟩
      split
      · rename_i hnbt
        step with signin.check_dispute_spec s i k st.«by» ho.1 as ⟨ r, hr ⟩
        rw [hr]
        constructor
        · intro h; exact ⟨i.val, ho, by rw [← hw]; exact hnb.mp hnbt, h⟩
        · rintro ⟨j, hj, -, h⟩
          have := firstReg_unique hj ho; subst this; exact h
      · rename_i hnbt
        rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists, not_and]
        intro j hj hl
        have := firstReg_unique hj ho; subst this
        rw [← hw] at hl; exact absurd (hnb.mpr hl) hnbt
  · rename_i k hc
    simp only [hc]
    step as ⟨ o, ho ⟩
    rcases o with _ | i
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists]
      intro j hj; exact absurd hj.2.1 (ho _ (List.getElem_mem hj.1))
    · step as ⟨ w, hw ⟩
      step as ⟨ nb, hnb ⟩
      split
      · rename_i hnbt
        step with signin.check_ask_root_spec s n i k st.«by» st.proven ho.1 as ⟨ r, hr ⟩
        rw [hr]
        constructor
        · intro h; exact ⟨i.val, ho, by rw [← hw]; exact hnb.mp hnbt, h⟩
        · rintro ⟨j, hj, -, h⟩
          have := firstReg_unique hj ho; subst this; exact h
      · rename_i hnbt
        rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists, not_and]
        intro j hj hl
        have := firstReg_unique hj ho; subst this
        rw [← hw] at hl; exact absurd (hnb.mpr hl) hnbt
  · rename_i hc
    simp only [hc]
    step as ⟨ o, ho ⟩
    rcases o with _ | i
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists]
      intro j hj; exact absurd hj.2.1 (ho _ (List.getElem_mem hj.1))
    · step as ⟨ w, hw ⟩
      step as ⟨ nb, hnb ⟩
      split
      · rename_i hnbt
        step with signin.check_cancel_root_spec s i st.«by» ho.1 as ⟨ r, hr ⟩
        rw [hr]
        constructor
        · intro h; exact ⟨i.val, ho, by rw [← hw]; exact hnb.mp hnbt, h⟩
        · rintro ⟨j, hj, -, h⟩
          have := firstReg_unique hj ho; subst this; exact h
      · rename_i hnbt
        rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists, not_and]
        intro j hj hl
        have := firstReg_unique hj ho; subst this
        rw [← hw] at hl; exact absurd (hnb.mpr hl) hnbt
  · rename_i k hc
    simp only [hc]
    step as ⟨ o, ho ⟩
    rcases o with _ | i
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists]
      intro j hj; exact absurd hj.2.1 (ho _ (List.getElem_mem hj.1))
    · step with signin.check_root_by_device_spec s n i k st.«by» st.proven st.«at» st.seq ho.1 as ⟨ r, hr ⟩
      rw [hr]
      constructor
      · intro h; exact ⟨i.val, ho, h⟩
      · rintro ⟨j, hj, h⟩
        have := firstReg_unique hj ho; subst this; exact h

theorem spec_exists {α : Type} {f : Result α} {P : α → Prop} (h : f ⦃ r => P r ⦄) :
    ∃ r, f = ok r ∧ P r := by
  cases f with
  | ret r => exact ⟨r, rfl, (WP.spec_ok r).1 h⟩
  | vis e k => exact absurd h (by simp [WP.spec_vis])
  | div => exact absurd h (by simp [WP.spec_div])

/-- (g) A revoke of a listed way that is not vouched, by the root or another listed way that is
not barred (no removal of it asked, no ask of it disputed), with a fresh sequence number, is
never refused: nothing about the account's size can stop it. (A vouched way's removal is only
asked first, and done as `Completes` says.) -/
theorem signin.check_remove_ok (s : signin.SignIn) (n : log.Names) (st : signin.Step) (k : Key)
    (hc : st.change = .Remove k) (i : ℕ) (hi : FirstReg s.accounts.val st.account i)
    (hseq : NextSeq (s.accounts.val[i]'hi.1).last st.seq)
    (hb : Speaks (s.accounts.val[i]'hi.1) st.«by»)
    (hk : ∃ x ∈ (s.accounts.val[i]'hi.1).ways.val, x.key = k) (hkb : k ≠ st.«by»)
    (hv : k ∉ (s.accounts.val[i]'hi.1).vouched.val)
    (hnb : MayTable (s.accounts.val[i]'hi.1) [] st.«by» (RemovePower (s.accounts.val[i]'hi.1) k st.«by»))
    (hcap : WaysCaps s) (hnr : st.account ∉ n.removed.val) :
    signin.check s n st = ok (.Ok ()) := by
  obtain ⟨r, hr, hp⟩ := spec_exists (signin.check_spec s n st hcap)
  rw [hr]
  congr 1
  exact hp.2 (by unfold StepOK; rw [hc]; exact ⟨hnr, i, hi, hseq, hb, hk, Or.inr ⟨hkb, hnb, fun h => absurd h hv⟩⟩)

/-- A way whose removal is asked never escapes it: no step of it adding a way passes, and no
removal by it passes while it is barred (its own removal asked, or an ask of its disputed), but a
temporary way's removal of itself. A vouched way's removal completed by anyone but the root is by
the one that asked, after its wait, and never a disputed one. -/
theorem signin.target_cannot_escape (s : signin.SignIn) (n : log.Names) (st : signin.Step)
    (hcap : WaysCaps s) (h : signin.check s n st = ok (.Ok ())) (i : ℕ)
    (hi : FirstReg s.accounts.val st.account i) :
    (∀ x, st.change = .Add x → MayTable (s.accounts.val[i]'hi.1) [] st.«by» .Grant) ∧
    (∀ k, st.change = .Remove k → (k = st.«by» ∧ TempWay (s.accounts.val[i]'hi.1) k) ∨
      MayTable (s.accounts.val[i]'hi.1) [] st.«by» (RemovePower (s.accounts.val[i]'hi.1) k st.«by») ∧
      ∀ p, k ∈ (s.accounts.val[i]'hi.1).vouched.val →
        PendingOf (s.accounts.val[i]'hi.1).pending.val k = some p →
        st.«by» ≠ (s.accounts.val[i]'hi.1).root →
        st.«by» = p.«by» ∧ p.disputed = false ∧ min U64.max (p.since.val + p.wait.val) ≤ st.«at».val) := by
  have hs := signin.check_spec s n st hcap
  rw [h, WP.spec_ok] at hs
  have hok := (hs.1 rfl).2
  refine ⟨fun x hc => ?_, fun k hc => ?_⟩
  · rw [hc] at hok
    obtain ⟨j, hj, -, -, hna, -⟩ := hok
    have := firstReg_unique hj hi; subst this; exact hna
  · rw [hc] at hok
    obtain ⟨j, hj, -, -, -, hrest⟩ := hok
    have := firstReg_unique hj hi; subst this
    rcases hrest with hleave | ⟨-, hnb, hv⟩
    · exact Or.inl hleave
    right
    refine ⟨hnb, fun p hkv hp hr => ?_⟩
    have hm := hv hkv
    rw [hp] at hm
    rcases hm with ⟨h1, -, -⟩ | ⟨h1, h2, h3⟩
    · exact absurd h1 hr
    · exact ⟨h3, h1, h2⟩

/-- (h) A step that adds a key (the first way at registration, or a later one) passes only if
that key co-signed it, no account uses it and the names log does not name it; a root other than
the account's own key likewise. -/
theorem signin.check_adds_proven (s : signin.SignIn) (n : log.Names) (st : signin.Step)
    (hcap : WaysCaps s) (h : signin.check s n st = ok (.Ok ())) :
    (∀ root w, st.change = .Register root w → st.proven = true ∧ FreeWay s n w.key ∧
      (root = st.account ∨ FreeWay s n root)) ∧
    (∀ w, st.change = .Add w → st.proven = true ∧ FreeWay s n w.key) := by
  have hs := signin.check_spec s n st hcap
  rw [h, WP.spec_ok] at hs
  have hok := (hs.1 rfl).2
  refine ⟨fun root w hc => ?_, fun w hc => ?_⟩
  · rw [hc] at hok; exact ⟨hok.2.2.2.2.1, hok.2.2.2.2.2.2.1, hok.2.2.2.2.2.2.2⟩
  · rw [hc] at hok
    obtain ⟨-, -, -, -, -, -, hp, hf, -⟩ := hok
    exact ⟨hp, hf⟩

/-- Item 3 for sign-in: a step that passes is signed by the account's own key (registering) or
by its root or a listed way. -/
theorem signin.check_speaker (s : signin.SignIn) (n : log.Names) (st : signin.Step)
    (hcap : WaysCaps s) (h : signin.check s n st = ok (.Ok ())) :
    (∀ root w, st.change = .Register root w → st.«by» = st.account) ∧
    (∀ w, st.change = .Add w → SpeakerOk s n st.account st.«by») ∧
    (∀ k, st.change = .Remove k → SpeakerOk s n st.account st.«by») ∧
    (∀ k w, st.change = .Root k w → SpeakerOk s n st.account st.«by») ∧
    (st.change = .Contest → ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      st.«by» ∈ (s.accounts.val[i]'h.1).vouched.val) ∧
    (∀ k, st.change = .Cancel k → ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      (s.accounts.val[i]'h.1).root = st.«by») ∧
    (∀ k, st.change = .Dispute k → ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      st.«by» ∈ (s.accounts.val[i]'h.1).vouched.val) := by
  have hs := signin.check_spec s n st hcap
  rw [h, WP.spec_ok] at hs
  obtain ⟨hnr, hok⟩ := hs.1 rfl
  refine ⟨fun root w hc => ?_, fun w hc => ?_, fun k hc => ?_, fun k w hc => ?_, fun hc => ?_,
    fun k hc => ?_, fun k hc => ?_⟩
  · rw [hc] at hok; exact hok.2.2.1
  · rw [hc] at hok; obtain ⟨i, hi, -, hb, -⟩ := hok; exact ⟨hnr, Or.inl ⟨i, hi, hb⟩⟩
  · rw [hc] at hok; obtain ⟨i, hi, -, hb, -⟩ := hok; exact ⟨hnr, Or.inl ⟨i, hi, hb⟩⟩
  · rw [hc] at hok; obtain ⟨i, hi, hb, -⟩ := hok; exact ⟨hnr, Or.inl ⟨i, hi, Or.inl hb⟩⟩
  · rw [hc] at hok; obtain ⟨i, hi, -, hb, -⟩ := hok; exact ⟨i, hi, hb⟩
  · rw [hc] at hok; obtain ⟨i, hi, -, hb, -⟩ := hok; exact ⟨i, hi, hb⟩
  · rw [hc] at hok; obtain ⟨i, hi, -, hb, -⟩ := hok; exact ⟨i, hi, hb⟩

/-- A removed account's sign-in steps are all refused (`Removed`), whatever they change. -/
theorem signin.check_removed (s : signin.SignIn) (n : log.Names) (st : signin.Step)
    (h : st.account ∈ n.removed.val) :
    signin.check s n st ⦃ r => r = .Err .Removed ⦄ := by
  unfold signin.check signin.check_rules
  step as ⟨ b, hb ⟩
  rw [if_pos (hb.2 h), WP.spec_ok]

@[step]
theorem signin.without_loop_spec (v : Slice signin.Way) (k : Key)
    (out : alloc.vec.Vec signin.Way) (i : Usize) (hi : i.val ≤ v.length)
    (hout : out.val = (v.val.take i.val).filter fun w => decide (w.key ≠ k)) :
    signin.without_loop v k out i ⦃ r => r.val = v.val.filter fun w => decide (w.key ≠ k) ⦄ := by
  unfold signin.without_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have ht : v.val.take (i.val + 1) = v.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hle : out.length ≤ i.val := by
      simp only [alloc.vec.Vec.length, hout]; exact (List.length_filter_le _ _).trans (by simp)
    step as ⟨ b, hb ⟩
    have hb2 : (if b = true then ok out else alloc.vec.Vec.push out x) ⦃ o1 =>
        o1.val = (v.val.take (i.val + 1)).filter fun w => decide (w.key ≠ k) ⦄ := by
      rw [ht, List.filter_append]
      split
      · have hxk : x.key = k := hb.1 ‹_›
        rw [WP.spec_ok, hout]; simp [hxk]
      · have hxk : ¬ x.key = k := fun h => ‹¬ b = true› (hb.2 h)
        step as ⟨ o1, ho1 ⟩
        all_goals first | scalar_tac | (rw [ho1, hout]; simp [hxk])
    step with hb2 as ⟨ o1, ho1 ⟩
    step as ⟨ i3, hi3 ⟩
    step
    all_goals first | scalar_tac | (rw [hi3]; exact ho1)
  · rw [WP.spec_ok, hout]
    have : v.val.take i.val = v.val := by simp; scalar_tac
    rw [this]
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.without_spec (v : Slice signin.Way) (k : Key) :
    signin.without v k ⦃ r => r.val = v.val.filter fun w => decide (w.key ≠ k) ⦄ := by
  unfold signin.without
  exact signin.without_loop_spec v k _ 0#usize (by simp) (by simp)

@[step]
theorem signin.keys_without_loop_spec (v : Slice Key) (k : Key)
    (out : alloc.vec.Vec Key) (i : Usize) (hi : i.val ≤ v.length)
    (hout : out.val = (v.val.take i.val).filter fun x => decide (x ≠ k)) :
    signin.keys_without_loop v k out i ⦃ r => r.val = v.val.filter fun x => decide (x ≠ k) ⦄ := by
  unfold signin.keys_without_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have ht : v.val.take (i.val + 1) = v.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hle : out.length ≤ i.val := by
      simp only [alloc.vec.Vec.length, hout]; exact (List.length_filter_le _ _).trans (by simp)
    step as ⟨ b, hb ⟩
    have hb2 : (if b = true then ok out else alloc.vec.Vec.push out x) ⦃ o1 =>
        o1.val = (v.val.take (i.val + 1)).filter fun y => decide (y ≠ k) ⦄ := by
      rw [ht, List.filter_append]
      split
      · have hxk : x = k := hb.1 ‹_›
        rw [WP.spec_ok, hout]; simp [hxk]
      · have hxk : ¬ x = k := fun h => ‹¬ b = true› (hb.2 h)
        step as ⟨ o1, ho1 ⟩
        all_goals first | scalar_tac | (rw [ho1, hout]; simp [hxk])
    step with hb2 as ⟨ o1, ho1 ⟩
    step as ⟨ i3, hi3 ⟩
    step
    all_goals first | scalar_tac | (rw [hi3]; exact ho1)
  · rw [WP.spec_ok, hout]
    have : v.val.take i.val = v.val := by simp; scalar_tac
    rw [this]
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.keys_without_spec (v : Slice Key) (k : Key) :
    signin.keys_without v k ⦃ r => r.val = v.val.filter fun x => decide (x ≠ k) ⦄ := by
  unfold signin.keys_without
  exact signin.keys_without_loop_spec v k _ 0#usize (by simp) (by simp)

/-- The asks a removed way leaves: none of it and none it made (`pending_free_of`). -/
def FreeOf (k : Key) (p : signin.Pending) : Bool := decide (p.key ≠ k) && decide (p.«by» ≠ k)

@[step]
theorem signin.pending_free_of_loop_spec (v : Slice signin.Pending) (k : Key)
    (out : alloc.vec.Vec signin.Pending) (i : Usize) (hi : i.val ≤ v.length)
    (hout : out.val = (v.val.take i.val).filter (FreeOf k)) :
    signin.pending_free_of_loop v k out i ⦃ r => r.val = v.val.filter (FreeOf k) ⦄ := by
  unfold signin.pending_free_of_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have ht : v.val.take (i.val + 1) = v.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hle : out.length ≤ i.val := by
      simp only [alloc.vec.Vec.length, hout]; exact (List.length_filter_le _ _).trans (by simp)
    unfold signin.pending_is
    step as ⟨ b, hb ⟩
    have hb2 : (if b = true then ok out else do
          let b1 ← log.same_key x.«by» k
          if b1 = true then ok out else alloc.vec.Vec.push out x) ⦃ o1 =>
        o1.val = (v.val.take (i.val + 1)).filter (FreeOf k) ⦄ := by
      rw [ht, List.filter_append]
      split
      · have hxk : x.key = k := hb.1 ‹_›
        rw [WP.spec_ok, hout]; simp [FreeOf, hxk]
      · have hxk : ¬ x.key = k := fun h => ‹¬ b = true› (hb.2 h)
        step as ⟨ c, hc ⟩
        split
        · have hxb : x.«by» = k := hc.1 ‹_›
          rw [WP.spec_ok, hout]; simp [FreeOf, hxb]
        · have hxb : ¬ x.«by» = k := fun h => ‹¬ c = true› (hc.2 h)
          step as ⟨ o1, ho1 ⟩
          all_goals first | scalar_tac | (rw [ho1, hout]; simp [FreeOf, hxk, hxb])
    step with hb2 as ⟨ o1, ho1 ⟩
    step as ⟨ i3, hi3 ⟩
    step
    all_goals first | scalar_tac | (rw [hi3]; exact ho1)
  · rw [WP.spec_ok, hout]
    have : v.val.take i.val = v.val := by simp; scalar_tac
    rw [this]
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.pending_free_of_spec (v : Slice signin.Pending) (k : Key) :
    signin.pending_free_of v k ⦃ r => r.val = v.val.filter (FreeOf k) ⦄ := by
  unfold signin.pending_free_of
  exact signin.pending_free_of_loop_spec v k _ 0#usize (by simp) (by simp)

/-- `unvouch`: the removed way is vouched and endorsed no more, and every ask of it or made by
it is gone; only that registration changed. -/
theorem signin.unvouch_spec (l : alloc.vec.Vec signin.Ways) (a : Usize) (k : Key)
    (ha : a.val < l.length) :
    signin.unvouch l a k ⦃ r => ∃ w' : signin.Ways, r.val = l.val.set a.val w' ∧
      w'.ways = (l.val[a.val]'(by scalar_tac)).ways ∧ w'.root = (l.val[a.val]'(by scalar_tac)).root ∧
      w'.account = (l.val[a.val]'(by scalar_tac)).account ∧
      w'.vouched.val = (l.val[a.val]'(by scalar_tac)).vouched.val.filter (fun x => decide (x ≠ k)) ∧
      w'.endorsed.val = (l.val[a.val]'(by scalar_tac)).endorsed.val.filter (fun x => decide (x ≠ k)) ∧
      w'.pending.val = (l.val[a.val]'(by scalar_tac)).pending.val.filter (FreeOf k) ⦄ := by
  unfold signin.unvouch
  simp only [alloc.vec.Vec.len]
  rw [if_pos (by scalar_tac)]
  step as ⟨ w, hw ⟩
  step as ⟨ v, hv ⟩
  step as ⟨ w1, back, hw1, hback ⟩
  subst hback
  step as ⟨ w2, hw2 ⟩
  step as ⟨ e, he ⟩
  step as ⟨ w3, back1, hw3, hback1 ⟩
  subst hback1
  step as ⟨ w4, hw4 ⟩
  step as ⟨ p, hp ⟩
  step as ⟨ w5, back2, hw5, hback2 ⟩
  subst hback2
  have hal : a.val < l.val.length := by scalar_tac
  simp only [alloc.vec.Vec.set_val_eq, List.getElem_set_self] at hw2 hw3 hw4 hw5
  subst hw5 hw4 hw3 hw2 hw1 hw
  refine ⟨{ (l.val[a.val]'hal) with vouched := v, endorsed := e, pending := p },
    by simp only [alloc.vec.Vec.set_val_eq, List.set_set] <;> rfl, rfl, rfl, rfl, ?_, ?_, ?_⟩
  · simp only [Vec.deref_val] at hv; exact hv
  · simp only [Vec.deref_val] at he; exact he
  · simp only [Vec.deref_val] at hp; exact hp

/-- What a revoke leaves: only that registration changed; the way off its list, kept as
removed, the sequence number recorded. -/
def RemovedAt (l l' : List signin.Ways) (a : ℕ) (k : Key) (q : U64) : Prop :=
  ∃ hl : l'.length = l.length, ∃ h : a < l.length,
    (∀ j (hj : j < l.length), j ≠ a → l'[j]'(by omega) = l[j]) ∧
    (l'[a]'(by omega)).account = l[a].account ∧ (l'[a]'(by omega)).root = l[a].root ∧
    (l'[a]'(by omega)).ways.val = l[a].ways.val.filter (fun w => decide (w.key ≠ k)) ∧
    (l'[a]'(by omega)).removed.val = l[a].removed.val ++ [k] ∧ (l'[a]'(by omega)).last = q

@[step]
theorem signin.remove_way_spec (l : alloc.vec.Vec signin.Ways) (a : Usize) (k : Key) (q : U64)
    (ha : a.val < l.length) (hcap : ∀ x ∈ l.val, x.removed.length < Usize.max) :
    signin.remove_way l a k q ⦃ r => RemovedAt l.val r.val a.val k q ⦄ := by
  unfold signin.remove_way
  simp only [alloc.vec.Vec.len]
  split
  · step as ⟨ w, hw ⟩
    step as ⟨ rest, hrest ⟩
    step as ⟨ a2, back, ha2, hback ⟩
    subst hback
    step as ⟨ a3, back1, ha3, hback1 ⟩
    have hcap' : a3.removed.val.length < Usize.max := by
      have := hcap (l.val[a.val]'(by scalar_tac)) (List.getElem_mem _)
      simpa [ha3, ha2, alloc.vec.Vec.set_val_eq] using this
    step with alloc.vec.Vec.push_spec _ _ hcap' as ⟨ v, hv ⟩
    subst hback1
    step as ⟨ a4, back2, ha4, hback2 ⟩
    rw [hback2]
    have hal : a.val < l.val.length := by scalar_tac
    refine ⟨by simp [alloc.vec.Vec.set_val_eq], hal, fun j hj hja => ?_, ?_⟩
    · simp [alloc.vec.Vec.set_val_eq, List.getElem_set, Ne.symm hja]
    · simp [alloc.vec.Vec.set_val_eq, List.getElem_set, ha4, ha3, hv, ha2, hrest, hw]
  · exfalso; scalar_tac

/-- The ways a vouched way brought in (kept by a hand-over) and the others (dropped by it). -/
-- A way a rotation keeps: vouched, or added by a vouched way (`endorsed`).
def Keeps (w : signin.Ways) (x : signin.Way) : Bool :=
  decide (x.key ∈ w.vouched.val) || decide (x.key ∈ w.endorsed.val)
theorem keeps_v {w : signin.Ways} {x : signin.Way} (h : x.key ∈ w.vouched.val) : Keeps w x = true := by
  simp [Keeps, h]
theorem keeps_e {w : signin.Ways} {x : signin.Way} (h : x.key ∈ w.endorsed.val) : Keeps w x = true := by
  simp [Keeps, h]
theorem keeps_no {w : signin.Ways} {x : signin.Way} (h1 : x.key ∉ w.vouched.val) (h2 : x.key ∉ w.endorsed.val) :
    Keeps w x = false := by
  simp [Keeps, h1, h2]

def KeptWays (w : signin.Ways) : List signin.Way := w.ways.val.filter (Keeps w)
def GoneKeys (w : signin.Ways) : List Key :=
  (w.ways.val.filter fun x => !Keeps w x).map (·.key)

@[step]
theorem signin.drop_unvouched_loop0_spec (l : alloc.vec.Vec signin.Ways) (a : Usize)
    (kept : alloc.vec.Vec signin.Way) (gone : alloc.vec.Vec Key) (i : Usize) (ha : a.val < l.length)
    (hi : i.val ≤ (l.val[a.val]'(by scalar_tac)).ways.length)
    (hk : kept.val = ((l.val[a.val]'(by scalar_tac)).ways.val.take i.val).filter
      (Keeps (l.val[a.val]'(by scalar_tac))))
    (hg : gone.val = (((l.val[a.val]'(by scalar_tac)).ways.val.take i.val).filter
      fun x => !Keeps (l.val[a.val]'(by scalar_tac)) x).map (·.key)) :
    signin.drop_unvouched_loop0 l a kept gone i ⦃ r =>
      r.1.val = KeptWays (l.val[a.val]'(by scalar_tac)) ∧ r.2.val = GoneKeys (l.val[a.val]'(by scalar_tac)) ⦄ := by
  unfold signin.drop_unvouched_loop0
  step as ⟨ w, hw ⟩
  simp only [alloc.vec.Vec.len]
  split
  · step as ⟨ x, hx ⟩
    step as ⟨ b, hb ⟩
    have ht : w.ways.val.take (i.val + 1) = w.ways.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hkl : kept.length < Usize.max := by
      have : kept.length ≤ i.val := by
        simp only [alloc.vec.Vec.length, hk]; subst hw
        exact (List.length_filter_le _ _).trans (by simp)
      subst hw; scalar_tac
    have hgl : gone.length < Usize.max := by
      have : gone.length ≤ i.val := by
        simp only [alloc.vec.Vec.length, hg, List.length_map]; subst hw
        exact (List.length_filter_le _ _).trans (by simp)
      subst hw; scalar_tac
    split
    · rename_i hbt
      have hxv : x.key ∈ w.vouched.val := by simpa [Vec.deref_val] using hb.mp hbt
      step with alloc.vec.Vec.push_spec _ _ hkl as ⟨ k2, hk2 ⟩
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      all_goals (try subst hw)
      all_goals first
        | exact hr
        | scalar_tac
        | (rw [hk2, hk, hi2, ht, List.filter_append]; simp only [List.filter_cons, List.filter_nil, keeps_v hxv, ite_true])
        | (rw [hg, hi2, ht, List.filter_append]; simp only [List.filter_cons, List.filter_nil, keeps_v hxv, Bool.not_true, Bool.false_eq_true, ite_false, List.append_nil])
    · rename_i hbt
      have hxv : x.key ∉ w.vouched.val := fun h => hbt (hb.mpr (by simpa [Vec.deref_val] using h))
      step as ⟨ c, hc ⟩
      split
      · rename_i hct
        have hxe : x.key ∈ w.endorsed.val := by simpa [Vec.deref_val] using hc.mp hct
        step with alloc.vec.Vec.push_spec _ _ hkl as ⟨ k2, hk2 ⟩
        step as ⟨ i2, hi2 ⟩
        step as ⟨ r, hr ⟩
        all_goals (try subst hw)
        all_goals first
          | exact hr
          | scalar_tac
          | (rw [hk2, hk, hi2, ht, List.filter_append]; simp only [List.filter_cons, List.filter_nil, keeps_e hxe, ite_true])
          | (rw [hg, hi2, ht, List.filter_append]; simp only [List.filter_cons, List.filter_nil, keeps_e hxe, Bool.not_true, Bool.false_eq_true, ite_false, List.append_nil])
      · rename_i hct
        have hxe : x.key ∉ w.endorsed.val := fun h => hct (hc.mpr (by simpa [Vec.deref_val] using h))
        step with alloc.vec.Vec.push_spec _ _ hgl as ⟨ g2, hg2 ⟩
        step as ⟨ i2, hi2 ⟩
        step as ⟨ r, hr ⟩
        all_goals (try subst hw)
        all_goals first
          | exact hr
          | scalar_tac
          | (rw [hk, hi2, ht, List.filter_append]; simp only [List.filter_cons, List.filter_nil, keeps_no hxv hxe, Bool.false_eq_true, ite_false, List.append_nil])
          | (rw [hg2, hg, hi2, ht, List.filter_append]; simp only [List.filter_cons, List.filter_nil, keeps_no hxv hxe, Bool.not_false, ite_true, List.map_append, List.map_cons, List.map_nil])
  · have : w.ways.val.take i.val = w.ways.val := by simp; scalar_tac
    rw [WP.spec_ok]; subst hw; rw [this] at hk hg
    exact ⟨hk, hg⟩
termination_by (l.val[a.val]'(by scalar_tac)).ways.length - i.val
decreasing_by all_goals (subst hw; scalar_tac)

@[step]
theorem signin.drop_unvouched_loop1_spec (l : alloc.vec.Vec signin.Ways) (a : Usize)
    (gone : alloc.vec.Vec Key) (j : Usize) (ha : a.val < l.length) (hj : j.val ≤ gone.length)
    (hcap : (l.val[a.val]'(by scalar_tac)).removed.length + (gone.length - j.val) < Usize.max) :
    signin.drop_unvouched_loop1 l a gone j ⦃ r => ∃ rem : alloc.vec.Vec Key,
      r.val = l.val.set a.val { (l.val[a.val]'(by scalar_tac)) with removed := rem } ∧
      rem.val = (l.val[a.val]'(by scalar_tac)).removed.val ++ gone.val.drop j.val ⦄ := by
  unfold signin.drop_unvouched_loop1
  simp only [alloc.vec.Vec.len]
  split
  · step as ⟨ w, back, hw, hback ⟩
    step as ⟨ x, hx ⟩
    have hrl : w.removed.length < Usize.max := by rw [hw]; scalar_tac
    step with alloc.vec.Vec.push_spec _ _ hrl as ⟨ v, hv ⟩
    step as ⟨ j1, hj1 ⟩
    subst hback
    step as ⟨ r, rem, hr, hrem ⟩
    all_goals try (simp [alloc.vec.Vec.set_val_eq, alloc.vec.Vec.length, hv, hw] at hcap ⊢; scalar_tac)
    refine ⟨rem, ?_, ?_⟩
    · rw [hr]; simp [alloc.vec.Vec.set_val_eq, hw]
    · rw [hrem]; simp [alloc.vec.Vec.set_val_eq, hv, hw, hj1, hx]
      all_goals (rw [List.drop_eq_getElem_cons (n := j.val) (by scalar_tac)]; simp)
  · rw [WP.spec_ok]
    refine ⟨(l.val[a.val]'(by scalar_tac)).removed, ?_, ?_⟩
    · exact (List.set_getElem_self (by scalar_tac)).symm
    · have : gone.val.drop j.val = [] := by simp; scalar_tac
      simp [this]
termination_by gone.length - j.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem signin.drop_unvouched_spec (l : alloc.vec.Vec signin.Ways) (a : Usize)
    (ha : a.val < l.length)
    (hcap : (l.val[a.val]'(by scalar_tac)).removed.length + (l.val[a.val]'(by scalar_tac)).ways.length < Usize.max) :
    signin.drop_unvouched l a ⦃ r => ∃ (ws : alloc.vec.Vec signin.Way) (rem : alloc.vec.Vec Key),
      r.val = l.val.set a.val { (l.val[a.val]'(by scalar_tac)) with ways := ws, removed := rem } ∧
      ws.val = KeptWays (l.val[a.val]'(by scalar_tac)) ∧
      rem.val = (l.val[a.val]'(by scalar_tac)).removed.val ++ GoneKeys (l.val[a.val]'(by scalar_tac)) ⦄ := by
  unfold signin.drop_unvouched
  simp only [alloc.vec.Vec.len]
  split
  · step as ⟨ kept, gone, hp1, hp2 ⟩
    all_goals try simp
    step as ⟨ w, back, hw, hback ⟩
    subst hback
    have hgl : gone.length ≤ (l.val[a.val]'(by scalar_tac)).ways.length := by
      simp only [alloc.vec.Vec.length] at *; rw [hp2]; unfold GoneKeys; simp
      exact List.length_filter_le _ _
    step as ⟨ r, rem, hr, hrem ⟩
    all_goals try (simp [alloc.vec.Vec.set_val_eq, hw, alloc.vec.Vec.length] at hcap hgl ⊢; scalar_tac)
    refine ⟨kept, rem, ?_, hp1, ?_⟩
    · rw [hr]; simp [alloc.vec.Vec.set_val_eq, hw]
    · rw [hrem]; simp [alloc.vec.Vec.set_val_eq, hw, hp2]
  · exfalso; scalar_tac

/-- The ways vouched for after a hand-over: as before, or its witness alone when none was. -/
def VouchedAfter (w : signin.Ways) (wit : Key) : List Key :=
  if w.vouched.val = [] then [wit] else w.vouched.val

/-- What a hand-over of the root leaves: only that registration changed; the new root in force,
the old one kept among the removed (so it stays taken and speaks for nobody), every removal the
old root asked dropped, the storage name and the sequence number as they were. The ways vouched
for are as before, or the witness alone when none was; the ways no vouched way brought in (the
old root's, an unvouched way's) are dropped and kept as removed. -/
def RootMovedAt (l l' : List signin.Ways) (a : ℕ) (k wit : Key) : Prop :=
  ∃ h : a < l.length, ∃ w' : signin.Ways, l' = l.set a w' ∧
    w'.account = l[a].account ∧ w'.root = k ∧ w'.storage = l[a].storage ∧ w'.last = l[a].last ∧
    w'.pending.val = [] ∧ w'.asked_at = 0#u64 ∧ w'.asks.val = [] ∧ w'.other_adds = 0#u64 ∧ w'.vouched_adds = 0#u64 ∧
    w'.rotations = core.num.U64.saturating_add l[a].rotations 1#u64 ∧ w'.vouched.val = VouchedAfter l[a] wit ∧
    w'.endorsed = l[a].endorsed ∧
    w'.ways.val = l[a].ways.val.filter
      (fun x => decide (x.key ∈ VouchedAfter l[a] wit) || decide (x.key ∈ l[a].endorsed.val)) ∧
    w'.removed.val = l[a].removed.val ++ [l[a].root] ++
      (l[a].ways.val.filter
        (fun x => !(decide (x.key ∈ VouchedAfter l[a] wit) || decide (x.key ∈ l[a].endorsed.val)))).map (·.key)

theorem vec_set_set {α : Type} (v : alloc.vec.Vec α) (i : Usize) (x y : α) :
    alloc.vec.Vec.set (alloc.vec.Vec.set v i x) i y = alloc.vec.Vec.set v i y := by
  rw [alloc.vec.Vec.eq_iff]
  simp [alloc.vec.Vec.set_val_eq]

@[step]
theorem signin.move_root_spec (l : alloc.vec.Vec signin.Ways) (a : Usize) (k wit : Key)
    (ha : a.val < l.length)
    (hcap : (l.val[a.val]'(by scalar_tac)).removed.length + (l.val[a.val]'(by scalar_tac)).ways.length + 1 < Usize.max) :
    signin.move_root l a k wit ⦃ r => RootMovedAt l.val r.val a.val k wit ⦄ := by
  unfold signin.move_root
  simp only [alloc.vec.Vec.len]
  split
  · have hal : a.val < l.val.length := by scalar_tac
    step as ⟨ w, hw ⟩
    step as ⟨ w1, back, hw1, hback ⟩
    subst hback
    have hcap' : w1.removed.val.length < Usize.max := by
      rw [hw1]; simp only [alloc.vec.Vec.length] at hcap; scalar_tac
    step with alloc.vec.Vec.push_spec _ _ hcap' as ⟨ v, hv ⟩
    subst hw1
    step as ⟨ w2, back1, hw2, hback1 ⟩
    subst hback1
    simp only [alloc.vec.Vec.set_val_eq, List.getElem_set_self] at hw2; subst hw2
    step as ⟨ w3, back2, hw3, hback2 ⟩
    subst hback2
    simp only [alloc.vec.Vec.set_val_eq, List.getElem_set_self] at hw3; subst hw3
    step as ⟨ w4, back3, hw4, hback3 ⟩
    subst hback3
    simp only [alloc.vec.Vec.set_val_eq, List.getElem_set_self] at hw4; subst hw4
    step as ⟨ w5, back4, hw5, hback4 ⟩
    subst hback4
    simp only [alloc.vec.Vec.set_val_eq, List.getElem_set_self] at hw5; subst hw5
    step as ⟨ w6, back5, hw6, hback5 ⟩
    subst hback5
    simp only [alloc.vec.Vec.set_val_eq, List.getElem_set_self] at hw6; subst hw6
    step as ⟨ w7, back6, hw7, hback6 ⟩
    subst hback6
    simp only [alloc.vec.Vec.set_val_eq, List.getElem_set_self] at hw7; subst hw7
    step as ⟨ w7b, back6b, hw7b, hback6b ⟩
    subst hback6b
    simp only [alloc.vec.Vec.set_val_eq, List.getElem_set_self] at hw7b; subst hw7b
    step as ⟨ w8, hw8 ⟩
    simp only [alloc.vec.Vec.set_val_eq, List.getElem_set_self] at hw8; subst hw8
    simp only [lift, bind_ok]
    step as ⟨ w9, back7, hw9, hback7 ⟩
    subst hback7
    simp only [alloc.vec.Vec.set_val_eq, List.getElem_set_self] at hw9; subst hw9
    step as ⟨ w10, hw10 ⟩
    simp only [alloc.vec.Vec.set_val_eq, List.getElem_set_self] at hw10; subst hw10
    step as ⟨ b, hb ⟩
    subst hw
    simp only [vec_set_set]
    by_cases hbt : b = true
    · simp only [hbt, ↓reduceIte]
      have hv0 : (l.val[a.val]'hal).vouched.val = [] := by simpa [hbt] using hb
      step as ⟨ v1, hv1 ⟩
      all_goals try (simp; done)
      step as ⟨ p5, hp5a, hp5b ⟩
      rcases p5 with ⟨w11, back8⟩
      simp only at hp5a hp5b ⊢
      subst hp5b hp5a
      simp only [alloc.vec.Vec.set_val_eq, List.getElem_set_self]
      step as ⟨ r, ws, rem, hr, hws, hrem ⟩
      all_goals try (simp_all [alloc.vec.Vec.set_val_eq, alloc.vec.Vec.length]; scalar_tac)
      simp only [vec_set_set, alloc.vec.Vec.set_val_eq, List.getElem_set_self, List.set_set] at hr hws hrem
      refine ⟨hal, _, hr, ?_⟩
      simp only [KeptWays, GoneKeys] at hws hrem
      unfold Keeps at *
      simp_all [VouchedAfter]
    · simp only [hbt, Bool.false_eq_true, ↓reduceIte]
      have hv0 : (l.val[a.val]'hal).vouched.val ≠ [] := fun h => hbt (by simp_all)
      step as ⟨ r, ws, rem, hr, hws, hrem ⟩
      all_goals try (simp_all [alloc.vec.Vec.set_val_eq, alloc.vec.Vec.length]; scalar_tac)
      simp only [vec_set_set, alloc.vec.Vec.set_val_eq, List.getElem_set_self, List.set_set] at hr hws hrem
      refine ⟨hal, _, hr, ?_⟩
      simp only [KeptWays, GoneKeys] at hws hrem
      unfold Keeps at *
      simp_all [VouchedAfter]
  · exfalso; scalar_tac

/-- The recovery key replaced at the users Worker (docs/design/accounts.md, Losing things): a
hand-over that passes `check` is signed by the root in force and witnessed by a listed way that
is vouched (any listed way when none is). After it the account's root is the new key, which is
not the old one; the old root is among the removed, so it is taken for good (`Taken`): never
listed, invited, claimed or a root again; no removal the old root asked is pending any more, so
none of them ever takes effect; and every way still listed is vouched, so a way only the old
root (or an unvouched way) added is gone. -/
theorem signin.root_hand_over (s : signin.SignIn) (n : log.Names) (st : signin.Step) (k wit : Key)
    (hc : st.change = .Root k wit) (hok : StepOK s n st)
    (l' : List signin.Ways) (i : ℕ) (hi : FirstReg s.accounts.val st.account i)
    (hm : RootMovedAt s.accounts.val l' i k wit) :
    (s.accounts.val[i]'hi.1).root = st.«by» ∧ k ≠ st.«by» ∧
      (∃ x ∈ (s.accounts.val[i]'hi.1).ways.val, x.key = wit ∧ x.kind = signin.DEVICE) ∧
      ((s.accounts.val[i]'hi.1).vouched.val ≠ [] → wit ∈ (s.accounts.val[i]'hi.1).vouched.val) ∧
      ∀ (h : i < l'.length), (l'[i]).root = k ∧ st.«by» ∈ (l'[i]).removed.val ∧
        (l'[i]).pending.val = [] ∧
        ∀ x ∈ (l'[i]).ways.val, x.key ∈ (l'[i]).vouched.val ∨ x.key ∈ (l'[i]).endorsed.val := by
  unfold StepOK at hok
  rw [hc] at hok
  obtain ⟨_, j, hj, hby, _, _, _, hwit, hvw, _, hfree, _⟩ := hok
  have := firstReg_unique hj hi; subst this
  obtain ⟨hal, w', hl', _, hroot, _, _, hpend, _, _, _, _, _, hvou, hend, hways, hrem⟩ := hm
  refine ⟨hby, ?_, hwit, hvw, fun h => ?_⟩
  · intro he
    apply hfree.1
    exact ⟨_, List.getElem_mem hi.1, Or.inr (Or.inl (Or.inl (by rw [he]; exact hby)))⟩
  · have hw : l'[j] = w' := by subst hl'; simp
    rw [hw]
    refine ⟨hroot, ?_, hpend, ?_⟩
    · rw [hrem, ← hby]; simp
    · intro x hx
      rw [hways] at hx; rw [hvou, hend]
      simpa using (List.mem_filter.mp hx).2

/-- A lost recovery key replaced from a device: a step completing it passes only for the ask
standing in the account, made by this same device, of the root still in force, for this same
key, a week (`WAIT`) or more of log time before, by a device still listed and vouched, the new
key co-signing. So no device replaces the root sooner than the week its ask was shown to every
device (and mailed), nor without an ask that was not called off. -/
theorem signin.device_root_waits (s : signin.SignIn) (n : log.Names) (st : signin.Step) (k : Key)
    (hcap : WaysCaps s) (h : signin.check s n st = ok (.Ok ())) (hc : st.change = .RootByDevice k) :
    ∃ (i : ℕ) (hi : FirstReg s.accounts.val st.account i) (r : signin.RootAsk),
      (s.accounts.val[i]'hi.1).root_ask = some r ∧ r.«by» = st.«by» ∧ r.new = k ∧
      r.old = (s.accounts.val[i]'hi.1).root ∧ st.«by» ∈ (s.accounts.val[i]'hi.1).vouched.val ∧
      min U64.max (r.since.val + 604800) ≤ st.«at».val ∧ st.proven = true := by
  have hs := signin.check_spec s n st hcap
  rw [h, WP.spec_ok] at hs
  have hok := (hs.1 rfl).2
  rw [hc] at hok
  obtain ⟨i, hi, r, h1, h2, h3, h4, -, h6, h7, h8, -⟩ := hok
  exact ⟨i, hi, r, h1, h2, h3, h4, h6, h7, h8⟩

/-- `apply`: `Ok` exactly when `check` allows; a refused step changes nothing. -/
theorem signin.apply_spec (s : signin.SignIn) (n : log.Names) (st : signin.Step) (hcap : WaysCaps s)
    (he : ∃ s', signin.effect s st false = ok s') :
    signin.apply s n st ⦃ p => (p.1 = .Ok () ↔ StepOK s n st) ∧ (p.1 ≠ .Ok () → p.2 = s) ⦄ := by
  unfold signin.apply signin.apply_rules
  have hc := signin.check_spec s n st hcap
  unfold signin.check at hc
  step with hc as ⟨ r, hr ⟩
  rcases r with ⟨⟩ | e
  · step as ⟨ cf, hcf ⟩
    rw [hcf]; dsimp only
    obtain ⟨s', hs'⟩ := he
    rw [hs']; simp only [bind_ok, WP.spec_ok]
    have := hr.1 rfl
    simp_all
  · step as ⟨ cf, hcf ⟩
    rw [hcf]; dsimp only
    rw [from_residual_err_any]; simp only [bind_ok, WP.spec_ok]
    refine ⟨⟨fun h => by simp at h, fun h => by simpa using hr.2 h⟩, fun _ => ?_⟩
    trivial

/-! Dropping a removed account's ways (`drop_ways`, called after a names-log Remove). -/

/-- What dropping ways of registration `a` leaves: only it changed; its ways now `ws`, the keys
`extra` appended to its removed list. -/
def DroppedAt (l l' : List signin.Ways) (a : ℕ) (extra : List Key) (ws : List signin.Way) : Prop :=
  ∃ hl : l'.length = l.length, ∃ h : a < l.length,
    (∀ j (hj : j < l.length), j ≠ a → l'[j]'(by omega) = l[j]) ∧
    (l'[a]'(by omega)).account = l[a].account ∧ (l'[a]'(by omega)).root = l[a].root ∧
    (l'[a]'(by omega)).ways.val = ws ∧
    (l'[a]'(by omega)).removed.val = l[a].removed.val ++ extra ∧
    (l'[a]'(by omega)).last = l[a].last

theorem droppedAt_trans {l l1 r : List signin.Ways} {a : ℕ} {e1 e2 : List Key}
    {ws1 ws2 : List signin.Way} (h1 : DroppedAt l l1 a e1 ws1) (h2 : DroppedAt l1 r a e2 ws2) :
    DroppedAt l r a (e1 ++ e2) ws2 := by
  obtain ⟨hl1, ha1, hs1, hac1, hro1, -, hre1, hla1⟩ := h1
  obtain ⟨hl2, ha2, hs2, hac2, hro2, hw2, hre2, hla2⟩ := h2
  refine ⟨by omega, ha1, fun j hj hja => ?_, ?_, ?_, hw2, ?_, ?_⟩
  · rw [hs2 j (by omega) hja, hs1 j hj hja]
  · rw [hac2, hac1]
  · rw [hro2, hro1]
  · rw [hre2, hre1, List.append_assoc]
  · rw [hla2, hla1]

theorem droppedAt_refl (l : List signin.Ways) (a : ℕ) (h : a < l.length) :
    DroppedAt l l a [] (l[a].ways.val) :=
  ⟨rfl, h, fun _ _ _ => rfl, rfl, rfl, rfl, by simp, rfl⟩

theorem signin.drop_all_loop_spec (n : ℕ) : ∀ (l : alloc.vec.Vec signin.Ways) (a i : Usize)
    (ws : List signin.Way) (ha : a.val < l.length) (hws : (l.val[a.val]'ha).ways.val = ws)
    (hi : i.val ≤ ws.length) (hn : ws.length - i.val = n)
    (hcap : (l.val[a.val]'ha).removed.val.length + n ≤ Usize.max),
    signin.drop_all_loop l a i ⦃ r => DroppedAt l.val r.val a.val ((ws.drop i.val).map (·.key)) ws ⦄ := by
  induction n with
  | zero =>
    intro l a i ws ha hws hi hn hcap
    unfold signin.drop_all_loop
    step as ⟨ w, hw ⟩
    have hwl : w.ways.val.length = ws.length := by rw [hw, hws]
    rw [if_neg (by scalar_tac), WP.spec_ok]
    have : ws.drop i.val = [] := by simp; omega
    rw [this]
    have := droppedAt_refl l.val a.val (by scalar_tac)
    rw [hws] at this; simpa using this
  | succ n ih =>
    intro l a i ws ha hws hi hn hcap
    unfold signin.drop_all_loop
    step as ⟨ w, hw ⟩
    have hwl : w.ways.val.length = ws.length := by rw [hw, hws]
    rw [if_pos (by scalar_tac)]
    step as ⟨ w1, hw1 ⟩
    step as ⟨ w2, back, hw2, hback ⟩
    subst hback
    have hpc : w2.removed.val.length < Usize.max := by
      have : w2 = l.val[a.val]'ha := hw2
      rw [this]; omega
    step with alloc.vec.Vec.push_spec _ _ hpc as ⟨ v, hv ⟩
    step as ⟨ i2, hi2 ⟩
    have hil : i.val < ws.length := by scalar_tac
    have hw2' : w2 = l.val[a.val]'ha := hw2
    have hal : a.val < (alloc.vec.Vec.set l a { w2 with removed := v }).length := by
      simp [alloc.vec.Vec.set_val_eq, alloc.vec.Vec.length]; exact ha
    have hget : (alloc.vec.Vec.set l a { w2 with removed := v }).val[a.val]'hal =
        { w2 with removed := v } := by
      simp [alloc.vec.Vec.set_val_eq]
    have hx : w1 = ws[i.val]'hil := by
      subst hws; simp_all
    have step1 : DroppedAt l.val (alloc.vec.Vec.set l a { w2 with removed := v }).val a.val
        [w1.key] ws := by
      refine ⟨by simp [alloc.vec.Vec.set_val_eq], ha, fun j hj hja => ?_, ?_, ?_, ?_, ?_, ?_⟩
      · simp [alloc.vec.Vec.set_val_eq, List.getElem_set, Ne.symm hja]
      all_goals simp [alloc.vec.Vec.set_val_eq, hw2', hv, hws]
    have hr := ih (alloc.vec.Vec.set l a { w2 with removed := v }) a i2 ws hal
      (by rw [hget]; simp [hw2', hws]) (by scalar_tac) (by scalar_tac)
      (by rw [hget]; simp [hv, hw2']; omega)
    apply WP.spec_mono hr
    intro r hr'
    have := droppedAt_trans step1 hr'
    have hd : ws.drop i.val = ws[i.val] :: ws.drop (i.val + 1) := List.drop_eq_getElem_cons hil
    rw [hd, List.map_cons, ← hx]
    rw [hi2] at this
    simpa using this

/-- `drop_all`: registration `a`'s ways all gone, their keys appended to its removed list. -/
theorem signin.drop_all_spec (l : alloc.vec.Vec signin.Ways) (a : Usize) (ha : a.val < l.length)
    (hcap : (l.val[a.val]'ha).removed.val.length + (l.val[a.val]'ha).ways.val.length ≤ Usize.max) :
    signin.drop_all l a ⦃ r => DroppedAt l.val r.val a.val
      ((l.val[a.val]'ha).ways.val.map (·.key)) [] ⦄ := by
  unfold signin.drop_all
  simp only [alloc.vec.Vec.len]
  rw [if_pos (by scalar_tac)]
  have h0 := signin.drop_all_loop_spec _ l a 0#usize _ ha rfl (by simp) rfl (by simpa using hcap)
  step with h0 as ⟨ l1, hl1 ⟩
  have hl := hl1.1
  step as ⟨ w, back, hw, hback ⟩
  rw [hback]
  have h2 : DroppedAt l1.val (alloc.vec.Vec.set l1 a { w with ways := alloc.vec.Vec.new signin.Way }).val
      a.val [] [] := by
    refine ⟨by simp [alloc.vec.Vec.set_val_eq], by scalar_tac, fun j hj hja => ?_, ?_, ?_, ?_, ?_, ?_⟩
    · simp [alloc.vec.Vec.set_val_eq, List.getElem_set, Ne.symm hja]
    all_goals simp [alloc.vec.Vec.set_val_eq, hw]
  simpa using droppedAt_trans hl1 h2

/-- Room to drop: a registration's removed and listed ways fit together in a `usize`. -/
def DropCaps (s : signin.SignIn) : Prop :=
  ∀ w ∈ s.accounts.val, w.removed.val.length + w.ways.val.length ≤ Usize.max

/-- `drop_ways`: with no registration nothing changes; else the first one's ways all move to its
removed list and nothing else changes. -/
theorem signin.drop_ways_spec (s : signin.SignIn) (k : Key) (hcap : DropCaps s) :
    signin.drop_ways s k ⦃ s' => ((∀ w ∈ s.accounts.val, w.account ≠ k) ∧ s' = s) ∨
      ∃ i, ∃ h : FirstReg s.accounts.val k i, DroppedAt s.accounts.val s'.accounts.val i
        ((s.accounts.val[i]'h.1).ways.val.map (·.key)) [] ⦄ := by
  unfold signin.drop_ways
  step as ⟨ o, ho ⟩
  rcases o with _ | x
  · rw [WP.spec_ok]; exact Or.inl ⟨ho, rfl⟩
  · have hx : x.val < s.accounts.length := ho.1
    step with signin.drop_all_spec s.accounts x hx
      (hcap _ (List.getElem_mem _)) as ⟨ v, hv ⟩
    exact Or.inr ⟨x.val, ho, hv⟩

theorem firstReg_dropped {l l' : List signin.Ways} {a : ℕ} {e : List Key} {ws : List signin.Way}
    (h : DroppedAt l l' a e ws) {k : Key} {i : ℕ} (hi : FirstReg l' k i) : FirstReg l k i := by
  obtain ⟨hl, ha, hs, hac, -⟩ := h
  have acc : ∀ j (hj : j < l.length), (l'[j]'(by omega)).account = l[j].account := by
    intro j hj
    by_cases hja : j = a
    · subst hja; exact hac
    · rw [hs j hj hja]
  obtain ⟨hil, hik, hib⟩ := hi
  exact ⟨by omega, by rw [← acc i (by omega)]; exact hik,
    fun j hj => by rw [← acc j (by omega)]; exact hib j hj⟩

/-- After `drop_ways` the account's registration lists no way, and every key that was taken
(dropped ways included: they move to its removed list) stays taken, so none can be listed
again or speak for anyone. -/
theorem signin.drop_ways_drops (s : signin.SignIn) (k : Key) (hcap : DropCaps s) :
    signin.drop_ways s k ⦃ s' => s'.accounts.val.length = s.accounts.val.length ∧
      (∀ i (h : FirstReg s'.accounts.val k i), (s'.accounts.val[i]'h.1).ways.val = []) ∧
      ∀ x, Taken s x → Taken s' x ⦄ := by
  apply WP.spec_mono (signin.drop_ways_spec s k hcap)
  rintro s' (⟨hno, rfl⟩ | ⟨i0, hf0, hd⟩)
  · refine ⟨rfl, fun i h => absurd h.2.1 (hno _ (List.getElem_mem h.1)), fun x hx => hx⟩
  · have hd' := hd
    obtain ⟨hl, ha, hs, hac, hro, hw, hre, -⟩ := hd
    refine ⟨hl, fun i h => ?_, fun x hx => ?_⟩
    · have := firstReg_unique (firstReg_dropped hd' h) hf0; subst this; exact hw
    · obtain ⟨w, hwm, hu⟩ := hx
      obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hwm
      refine ⟨s'.accounts.val[j]'(by omega), List.getElem_mem _, ?_⟩
      by_cases hja : j = i0
      · subst hja
        rcases hu with hu | (hu | ⟨y, hy, hyx⟩) | hu
        · exact Or.inl (by rw [hac]; exact hu)
        · exact Or.inr (Or.inl (Or.inl (by rw [hro]; exact hu)))
        · refine Or.inr (Or.inr ?_)
          rw [hre]; exact List.mem_append_right _ (List.mem_map.2 ⟨y, hy, hyx⟩)
        · refine Or.inr (Or.inr ?_)
          rw [hre]; exact List.mem_append_left _ hu
      · rw [hs j hj hja]; exact hu

end AccountsCore
