import AccountsProofs.Hold
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

/-!
`signin.rs`, ways in (the model is `proofs/model/Accounts/SignIn.lean`).

* `signin.speaker_ok_spec`: the model's `SpeakerOk`: a registered account's root or listed
  ways, else the account's own key.
* `signin.check_spec`: per change, exactly the model's rules (`RegisterOK`, `AddOK`, `RemoveOK`).
* `signin.check_remove_ok` (g): a revoke of a listed way by the root or another listed way with
  a fresh sequence number is never refused, whatever the account's size, when the way is not
  vouched or a vouched way signs. The root or an unvouched way removing a vouched way is first
  only asked (`RemoveRules`: refused while `Waits`, a week of log time); a vouched way's step
  (`check_contest_spec`) cancels the ask.
* `signin.check_root_spec`: a hand-over of the root is by the root in force, co-signed by the
  new key, witnessed by a listed way that is vouched (any listed way when none is).
* `signin.root_hand_over` (with `move_root_spec`): after it the new root is in force, the old
  one is taken for good, nothing the old root asked is pending, and every way still listed is
  vouched (a way only the old root or an unvouched way added is dropped and kept as removed).
* `signin.check_adds_proven` (h): a step that adds a key passes only if the key co-signed it
  and no account uses it and the names log does not name it.
* `signin.check_entry_speaker`: a names-log entry passes only when its signer speaks for it.
* `signin.remove_way_spec`: a revoke takes the way off the list and keeps it as removed.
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

/-- A names-log entry passes the sign-in rule only when its signer speaks for it. -/
theorem signin.check_entry_speaker (s : signin.SignIn) (n : log.Names) (e : log.Entry) (k : Key) :
    signin.check_entry s n e k ⦃ r => r = .Ok () → SpeakerOk s n e.signer k ⦄ := by
  unfold signin.check_entry
  step as ⟨ b, hb ⟩
  split
  · have hs := hb.1 ‹_›
    split <;> first
      | (rw [WP.spec_ok]; exact fun _ => hs)
      | (step as ⟨ c, hc ⟩; split <;> (rw [WP.spec_ok]; exact fun _ => hs))
  · rw [WP.spec_ok]; simp

/-- `check_register`, as the model's `register`. -/
def RegisterOK (s : signin.SignIn) (n : log.Names) (st : signin.Step) (root : Key)
    (w : signin.Way) : Prop :=
  (HasAccount n st.account ∧ st.account ∉ n.removed.val) ∧
    (∀ x ∈ s.accounts.val, x.account ≠ st.account) ∧
    st.«by» = st.account ∧ w.kind.val ≤ 3 ∧ st.proven = true ∧ root ≠ w.key ∧ FreeWay s n w.key ∧
    (root = st.account ∨ FreeWay s n root)

