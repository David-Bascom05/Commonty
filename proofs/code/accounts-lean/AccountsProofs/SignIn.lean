import AccountsProofs.Hold
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

/-!
`signin.rs`, ways in (the model is `proofs/model/Accounts/SignIn.lean`).

* `signin.speaker_ok_spec`: the model's `SpeakerOk`: a registered account's root or listed
  ways, else the account's own key.
* `signin.check_spec`: per change, exactly the model's rules (`RegisterOK`, `AddOK`, `RemoveOK`).
* `signin.check_remove_ok` (g): a revoke of a listed way by the root or another listed way with
  a fresh sequence number is never refused, whatever the account's size.
* `signin.check_adds_proven` (h): a step that adds a key passes only if the key co-signed it
  and no account uses it and the names log does not name it.
* `signin.check_entry_speaker`: a names-log entry passes only when its signer speaks for it.
* `signin.remove_way_spec`: a revoke takes the way off the list and keeps it as removed.
* `signin.apply_spec`: `Ok` exactly when `check` allows; a refused step changes nothing.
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

/-- The model's `SpeakerOk`. -/
def SpeakerOk (s : signin.SignIn) (a k : Key) : Prop :=
  (∃ (i : ℕ) (h : FirstReg s.accounts.val a i), Speaks (s.accounts.val[i]'h.1) k) ∨
    ((∀ w ∈ s.accounts.val, w.account ≠ a) ∧ a = k)

@[step]
theorem signin.speaker_ok_spec (s : signin.SignIn) (a k : Key) :
    signin.speaker_ok s a k ⦃ b => b = true ↔ SpeakerOk s a k ⦄ := by
  unfold signin.speaker_ok SpeakerOk
  step as ⟨ o, ho ⟩
  rcases o with _ | x
  · step as ⟨ b, hb ⟩
    rw [hb]
    constructor
    · exact fun h => Or.inr ⟨ho, h⟩
    · rintro (⟨i, ⟨hi, hia, -⟩, -⟩ | ⟨-, h⟩)
      · exact absurd hia (ho _ (List.getElem_mem hi))
      · exact h
  · step as ⟨ w, hw ⟩
    step as ⟨ b, hb ⟩
    rw [hb, hw]
    constructor
    · exact fun h => Or.inl ⟨x.val, ho, h⟩
    · rintro (⟨i, hi, h⟩ | ⟨hn, -⟩)
      · have := firstReg_unique hi ho; subst this; exact h
      · obtain ⟨hx, hxa, -⟩ := ho
        exact absurd hxa (hn _ (List.getElem_mem hx))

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
    signin.check_entry s n e k ⦃ r => r = .Ok () → SpeakerOk s e.signer k ⦄ := by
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
  (∃ a ∈ n.accounts.val, a.key = st.account) ∧ (∀ x ∈ s.accounts.val, x.account ≠ st.account) ∧
    st.«by» = st.account ∧ w.kind.val ≤ 3 ∧ st.proven = true ∧ root ≠ w.key ∧ FreeWay s n w.key ∧
    (root = st.account ∨ FreeWay s n root)

@[step]
theorem signin.check_register_spec (s : signin.SignIn) (n : log.Names) (st : signin.Step)
    (root : Key) (w : signin.Way) :
    signin.check_register s n st root w ⦃ r => r = .Ok () ↔ RegisterOK s n st root w ⦄ := by
  unfold signin.check_register RegisterOK signin.kind_ok
  step as ⟨ o, ho ⟩
  rcases o with _ | x
  · simp only [Vec.deref_val] at ho
    dsimp only; simp only [bind_ok, ↓reduceIte, WP.spec_ok, reduceCtorEq, false_iff, not_and]
    rintro ⟨a, ha, hak⟩; exact absurd hak (ho a ha)
  · obtain ⟨hx, hxk, -⟩ := ho
    simp only [Vec.deref_val] at hx hxk
    have hacc : ∃ a ∈ n.accounts.val, a.key = st.account := ⟨_, List.getElem_mem hx, hxk⟩
    dsimp only; try simp only [bind_ok, bind_tc_ok, ↓reduceIte, Bool.false_eq_true]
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

/-- `check_remove`: speaks, listed, not itself. Nothing about room. -/
@[step]
theorem signin.check_remove_spec (s : signin.SignIn) (a : Usize) (k by_ : Key)
    (ha : a.val < s.accounts.length) :
    signin.check_remove s a k by_ ⦃ r => r = .Ok () ↔
      Speaks (s.accounts.val[a.val]'(by scalar_tac)) by_ ∧
        (∃ x ∈ (s.accounts.val[a.val]'(by scalar_tac)).ways.val, x.key = k) ∧ k ≠ by_ ⦄ := by
  unfold signin.check_remove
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
        exact fun _ _ => hd.1 ‹_›
      · rw [WP.spec_ok]; simp only [true_iff]
        exact ⟨hb.1 ‹_›, hc.1 ‹_›, fun h => ‹¬ d = true› (hd.2 h)⟩
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
      exact fun _ h => absurd (hc.2 h) ‹_›
  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
    exact fun h => absurd (hb.2 h) ‹_›

/-- `check`: per change, exactly the model's rules. -/
def StepOK (s : signin.SignIn) (n : log.Names) (st : signin.Step) : Prop :=
  match st.change with
  | .Register root w => RegisterOK s n st root w
  | .Add x => ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      (s.accounts.val[i]'h.1).last.val < st.seq.val ∧
      AddRules s n (s.accounts.val[i]'h.1) x st.«by» st.proven
  | .Remove k => ∃ (i : ℕ) (h : FirstReg s.accounts.val st.account i),
      (s.accounts.val[i]'h.1).last.val < st.seq.val ∧
      Speaks (s.accounts.val[i]'h.1) st.«by» ∧
      (∃ x ∈ (s.accounts.val[i]'h.1).ways.val, x.key = k) ∧ k ≠ st.«by»

@[step]
theorem signin.check_spec (s : signin.SignIn) (n : log.Names) (st : signin.Step) (hcap : WaysCaps s) :
    signin.check s n st ⦃ r => r = .Ok () ↔ StepOK s n st ⦄ := by
  unfold signin.check StepOK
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
      · step with signin.check_remove_spec s i k st.«by» ho.1 as ⟨ r, hr ⟩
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
number, is never refused: nothing about the account's size can stop it. -/
theorem signin.check_remove_ok (s : signin.SignIn) (n : log.Names) (st : signin.Step) (k : Key)
    (hc : st.change = .Remove k) (i : ℕ) (hi : FirstReg s.accounts.val st.account i)
    (hseq : (s.accounts.val[i]'hi.1).last.val < st.seq.val)
    (hb : Speaks (s.accounts.val[i]'hi.1) st.«by»)
    (hk : ∃ x ∈ (s.accounts.val[i]'hi.1).ways.val, x.key = k) (hkb : k ≠ st.«by»)
    (hcap : WaysCaps s) :
    signin.check s n st = ok (.Ok ()) := by
  obtain ⟨r, hr, hp⟩ := spec_exists (signin.check_spec s n st hcap)
  rw [hr]
  congr 1
  exact hp.2 (by unfold StepOK; rw [hc]; exact ⟨i, hi, hseq, hb, hk, hkb⟩)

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
  have hok := hs.1 rfl
  unfold StepOK at hok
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
    (∀ w, st.change = .Add w → SpeakerOk s st.account st.«by») ∧
    (∀ k, st.change = .Remove k → SpeakerOk s st.account st.«by») := by
  have hs := signin.check_spec s n st hcap
  rw [h, WP.spec_ok] at hs
  have hok := hs.1 rfl
  unfold StepOK at hok
  refine ⟨fun root w hc => ?_, fun w hc => ?_, fun k hc => ?_⟩
  · rw [hc] at hok; exact hok.2.2.1
  · rw [hc] at hok; obtain ⟨i, hi, -, hb, -⟩ := hok; exact Or.inl ⟨i, hi, hb⟩
  · rw [hc] at hok; obtain ⟨i, hi, -, hb, -⟩ := hok; exact Or.inl ⟨i, hi, hb⟩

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

end AccountsCore