@[step]
theorem signin.check_register_spec (s : signin.SignIn) (n : log.Names) (st : signin.Step)
    (root : Key) (w : signin.Way) :
    signin.check_register s n st root w ⦃ r => r = .Ok () ↔ RegisterOK s n st root w ⦄ := by
  unfold signin.check_register RegisterOK signin.kind_ok
  step as ⟨ m, hm ⟩
  split
  swap
  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
    exact fun h1 h2 => absurd (hm.2 ⟨h1, h2⟩) ‹_›
  · have hacc := hm.1 ‹_›
    try simp only [bind_ok, bind_tc_ok, ↓reduceIte, Bool.false_eq_true]
    step as ⟨ o1, ho1 ⟩
    rcases o1 with _ | y
    · dsimp only; try simp only [bind_ok, bind_tc_ok, ↓reduceIte, Bool.false_eq_true]
      step as ⟨ b2, hb2 ⟩
      split
      · have hby := hb2.1 ‹_›
        simp only [signin.PASSWORD]
        split
        · rename_i hk
          split
          · rename_i hp
            step as ⟨ b4, hb4 ⟩
            split
            · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
              exact fun _ _ _ _ _ _ h => absurd (hb4.1 ‹_›) h
            · step as ⟨ b5, hb5 ⟩
              split
              · step as ⟨ b6, hb6 ⟩
                split
                · rw [WP.spec_ok]; simp only [true_iff]
                  exact ⟨hacc.1, hacc.2, ho1, hby, by scalar_tac, hp, fun h => ‹¬ b4 = true› (hb4.2 h),
                    hb5.1 ‹_›, Or.inl (hb6.1 ‹_›)⟩
                · step as ⟨ b7, hb7 ⟩
                  split
                  · rw [WP.spec_ok]; simp only [true_iff]
                    exact ⟨hacc.1, hacc.2, ho1, hby, by scalar_tac, hp, fun h => ‹¬ b4 = true› (hb4.2 h),
                      hb5.1 ‹_›, Or.inr (hb7.1 ‹_›)⟩
                  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
                    intro _ _ _ _ _ _ _ _ h
                    rcases h with h | h
                    · exact ‹¬ b6 = true› (hb6.2 h)
                    · exact ‹¬ b7 = true› (hb7.2 h)
              · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
                exact fun _ _ _ _ _ _ _ h => absurd (hb5.2 h) ‹_›
          · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
            rename_i hp; exact fun _ _ _ _ _ h => absurd h (by simpa using hp)
        · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
          rename_i hk; exact fun _ _ _ _ h => absurd h (by scalar_tac)
      · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
        exact fun _ _ _ h => absurd (hb2.2 h) ‹_›
    · obtain ⟨hy, hya, -⟩ := ho1
      dsimp only; try simp only [bind_ok, bind_tc_ok, ↓reduceIte, Bool.false_eq_true]
      simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]
      exact fun _ _ h => absurd hya (h _ (List.getElem_mem hy))

/-- Room in memory: no registration's removed list near `usize::MAX` (inputs fit in memory). -/
def WaysCaps (s : signin.SignIn) : Prop := ∀ w ∈ s.accounts.val, w.removed.val.length + 32 ≤ Usize.max

/-- `check_add` (with the registration found, a fresh sequence number): the model's `add`. -/
def AddRules (s : signin.SignIn) (n : log.Names) (w : signin.Ways) (x : signin.Way) (by_ : Key)
    (proven : Bool) : Prop :=
  Speaks w by_ ∧ x.kind.val ≤ 3 ∧ proven = true ∧ FreeWay s n x.key ∧
    w.ways.val.length < 32 ∧ w.ways.val.length + w.removed.val.length < 256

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
  · simp only [signin.PASSWORD]
    split
    · split
      · step as ⟨ b2, hb2 ⟩
        split
        · simp only [alloc.vec.Vec.len, signin.MAX_WAYS, signin.MAX_KEYS]
          split
          · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
            intro _ _ _ _ h; scalar_tac
          · step as ⟨ i3, hi3 ⟩
            split
            · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
              intro _ _ _ _ _ h; scalar_tac
            · rw [WP.spec_ok]; simp only [true_iff]
              exact ⟨hb.1 ‹_›, by scalar_tac, by assumption, hb2.1 ‹_›, by scalar_tac, by scalar_tac⟩
        · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
          exact fun _ _ _ h => absurd (hb2.2 h) ‹_›
      · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
        rename_i hp; exact fun _ _ h => absurd h (by simpa using hp)
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
      exact fun _ h => absurd h (by scalar_tac)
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
theorem signin.WAIT_spec : signin.WAIT ⦃ x => x.val = 604800 ⦄ := by
  unfold signin.WAIT; step*

theorem saturating_add_val (x y : U64) :
    (core.num.U64.saturating_add x y).val = min U64.max (x.val + y.val) := by
  simp only [core.num.U64.saturating_add, UScalar.saturating_add, UScalar.val]
  simp [U64.max, U64.numBits]

/-- A removal asked at `since` is still waiting at log time `at`: less than a week (604800 s)
later (`WAIT`, saturating). -/
def Waits (since «at» : U64) : Prop := «at».val < min U64.max (since.val + 604800)

/-- `check_remove`: speaks, listed, not itself; and a vouched way, removed by the root or an
unvouched way after the removal was asked, only once the week is over. Nothing about room. -/
def RemoveRules (w : signin.Ways) (k by_ : Key) («at» : U64) : Prop :=
  Speaks w by_ ∧ (∃ x ∈ w.ways.val, x.key = k) ∧ k ≠ by_ ∧
    (k ∈ w.vouched.val → by_ ∉ w.vouched.val → ∀ since, PendingSince w.pending.val k = some since →
      ¬ Waits since «at»)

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
      · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and, not_not]
        exact fun _ _ h => absurd (hd.1 ‹_›) h
      · have hkb : k ≠ by_ := fun h => ‹¬ d = true› (hd.2 h)
        step as ⟨ e, he ⟩
        split
        · rename_i het
          step as ⟨ f, hf ⟩
          split
          · rename_i hft
            rw [WP.spec_ok]; simp only [true_iff]
            exact ⟨hb.1 ‹_›, hc.1 ‹_›, hkb, fun _ h => absurd (by simpa [Vec.deref_val] using hf.mp hft) h⟩
          · rename_i hft
            have hnb : by_ ∉ w.vouched.val := fun h => hft (hf.mpr (by simpa [Vec.deref_val] using h))
            have hkv : k ∈ w.vouched.val := by simpa [Vec.deref_val] using he.mp het
            step as ⟨ o, ho ⟩
            rcases o with _ | since
            · rw [WP.spec_ok]; simp only [true_iff]
              refine ⟨hb.1 ‹_›, hc.1 ‹_›, hkb, fun _ _ x hx => ?_⟩
              simp [Vec.deref_val] at ho; rw [← ho] at hx; cases hx
            · step as ⟨ wt, hwt ⟩
              simp only [lift, bind_ok]
              have hsat := saturating_add_val since wt
              rw [hwt] at hsat
              have hps : PendingSince w.pending.val k = some since := by simpa [Vec.deref_val] using ho.symm
              split
              · rename_i hlt
                rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
                intro ⟨_, _, _, h⟩
                exact h hkv hnb since hps (by unfold Waits; scalar_tac)
              · rename_i hlt
                rw [WP.spec_ok]; simp only [true_iff]
                refine ⟨hb.1 ‹_›, hc.1 ‹_›, hkb, fun _ _ x hx => ?_⟩
                rw [hps] at hx; cases hx
                unfold Waits; scalar_tac
        · rename_i het
          rw [WP.spec_ok]; simp only [true_iff]
          exact ⟨hb.1 ‹_›, hc.1 ‹_›, hkb, fun h => absurd (he.mpr (by simpa [Vec.deref_val] using h)) het⟩
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
      exact fun _ h => absurd (hc.2 h) ‹_›
  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
    exact fun h => absurd (hb.2 h) ‹_›

/-- `check_root` (with the registration found, a fresh sequence number): only the root in force,
co-signed by the new root, witnessed by a listed way that is vouched (any listed way when none
is), to a key nobody uses or waits for, with room for the old root among the removed. -/
def RootRules (s : signin.SignIn) (n : log.Names) (w : signin.Ways) (k wit by_ : Key)
    (proven : Bool) : Prop :=
  w.root = by_ ∧ proven = true ∧ (∃ x ∈ w.ways.val, x.key = wit) ∧
    (w.vouched.val ≠ [] → wit ∈ w.vouched.val) ∧ FreeWay s n k ∧ w.ways.val.length ≤ 32 ∧
    w.ways.val.length + w.removed.val.length < 256

@[step]
theorem signin.check_root_spec (s : signin.SignIn) (n : log.Names) (a : Usize) (k wit by_ : Key)
    (p : Bool) (ha : a.val < s.accounts.length) (hc : WaysCaps s) :
    signin.check_root s n a k wit by_ p ⦃ r =>
      r = .Ok () ↔ RootRules s n (s.accounts.val[a.val]'(by scalar_tac)) k wit by_ p ⦄ := by
  unfold signin.check_root RootRules
  step as ⟨ w, hw ⟩
  have hroom : w.removed.val.length + 32 ≤ Usize.max := by
    rw [hw]; exact hc _ (List.getElem_mem _)
  rw [← hw]
  step as ⟨ b, hb ⟩
  split
  · split
    · step as ⟨ l, hl ⟩
      simp only [Vec.deref_val] at hl
      split
      · rename_i hlt
        step as ⟨ e, he ⟩
        split
        · rename_i het
          have hv0 : w.vouched.val = [] := by simpa using he.mp het
          step as ⟨ b1, hb1 ⟩
          split
          · simp only [alloc.vec.Vec.len, signin.MAX_WAYS, signin.MAX_KEYS]
            split
            · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
              intro _ _ _ _ _ h; scalar_tac
            · step as ⟨ i2, hi2 ⟩
              split
              · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
                intro _ _ _ _ _ _ h; scalar_tac
              · rw [WP.spec_ok]; simp only [true_iff]
                exact ⟨hb.1 ‹_›, by assumption, hl.1 hlt, fun h => absurd hv0 h, hb1.1 ‹_›,
                  by scalar_tac, by scalar_tac⟩
          · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
            exact fun _ _ _ _ h => absurd (hb1.2 h) ‹_›
        · rename_i het
          have hv0 : w.vouched.val ≠ [] := fun h => het (he.mpr (by simp [h]))
          step as ⟨ c, hcw ⟩
          split
          · rename_i hct
            have hwv : wit ∈ w.vouched.val := by simpa [Vec.deref_val] using hcw.mp hct
            step as ⟨ b1, hb1 ⟩
            split
            · simp only [alloc.vec.Vec.len, signin.MAX_WAYS, signin.MAX_KEYS]
              split
              · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
                intro _ _ _ _ _ h; scalar_tac
              · step as ⟨ i2, hi2 ⟩
                split
                · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
                  intro _ _ _ _ _ _ h; scalar_tac
                · rw [WP.spec_ok]; simp only [true_iff]
                  exact ⟨hb.1 ‹_›, by assumption, hl.1 hlt, fun _ => hwv, hb1.1 ‹_›,
                    by scalar_tac, by scalar_tac⟩
            · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
              exact fun _ _ _ _ h => absurd (hb1.2 h) ‹_›
          · rename_i hct
            rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
            exact fun _ _ _ h => absurd (hcw.mpr (by simpa [Vec.deref_val] using h hv0)) hct
      · rename_i hlt
        rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
        exact fun _ _ h => absurd (hl.2 h) hlt
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
      rename_i hp; exact fun _ h => absurd h (by simpa using hp)
  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
    exact fun h => absurd (hb.2 h) ‹_›

@[step]
theorem signin.check_contest_spec (s : signin.SignIn) (a : Usize) (by_ : Key)
    (ha : a.val < s.accounts.length) :
    signin.check_contest s a by_ ⦃ r =>
      r = .Ok () ↔ by_ ∈ (s.accounts.val[a.val]'(by scalar_tac)).vouched.val ⦄ := by
  unfold signin.check_contest
  step as ⟨ w, hw ⟩
  rw [← hw]
  step as ⟨ b, hb ⟩
  simp only [Vec.deref_val] at hb
  split
  · rw [WP.spec_ok]; simp only [true_iff]; exact hb.1 ‹_›
  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]; exact fun h => ‹¬ b = true› (hb.2 h)

/-- `check`: per change, exactly the model's rules. -/
def StepOK (s : signin.SignIn) (n : log.Names) (st : signin.Step) : Prop :=
  st.account ∉ n.removed.val ∧
  match st.change with
  | .Register root w => RegisterOK s n st root w
  | .Add x => ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      (s.accounts.val[i]'h.1).last.val < st.seq.val ∧
      AddRules s n (s.accounts.val[i]'h.1) x st.«by» st.proven
  | .Remove k => ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      (s.accounts.val[i]'h.1).last.val < st.seq.val ∧
      RemoveRules (s.accounts.val[i]'h.1) k st.«by» st.«at»
  | .Root k wit => ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      (s.accounts.val[i]'h.1).last.val < st.seq.val ∧
      RootRules s n (s.accounts.val[i]'h.1) k wit st.«by» st.proven
  | .Contest => ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      (s.accounts.val[i]'h.1).last.val < st.seq.val ∧
      st.«by» ∈ (s.accounts.val[i]'h.1).vouched.val

@[step]
theorem signin.check_spec (s : signin.SignIn) (n : log.Names) (st : signin.Step) (hcap : WaysCaps s) :
    signin.check s n st ⦃ r => r = .Ok () ↔ StepOK s n st ⦄ := by
  unfold signin.check StepOK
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
      split
      · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists, not_and]
        intro j hj hl
        have := firstReg_unique hj ho; subst this
        rw [← hw] at hl; scalar_tac
      · step with signin.check_add_spec s n i x st.«by» st.proven ho.1 hcap as ⟨ r, hr ⟩
        rw [hr]
        constructor
        · intro h; exact ⟨i.val, ho, by rw [← hw]; scalar_tac, h⟩
        · rintro ⟨j, hj, -, h⟩
          have := firstReg_unique hj ho; subst this; exact h
  · rename_i k hc
    simp only [hc]
    step as ⟨ o, ho ⟩
    rcases o with _ | i
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists]
      intro j hj; exact absurd hj.2.1 (ho _ (List.getElem_mem hj.1))
    · step as ⟨ w, hw ⟩
      split
      · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists, not_and]
        intro j hj hl
        have := firstReg_unique hj ho; subst this
        rw [← hw] at hl; scalar_tac
      · step with signin.check_remove_spec s i k st.«by» st.«at» ho.1 as ⟨ r, hr ⟩
        rw [hr]
        constructor
        · intro h; exact ⟨i.val, ho, by rw [← hw]; scalar_tac, h⟩
        · rintro ⟨j, hj, -, h⟩
          have := firstReg_unique hj ho; subst this; exact h
  · rename_i k wit hc
    simp only [hc]
    step as ⟨ o, ho ⟩
    rcases o with _ | i
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists]
      intro j hj; exact absurd hj.2.1 (ho _ (List.getElem_mem hj.1))
    · step as ⟨ w, hw ⟩
      split
      · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists, not_and]
        intro j hj hl
        have := firstReg_unique hj ho; subst this
        rw [← hw] at hl; scalar_tac
      · step with signin.check_root_spec s n i k wit st.«by» st.proven ho.1 hcap as ⟨ r, hr ⟩
        rw [hr]
        constructor
        · intro h; exact ⟨i.val, ho, by rw [← hw]; scalar_tac, h⟩
        · rintro ⟨j, hj, -, h⟩
          have := firstReg_unique hj ho; subst this; exact h
  · rename_i hc
    simp only [hc]
    step as ⟨ o, ho ⟩
    rcases o with _ | i
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists]
      intro j hj; exact absurd hj.2.1 (ho _ (List.getElem_mem hj.1))
    · step as ⟨ w, hw ⟩
      split
      · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_exists, not_and]
        intro j hj hl
        have := firstReg_unique hj ho; subst this
        rw [← hw] at hl; scalar_tac
      · step with signin.check_contest_spec s i st.«by» ho.1 as ⟨ r, hr ⟩
        rw [hr]
        constructor
        · intro h; exact ⟨i.val, ho, by rw [← hw]; scalar_tac, h⟩
        · rintro ⟨j, hj, -, h⟩
          have := firstReg_unique hj ho; subst this; exact h

theorem spec_exists {α : Type} {f : Result α} {P : α → Prop} (h : f ⦃ r => P r ⦄) :
    ∃ r, f = ok r ∧ P r := by
  cases f with
  | ret r => exact ⟨r, rfl, (WP.spec_ok r).1 h⟩
  | vis e k => exact absurd h (by simp [WP.spec_vis])
  | div => exact absurd h (by simp [WP.spec_div])

/-- (g) A revoke of a listed way, by the root or another listed way, with a fresh sequence
number, is never refused when the way is not vouched or a vouched way signs: nothing about the
account's size can stop it. (The root or an unvouched way removing a vouched way waits a week
after asking; any vouched way's step cancels the ask.) -/
theorem signin.check_remove_ok (s : signin.SignIn) (n : log.Names) (st : signin.Step) (k : Key)
    (hc : st.change = .Remove k) (i : ℕ) (hi : FirstReg s.accounts.val st.account i)
    (hseq : (s.accounts.val[i]'hi.1).last.val < st.seq.val)
    (hb : Speaks (s.accounts.val[i]'hi.1) st.«by»)
    (hk : ∃ x ∈ (s.accounts.val[i]'hi.1).ways.val, x.key = k) (hkb : k ≠ st.«by»)
    (hv : k ∉ (s.accounts.val[i]'hi.1).vouched.val ∨ st.«by» ∈ (s.accounts.val[i]'hi.1).vouched.val)
    (hcap : WaysCaps s) (hnr : st.account ∉ n.removed.val) :
    signin.check s n st = ok (.Ok ()) := by
  obtain ⟨r, hr, hp⟩ := spec_exists (signin.check_spec s n st hcap)
  rw [hr]
  congr 1
  have hw : k ∈ (s.accounts.val[i]'hi.1).vouched.val → st.«by» ∉ (s.accounts.val[i]'hi.1).vouched.val →
      ∀ since, PendingSince (s.accounts.val[i]'hi.1).pending.val k = some since → ¬ Waits since st.«at» := by
    intro h1 h2
    rcases hv with h | h
    · exact absurd h1 h
    · exact absurd h h2
  exact hp.2 (by unfold StepOK; rw [hc]; exact ⟨hnr, i, hi, hseq, hb, hk, hkb, hw⟩)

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
    obtain ⟨-, -, -, -, -, hp, hf, -⟩ := hok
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
      st.«by» ∈ (s.accounts.val[i]'h.1).vouched.val) := by
  have hs := signin.check_spec s n st hcap
  rw [h, WP.spec_ok] at hs
  obtain ⟨hnr, hok⟩ := hs.1 rfl
  refine ⟨fun root w hc => ?_, fun w hc => ?_, fun k hc => ?_, fun k w hc => ?_, fun hc => ?_⟩
  · rw [hc] at hok; exact hok.2.2.1
  · rw [hc] at hok; obtain ⟨i, hi, -, hb, -⟩ := hok; exact ⟨hnr, Or.inl ⟨i, hi, hb⟩⟩
  · rw [hc] at hok; obtain ⟨i, hi, -, hb, -⟩ := hok; exact ⟨hnr, Or.inl ⟨i, hi, hb⟩⟩
  · rw [hc] at hok; obtain ⟨i, hi, -, hb, -⟩ := hok; exact ⟨hnr, Or.inl ⟨i, hi, Or.inl hb⟩⟩
  · rw [hc] at hok; obtain ⟨i, hi, -, hb⟩ := hok; exact ⟨i, hi, hb⟩

/-- A removed account's sign-in steps are all refused (`Removed`), whatever they change. -/
theorem signin.check_removed (s : signin.SignIn) (n : log.Names) (st : signin.Step)
    (h : st.account ∈ n.removed.val) :
    signin.check s n st ⦃ r => r = .Err .Removed ⦄ := by
  unfold signin.check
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

@[step]
theorem signin.move_root_loop_spec (l : alloc.vec.Vec signin.Ways) (a : Usize) (v : alloc.vec.Vec Key)
    (i : Usize) (ha : a.val < l.length) (hi : i.val ≤ (l.val[a.val]'(by scalar_tac)).ways.length)
    (hv : v.val = ((l.val[a.val]'(by scalar_tac)).ways.val.take i.val).map (·.key)) :
    signin.move_root_loop l a v i ⦃ r => r.val = (l.val[a.val]'(by scalar_tac)).ways.val.map (·.key) ⦄ := by
  unfold signin.move_root_loop
  step as ⟨ w, hw ⟩
  simp only [alloc.vec.Vec.len]
  split
  · step as ⟨ x, hx ⟩
    have ht : w.ways.val.take (i.val + 1) = w.ways.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hvl : v.length < Usize.max := by
      simp only [alloc.vec.Vec.length, hv, List.length_map, List.length_take]; subst hw; scalar_tac
    step with alloc.vec.Vec.push_spec _ _ hvl as ⟨ v1, hv1 ⟩
    step as ⟨ i2, hi2 ⟩
    step as ⟨ r, hr ⟩
    all_goals (try subst hw)
    all_goals first
      | exact hr
      | scalar_tac
      | (rw [hv1, hv, hi2, ht]; simp)
  · rw [WP.spec_ok, ← hw]
    have : w.ways.val.take i.val = w.ways.val := by simp; scalar_tac
    subst hw; rw [hv, this]
termination_by (l.val[a.val]'(by scalar_tac)).ways.length - i.val
decreasing_by all_goals (subst hw; simp_all; scalar_tac)

/-- The ways a vouched way brought in (kept by a hand-over) and the others (dropped by it). -/
def KeptWays (w : signin.Ways) : List signin.Way := w.ways.val.filter fun x => decide (x.key ∈ w.vouched.val)
def GoneKeys (w : signin.Ways) : List Key :=
  (w.ways.val.filter fun x => !decide (x.key ∈ w.vouched.val)).map (·.key)

@[step]
theorem signin.drop_unvouched_loop0_spec (l : alloc.vec.Vec signin.Ways) (a : Usize)
    (kept : alloc.vec.Vec signin.Way) (gone : alloc.vec.Vec Key) (i : Usize) (ha : a.val < l.length)
    (hi : i.val ≤ (l.val[a.val]'(by scalar_tac)).ways.length)
    (hk : kept.val = ((l.val[a.val]'(by scalar_tac)).ways.val.take i.val).filter
      fun x => decide (x.key ∈ (l.val[a.val]'(by scalar_tac)).vouched.val))
    (hg : gone.val = (((l.val[a.val]'(by scalar_tac)).ways.val.take i.val).filter
      fun x => !decide (x.key ∈ (l.val[a.val]'(by scalar_tac)).vouched.val)).map (·.key)) :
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
        | (rw [hk2, hk, hi2, ht]; simp [hxv])
        | (rw [hg, hi2, ht]; simp [hxv])
    · rename_i hbt
      have hxv : x.key ∉ w.vouched.val := fun h => hbt (hb.mpr (by simpa [Vec.deref_val] using h))
      step with alloc.vec.Vec.push_spec _ _ hgl as ⟨ g2, hg2 ⟩
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      all_goals (try subst hw)
      all_goals first
        | exact hr
        | scalar_tac
        | (rw [hk, hi2, ht]; simp [hxv])
        | (rw [hg2, hg, hi2, ht]; simp [hxv])
  · have : w.ways.val.take i.val = w.ways.val := by simp; scalar_tac
    rw [WP.spec_ok]; subst hw; rw [this] at hk hg
    exact ⟨hk, hg⟩
termination_by (l.val[a.val]'(by scalar_tac)).ways.length - i.val
decreasing_by all_goals (subst hw; simp_all; scalar_tac)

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

/-- What a hand-over of the root leaves: only that registration changed; the new root in force,
the old one kept among the removed (so it stays taken and speaks for nobody), every removal the
old root asked dropped, the storage name as it was. With none vouched, every way listed is
vouched from now on; otherwise the ways no vouched way brought in (the old root's, an unvouched
way's) are dropped and kept as removed. -/
def RootMovedAt (l l' : List signin.Ways) (a : ℕ) (k : Key) (q : U64) : Prop :=
  ∃ h : a < l.length, ∃ w' : signin.Ways, l' = l.set a w' ∧
    w'.account = l[a].account ∧ w'.root = k ∧ w'.storage = l[a].storage ∧ w'.last = q ∧
    w'.pending.val = [] ∧
    (l[a].vouched.val = [] → w'.ways = l[a].ways ∧ w'.vouched.val = l[a].ways.val.map (·.key) ∧
      w'.removed.val = l[a].removed.val ++ [l[a].root]) ∧
    (l[a].vouched.val ≠ [] → w'.ways.val = KeptWays l[a] ∧ w'.vouched = l[a].vouched ∧
      w'.removed.val = l[a].removed.val ++ [l[a].root] ++ GoneKeys l[a])

@[step]
theorem signin.move_root_spec (l : alloc.vec.Vec signin.Ways) (a : Usize) (k : Key) (q : U64)
    (ha : a.val < l.length)
    (hcap : (l.val[a.val]'(by scalar_tac)).removed.length + (l.val[a.val]'(by scalar_tac)).ways.length + 1 < Usize.max) :
    signin.move_root l a k q ⦃ r => RootMovedAt l.val r.val a.val k q ⦄ := by
  unfold signin.move_root
  simp only [alloc.vec.Vec.len]
  split
  · step as ⟨ w, hw ⟩
    step as ⟨ w1, back, hw1, hback ⟩
    subst hback
    have hcap' : w1.removed.val.length < Usize.max := by
      rw [hw1]; simp only [alloc.vec.Vec.length] at hcap; scalar_tac
    step with alloc.vec.Vec.push_spec _ _ hcap' as ⟨ v, hv ⟩
    step as ⟨ w2, back1, hw2, hback1 ⟩
    subst hback1
    step as ⟨ w3, back2, hw3, hback2 ⟩
    subst hback2
    step as ⟨ w4, back3, hw4, hback3 ⟩
    subst hback3
    step as ⟨ w5, hw5 ⟩
    step as ⟨ b, hb ⟩
    have hal : a.val < l.val.length := by scalar_tac
    simp only [alloc.vec.Vec.set_val_eq, List.getElem_set_self] at hw2 hw3 hw4 hw5
    split
    · rename_i hbt
      step as ⟨ v1, hv1 ⟩
      all_goals try (simp [alloc.vec.Vec.set_val_eq]; done)
      all_goals try (simp [alloc.vec.Vec.set_val_eq]; scalar_tac)
      step as ⟨ w6, back4, hw6, hback4 ⟩
      subst hback4
      simp only [alloc.vec.Vec.set_val_eq, List.getElem_set_self] at hw6 hv1
      subst hw6 hw5 hw4 hw3 hw2 hw1 hw
      refine ⟨hal, _, by simp [alloc.vec.Vec.set_val_eq]; rfl, ?_⟩
      simp_all
    · rename_i hbt
      step as ⟨ r, ws, rem, hr, hws, hrem ⟩
      all_goals try (simp_all [alloc.vec.Vec.set_val_eq, alloc.vec.Vec.length]; scalar_tac)
      subst hw5 hw4 hw3 hw2 hw1 hw
      simp only [alloc.vec.Vec.set_val_eq, List.getElem_set_self, List.set_set] at hr hws hrem
      refine ⟨hal, _, hr, ?_⟩
      simp_all [KeptWays, GoneKeys]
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
    (hm : RootMovedAt s.accounts.val l' i k st.seq) :
    (s.accounts.val[i]'hi.1).root = st.«by» ∧ k ≠ st.«by» ∧
      (∃ x ∈ (s.accounts.val[i]'hi.1).ways.val, x.key = wit) ∧
      ((s.accounts.val[i]'hi.1).vouched.val ≠ [] → wit ∈ (s.accounts.val[i]'hi.1).vouched.val) ∧
      ∀ (h : i < l'.length), (l'[i]).root = k ∧ st.«by» ∈ (l'[i]).removed.val ∧
        (l'[i]).pending.val = [] ∧ ∀ x ∈ (l'[i]).ways.val, x.key ∈ (l'[i]).vouched.val := by
  unfold StepOK at hok
  rw [hc] at hok
  obtain ⟨_, j, hj, _, hby, _, hwit, hvw, hfree, _⟩ := hok
  have := firstReg_unique hj hi; subst this
  obtain ⟨hal, w', hl', _, hroot, _, _, hpend, h0, h1⟩ := hm
  refine ⟨hby, ?_, hwit, hvw, fun h => ?_⟩
  · intro he
    apply hfree.1
    exact ⟨_, List.getElem_mem hi.1, Or.inr (Or.inl (Or.inl (by rw [he]; exact hby)))⟩
  · have hw : l'[j] = w' := by subst hl'; simp
    rw [hw]
    refine ⟨hroot, ?_, hpend, ?_⟩
    · by_cases hv : (s.accounts.val[j]'hi.1).vouched.val = []
      · rw [(h0 hv).2.2, ← hby]; simp
      · rw [(h1 hv).2.2, ← hby]; simp
    · intro x hx
      by_cases hv : (s.accounts.val[j]'hi.1).vouched.val = []
      · obtain ⟨hws, hvs, -⟩ := h0 hv
        rw [hvs]; rw [hws] at hx; exact List.mem_map_of_mem hx
      · obtain ⟨hws, hvs, -⟩ := h1 hv
        rw [hws] at hx; rw [hvs]; unfold KeptWays at hx; simpa using (List.mem_filter.mp hx).2

/-- `apply`: `Ok` exactly when `check` allows; a refused step changes nothing. -/
theorem signin.apply_spec (s : signin.SignIn) (n : log.Names) (st : signin.Step) (hcap : WaysCaps s)
    (he : ∃ s', signin.effect s st = ok s') :
    signin.apply s n st ⦃ p => (p.1 = .Ok () ↔ StepOK s n st) ∧ (p.1 ≠ .Ok () → p.2 = s) ⦄ := by
  unfold signin.apply
  step with signin.check_spec s n st hcap as ⟨ r, hr ⟩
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
