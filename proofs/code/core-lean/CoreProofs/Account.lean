import CoreProofs.Hash
open Aeneas Aeneas.Std Result

/-! storage/core/src/account.rs: who may sign an owner's account, its chain, revoke's
re-encryption order and which chain a box takes. -/

namespace StorageCore

@[step]
theorem account.same_hash_spec (a b : Hash) :
    account.same_hash a b ⦃ r => r = true ↔ a = b ⦄ := by
  unfold account.same_hash
  step as ⟨ o, h1, h2, h3 ⟩
  cases o <;> simp_all

@[step]
theorem account.contains_key_loop_spec (keys : Slice Hash) (k : Hash) (i : Usize)
    (hi : i.val ≤ keys.length) :
    account.contains_key_loop keys k i ⦃ r => r = true ↔ k ∈ keys.val.drop i.val ⦄ := by
  unfold account.contains_key_loop
  simp only []
  split
  · step as ⟨ y, hy ⟩
    have hd : keys.val.drop i.val = y :: keys.val.drop (i.val + 1) := by
      rw [hy]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ b, hb ⟩
    split
    · rename_i hyk; rw [hd]; simp_all
    · step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi2]
      simp_all [eq_comm]
  · have : keys.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by keys.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- `contains_key` is membership. -/
@[step]
theorem account.contains_key_spec (keys : Slice Hash) (k : Hash) :
    account.contains_key keys k ⦃ r => r = true ↔ k ∈ keys.val ⦄ := by
  unfold account.contains_key
  step*
  simp_all

@[step]
theorem account.subset_loop_spec (a b : Slice Hash) (i : Usize) (hi : i.val ≤ a.length) :
    account.subset_loop a b i ⦃ r => r = true ↔ ∀ x ∈ a.val.drop i.val, x ∈ b.val ⦄ := by
  unfold account.subset_loop
  simp only []
  split
  · have hil : i.val < a.val.length := by scalar_tac
    have hd : a.val.drop i.val = a.val[i.val] :: a.val.drop (i.val + 1) :=
      List.drop_eq_getElem_cons hil
    step as ⟨ y, hy ⟩
    step as ⟨ c, hc ⟩
    split
    · rename_i hct
      have hin : a.val[i.val] ∈ b.val := by rw [← hy]; exact hc.mp hct
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi2, List.forall_mem_cons]
      exact ⟨fun h => ⟨hin, h⟩, fun h => h.2⟩
    · rename_i hct
      have hout : a.val[i.val] ∉ b.val := by
        rw [← hy]; intro hm; exact hct (hc.mpr hm)
      rw [hd, List.forall_mem_cons]
      simp [hout]
  · have : a.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by a.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- `subset`: every key of `a` is in `b`. -/
@[step]
theorem account.subset_spec (a b : Slice Hash) :
    account.subset a b ⦃ r => r = true ↔ ∀ x ∈ a.val, x ∈ b.val ⦄ := by
  unfold account.subset
  step*
  simp_all

/-- `may_sign`: the root, or a device of the account. -/
@[step]
theorem account.may_sign_spec (root : Hash) (devices : Slice Hash) (signer : Hash) :
    account.may_sign root devices signer ⦃ r => r = true ↔ signer = root ∨ signer ∈ devices.val ⦄ := by
  unfold account.may_sign
  step as ⟨ b, hb ⟩
  split
  · simp_all
  · step as ⟨ c, hc ⟩
    simp_all

/-- `step_ok`: the generation moves on (by one for a device, by any amount for the root), or
stays when no device left. -/
@[step]
theorem account.step_ok_spec (pg : U64) (prev : Slice Hash) (ng : U64) (next : Slice Hash)
    (byRoot sealedPrev : Bool) :
    account.step_ok pg prev ng next byRoot sealedPrev ⦃ r =>
      r = true ↔ (byRoot = true ∧ pg.val < ng.val) ∨ (byRoot = false ∧ ng.val = pg.val + 1) ∨
        (ng = pg ∧ (∀ x ∈ prev.val, x ∈ next.val) ∧ sealedPrev = false) ⦄ := by
  unfold account.step_ok
  have hmx : (core.num.U64.MAX).val = U64.max := by
    simp [core.num.U64.MAX]; simp [U64.rMax, U64.max, U64.numBits]
  have hng : ng.val ≤ U64.max := by scalar_tac
  have hpgm : pg.val ≤ U64.max := by scalar_tac
  cases byRoot with
  | true =>
    simp only [ite_true, bind_ok]
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      split
      · rename_i hgp
        rw [WP.spec_ok]; subst hgp; have hsub := hb.mp hbt; cases sealedPrev <;> simp_all
      · rename_i hgp
        rw [WP.spec_ok]
        simp only [decide_eq_true_eq, true_and, Bool.true_eq_false, false_and, false_or]
        constructor
        · intro h; left; scalar_tac
        · rintro (h | ⟨h, _, _⟩)
          · scalar_tac
          · exact absurd h hgp
    · rename_i hbt
      rw [WP.spec_ok]
      simp only [decide_eq_true_eq, true_and, Bool.true_eq_false, false_and, false_or]
      constructor
      · intro h; left; scalar_tac
      · rintro (h | ⟨_, h, _⟩)
        · scalar_tac
        · exact absurd (hb.mpr h) hbt
  | false =>
    simp only [Bool.false_eq_true, ite_false]
    split
    · rename_i hlt
      step as ⟨ i, hi ⟩
      step as ⟨ b, hb ⟩
      split
      · rename_i hbt
        split
        · rename_i hgp
          rw [WP.spec_ok]; subst hgp; have hsub := hb.mp hbt; cases sealedPrev <;> simp_all
        · rename_i hgp
          rw [WP.spec_ok]
          simp only [decide_eq_true_eq, Bool.false_eq_true, false_and, true_and, false_or]
          constructor
          · intro h; left; rw [h]; exact hi
          · rintro (h | ⟨h, _, _⟩)
            · apply UScalar.eq_of_val_eq; omega
            · exact absurd h hgp
      · rename_i hbt
        rw [WP.spec_ok]
        simp only [decide_eq_true_eq, Bool.false_eq_true, false_and, true_and, false_or]
        constructor
        · intro h; left; rw [h]; exact hi
        · rintro (h | ⟨_, h, _⟩)
          · apply UScalar.eq_of_val_eq; omega
          · exact absurd (hb.mpr h) hbt
    · rename_i hlt
      have hpg : pg.val = U64.max := by
        have : ¬ pg.val < (core.num.U64.MAX).val := hlt
        omega
      step as ⟨ b, hb ⟩
      split
      · rename_i hbt
        split
        · rename_i hgp
          rw [WP.spec_ok]; subst hgp; have hsub := hb.mp hbt; cases sealedPrev <;> simp_all
        · rename_i hgp
          rw [WP.spec_ok]
          simp only [Bool.false_eq_true, false_and, true_and, false_or, false_iff, not_or, not_and]
          exact ⟨by omega, fun h => absurd h hgp⟩
      · rename_i hbt
        rw [WP.spec_ok]
        simp only [Bool.false_eq_true, false_and, true_and, false_or, false_iff, not_or, not_and]
        exact ⟨by omega, fun _ h _ => hbt (hb.mpr h)⟩

/-- Every key a link seals to is its recovery half or one of its devices' seal keys. -/
def SealsOk (l : account.Link) : Prop :=
  ∀ t ∈ l.sealed_to.val, t = l.recovery ∨ t ∈ l.device_seals.val

@[step]
theorem account.seals_ok_loop_spec (recovery : Hash) (ds st : Slice Hash) (i : Usize)
    (hi : i.val ≤ st.length) :
    account.seals_ok_loop recovery ds st i ⦃ r =>
      r = true ↔ ∀ t ∈ st.val.drop i.val, t = recovery ∨ t ∈ ds.val ⦄ := by
  unfold account.seals_ok_loop
  simp only []
  split
  · have hil : i.val < st.val.length := by scalar_tac
    have hd : st.val.drop i.val = st.val[i.val] :: st.val.drop (i.val + 1) :=
      List.drop_eq_getElem_cons hil
    step as ⟨ a, ha ⟩
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      have hx : st.val[i.val] = recovery := by rw [← ha]; exact hb.mp hbt
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi2, List.forall_mem_cons]
      exact ⟨fun h => ⟨Or.inl hx, h⟩, fun h => h.2⟩
    · rename_i hbt
      step as ⟨ c, hc ⟩
      split
      · rename_i hct
        have hx : st.val[i.val] ∈ ds.val := by rw [← ha]; exact hc.mp hct
        step as ⟨ i2, hi2 ⟩
        step as ⟨ r, hr ⟩
        rw [hr, hd, hi2, List.forall_mem_cons]
        exact ⟨fun h => ⟨Or.inr hx, h⟩, fun h => h.2⟩
      · rename_i hct
        have h1 : st.val[i.val] ≠ recovery := by rw [← ha]; exact fun h => hbt (hb.mpr h)
        have h2 : st.val[i.val] ∉ ds.val := by rw [← ha]; exact fun h => hct (hc.mpr h)
        rw [WP.spec_ok, hd, List.forall_mem_cons]
        simp only [Bool.false_eq_true, false_iff, not_and]
        intro h; rcases h with h | h
        · exact absurd h h1
        · exact absurd h h2
  · have : st.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by st.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

@[step]
theorem account.seals_ok_spec (recovery : Hash) (ds st : Slice Hash) :
    account.seals_ok recovery ds st ⦃ r => r = true ↔ ∀ t ∈ st.val, t = recovery ∨ t ∈ ds.val ⦄ := by
  unfold account.seals_ok
  step*
  simp_all

@[step]
theorem account.link_seals_ok_spec (l : account.Link) :
    account.link_seals_ok l ⦃ r => r = true ↔ SealsOk l ⦄ := by
  unfold account.link_seals_ok
  apply WP.spec_mono (account.seals_ok_spec l.recovery (alloc.vec.Vec.deref l.device_seals)
    (alloc.vec.Vec.deref l.sealed_to))
  intro r hr
  simpa [SealsOk, Vec.deref_val] using hr

/-- `k` is the first root, or a link before `upto` handed over to it. -/
def WasRoot (first : Hash) (L : List account.Link) (upto : ℕ) (k : Hash) : Prop :=
  k = first ∨ ∃ i, i < upto ∧ ∃ (h : i < L.length), (L[i]).hands_over = true ∧ (L[i]).new_root = k

theorem WasRoot.mono {first : Hash} {L : List account.Link} {a b : ℕ} {k : Hash} (hab : a ≤ b)
    (h : WasRoot first L a k) : WasRoot first L b k := by
  rcases h with h | ⟨i, hi, hl, h1, h2⟩
  · exact Or.inl h
  · exact Or.inr ⟨i, by omega, hl, h1, h2⟩

@[step]
theorem account.hands_to_spec (links : Slice account.Link) (i : Usize) (k : Hash)
    (hi : i.val < links.length) :
    account.hands_to links i k ⦃ r => r = true ↔
      ((links.val[i.val]'(by scalar_tac)).hands_over = true ∧
        (links.val[i.val]'(by scalar_tac)).new_root = k) ⦄ := by
  unfold account.hands_to
  step as ⟨ l, hl ⟩
  subst hl
  split
  · rename_i hh
    step as ⟨ b, hb ⟩
    rw [hb]; simp [hh]
  · rename_i hh
    simp [hh]

@[step]
theorem account.was_root_loop_spec (links : Slice account.Link) (upto : Usize) (k : Hash)
    (i : Usize) :
    account.was_root_loop links upto k i ⦃ r => r = true ↔
      ∃ j, i.val ≤ j ∧ j < upto.val ∧ ∃ (h : j < links.length),
        (links.val[j]).hands_over = true ∧ (links.val[j]).new_root = k ⦄ := by
  unfold account.was_root_loop
  simp only []
  split
  · rename_i hup
    split
    · rename_i hlen
      step as ⟨ b, hb ⟩
      split
      · rename_i hbt
        rw [WP.spec_ok]; simp only [true_iff]
        exact ⟨i.val, le_rfl, by scalar_tac, by scalar_tac, hb.mp hbt⟩
      · rename_i hbt
        step as ⟨ i2, hi2 ⟩
        step as ⟨ r, hr ⟩
        rw [hr]
        constructor
        · rintro ⟨j, hj1, hj2, hj3, hj4⟩; exact ⟨j, by scalar_tac, hj2, hj3, hj4⟩
        · rintro ⟨j, hj1, hj2, hj3, hj4⟩
          refine ⟨j, ?_, hj2, hj3, hj4⟩
          rcases Nat.eq_or_lt_of_le hj1 with he | hlt
          · subst he; exact absurd (hb.mpr hj4) hbt
          · scalar_tac
    · rename_i hlen
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists, not_and]
      intro j hj1 _ hj3; exfalso; scalar_tac
  · rename_i hup
    rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists, not_and]
    intro j hj1 hj2; exfalso; scalar_tac
termination_by upto.val - i.val
decreasing_by all_goals (simp_all; scalar_tac)

@[step]
theorem account.was_root_spec (first : Hash) (links : Slice account.Link) (upto : Usize)
    (k : Hash) :
    account.was_root first links upto k ⦃ r => r = true ↔ WasRoot first links.val upto.val k ⦄ := by
  unfold account.was_root
  step as ⟨ b, hb ⟩
  split
  · rename_i hbt
    rw [WP.spec_ok]; simp only [true_iff]; exact Or.inl (hb.mp hbt).symm
  · rename_i hbt
    step as ⟨ r, hr ⟩
    rw [hr]
    constructor
    · rintro ⟨j, _, hj2, hj3, hj4⟩; exact Or.inr ⟨j, hj2, hj3, hj4⟩
    · rintro (h | ⟨j, hj2, hj3, hj4⟩)
      · exact absurd (hb.mpr h.symm) hbt
      · exact ⟨j, by simp, hj2, hj3, hj4⟩

@[step]
theorem account.no_root_device_loop_spec (first : Hash) (links : Slice account.Link)
    (upto : Usize) (devices : Slice Hash) (i : Usize) (hi : i.val ≤ devices.length) :
    account.no_root_device_loop first links upto devices i ⦃ r =>
      r = true ↔ ∀ d ∈ devices.val.drop i.val, ¬ WasRoot first links.val upto.val d ⦄ := by
  unfold account.no_root_device_loop
  simp only []
  split
  · have hil : i.val < devices.val.length := by scalar_tac
    have hd : devices.val.drop i.val = devices.val[i.val] :: devices.val.drop (i.val + 1) :=
      List.drop_eq_getElem_cons hil
    step as ⟨ a, ha ⟩
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      have hw : WasRoot first links.val upto.val devices.val[i.val] := by rw [← ha]; exact hb.mp hbt
      rw [WP.spec_ok, hd, List.forall_mem_cons]
      simp only [Bool.false_eq_true, false_iff, not_and]
      intro h; exact absurd hw h
    · rename_i hbt
      have hw : ¬ WasRoot first links.val upto.val devices.val[i.val] := by
        rw [← ha]; exact fun h => hbt (hb.mpr h)
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi2, List.forall_mem_cons]
      exact ⟨fun h => ⟨hw, h⟩, fun h => h.2⟩
  · have : devices.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by devices.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

@[step]
theorem account.no_root_device_spec (first : Hash) (links : Slice account.Link)
    (upto : Usize) (devices : Slice Hash) :
    account.no_root_device first links upto devices ⦃ r =>
      r = true ↔ ∀ d ∈ devices.val, ¬ WasRoot first links.val upto.val d ⦄ := by
  unfold account.no_root_device
  step*
  simp_all

/-- The root in force after link `l`. -/
def nextRootL (r : Hash) (l : account.Link) : Hash := if l.hands_over then l.new_root else r

/-- The root in force after the links before `upto`. -/
def RootAt (first : Hash) (L : List account.Link) (upto : ℕ) : Hash :=
  (L.take upto).foldl nextRootL first

theorem RootAt_succ (first : Hash) (L : List account.Link) (j : ℕ) (hj : j < L.length) :
    RootAt first L (j + 1) = nextRootL (RootAt first L j) (L[j]) := by
  unfold RootAt
  have e : L.take (j + 1) = L.take j ++ [L[j]] := by
    rw [List.take_add_one, List.getElem?_eq_getElem hj]; rfl
  rw [e, List.foldl_append]; rfl

theorem RootAt_zero (first : Hash) (L : List account.Link) : RootAt first L 0 = first := by
  simp [RootAt]

@[step]
theorem account.root_at_loop_spec (links : Slice account.Link) (upto : Usize) (root : Hash)
    (i : Usize) :
    account.root_at_loop links upto root i ⦃ r =>
      r = ((links.val.take upto.val).drop i.val).foldl nextRootL root ⦄ := by
  unfold account.root_at_loop
  simp only []
  split
  · rename_i hup
    split
    · rename_i hlen
      step as ⟨ l, hl ⟩
      have hd : (links.val.take upto.val).drop i.val =
          l :: (links.val.take upto.val).drop (i.val + 1) := by
        rw [List.drop_eq_getElem_cons (by simp; scalar_tac), List.getElem_take, hl]
      split
      · rename_i hh
        step as ⟨ i2, hi2 ⟩
        step as ⟨ r, hr ⟩
        rw [hr, hd, hi2]; simp [nextRootL, hh]
      · rename_i hh
        step as ⟨ i2, hi2 ⟩
        step as ⟨ r, hr ⟩
        rw [hr, hd, hi2]; simp [nextRootL, hh]
    · rename_i hlen
      have : (links.val.take upto.val).drop i.val = [] := by simp; scalar_tac
      simp [this]
  · rename_i hup
    have : (links.val.take upto.val).drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by upto.val - i.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- `root_at`: the root in force for link `upto`. -/
@[step]
theorem account.root_at_spec (first : Hash) (links : Slice account.Link) (upto : Usize) :
    account.root_at first links upto ⦃ r => r = RootAt first links.val upto.val ⦄ := by
  unfold account.root_at
  step*
  simp_all [RootAt]

@[step]
theorem account.pinned_loop_spec (links : Slice account.Link) (n : Usize) (i : Usize)
    (hi : i.val ≤ links.length) (hn : n.val ≤ i.val)
    (hinv : ∀ j (hj : j < i.val), (links.val[j]'(by scalar_tac)).hands_over = true → j + 1 ≤ n.val) :
    account.pinned_loop links n i ⦃ p => p.val ≤ links.length ∧
      ∀ j (hj : j < links.length), (links.val[j]).hands_over = true → j + 1 ≤ p.val ⦄ := by
  unfold account.pinned_loop
  simp only []
  split
  · step as ⟨ l, hl ⟩
    split
    · rename_i hh
      step as ⟨ n1, hn1 ⟩
      step as ⟨ i2, hi2 ⟩
      have hinv' : ∀ j (hj : j < i2.val), (links.val[j]'(by scalar_tac)).hands_over = true →
          j + 1 ≤ n1.val := by
        intro j hj h
        by_cases hji : j = i.val
        · scalar_tac
        · have := hinv j (by scalar_tac) h; scalar_tac
      step as ⟨ p, hp ⟩
      all_goals try scalar_tac
      all_goals try exact hp
      all_goals try exact hinv'
    · rename_i hh
      step as ⟨ i2, hi2 ⟩
      have hinv' : ∀ j (hj : j < i2.val), (links.val[j]'(by scalar_tac)).hands_over = true →
          j + 1 ≤ n.val := by
        intro j hj h
        by_cases hji : j = i.val
        · subst hji; rw [← hl] at h; exact absurd h hh
        · exact hinv j (by scalar_tac) h
      step as ⟨ p, hp ⟩
      all_goals try scalar_tac
      all_goals try exact hp
      all_goals try exact hinv'
  · rename_i hlen
    rw [WP.spec_ok]
    refine ⟨by scalar_tac, fun j hj h => hinv j (by scalar_tac) h⟩
termination_by links.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- `pinned`: past every hand-over. -/
@[step]
theorem account.pinned_spec (links : Slice account.Link) :
    account.pinned links ⦃ p => p.val ≤ links.length ∧
      ∀ j (hj : j < links.length), (links.val[j]).hands_over = true → j + 1 ≤ p.val ⦄ := by
  unfold account.pinned
  step as ⟨ p, hp, hq ⟩
  all_goals try (intro j hj; simp at hj)
  all_goals try exact ⟨hp, fun j hj h => hq j hj h⟩

@[simp]
theorem empty_slice_val : ((Std.Array.empty (Std.Array U8 32#usize)).to_slice).val = [] := by rfl

@[simp]
theorem empty_array_val : (Std.Array.empty (Std.Array U8 32#usize)).val = [] := by rfl

/-- `vouched_step`: the devices kept from `kept`, or new (not in `prev`) when a vouched device
signed. -/
def VStep (kept prev devs : List Hash) (byDev : Bool) : List Hash :=
  devs.filter (fun d => decide (d ∈ kept) || (byDev && !decide (d ∈ prev)))

theorem VStep_self (v : List Hash) : VStep v [] v false = v := by
  unfold VStep
  rw [List.filter_eq_self]
  intro a ha; simp [ha]

@[step]
theorem account.vouched_step_loop_spec (kept prev devs : Slice Hash) (byDev : Bool)
    (out : alloc.vec.Vec Hash) (j : Usize) (hj : j.val ≤ devs.length) (hout : out.length ≤ j.val) :
    account.vouched_step_loop kept prev devs byDev out j ⦃ r =>
      r.val = out.val ++ VStep kept.val prev.val (devs.val.drop j.val) byDev ⦄ := by
  unfold account.vouched_step_loop
  simp only []
  split
  · have hjl : j.val < devs.val.length := by scalar_tac
    have hd : devs.val.drop j.val = devs.val[j.val] :: devs.val.drop (j.val + 1) :=
      List.drop_eq_getElem_cons hjl
    step as ⟨ a, ha ⟩
    have hcap : out.length < Usize.max := by scalar_tac
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      step with alloc.vec.Vec.push_spec _ _ hcap as ⟨ o1, ho1 ⟩
      step as ⟨ j1, hj1 ⟩
      step as ⟨ r, hr ⟩
      all_goals try (simp [alloc.vec.Vec.length, ho1]; scalar_tac)
      rw [hr, ho1, hd, hj1]; simp [VStep, ← ha, hb.mp hbt]
    · rename_i hbt
      have hnk : a ∉ kept.val := fun h => hbt (hb.mpr h)
      split
      · rename_i hby
        step as ⟨ b1, hb1 ⟩
        split
        · rename_i hb1t
          step as ⟨ j1, hj1 ⟩
          step as ⟨ r, hr ⟩
          all_goals try scalar_tac
          rw [hr, hd, hj1]; simp [VStep, ← ha, hnk, hby, hb1.mp hb1t]
        · rename_i hb1t
          have hnp : a ∉ prev.val := fun h => hb1t (hb1.mpr h)
          step with alloc.vec.Vec.push_spec _ _ hcap as ⟨ o1, ho1 ⟩
          step as ⟨ j1, hj1 ⟩
          step as ⟨ r, hr ⟩
          all_goals try (simp [alloc.vec.Vec.length, ho1]; scalar_tac)
          rw [hr, ho1, hd, hj1]; simp [VStep, ← ha, hnk, hby, hnp]
      · rename_i hby
        step as ⟨ j1, hj1 ⟩
        step as ⟨ r, hr ⟩
        all_goals try scalar_tac
        rw [hr, hd, hj1]; simp [VStep, ← ha, hnk, hby]
  · have : devs.val.drop j.val = [] := by simp; scalar_tac
    simp [VStep, this]
termination_by devs.length - j.val
decreasing_by all_goals (simp_all; scalar_tac)

@[step]
theorem account.vouched_step_spec (kept prev devs : Slice Hash) (byDev : Bool) :
    account.vouched_step kept prev devs byDev ⦃ r => r.val = VStep kept.val prev.val devs.val byDev ⦄ := by
  unfold account.vouched_step
  step as ⟨ r, hr ⟩
  all_goals try simp
  simpa using hr

def rootAfter (r : Hash) (l : account.Link) : Hash := if l.hands_over then l.new_root else r

@[step]
theorem account.root_after_spec (r : Hash) (l : account.Link) :
    account.root_after r l ⦃ x => x = rootAfter r l ⦄ := by
  unfold account.root_after rootAfter; split <;> simp_all

def byVouched (v : List Hash) (root signer : Hash) : Bool := decide (signer ≠ root) && decide (signer ∈ v)

@[step]
theorem account.by_vouched_spec (v : Slice Hash) (root signer : Hash) :
    account.by_vouched v root signer ⦃ b => b = byVouched v.val root signer ⦄ := by
  unfold account.by_vouched byVouched
  step as ⟨ b, hb ⟩
  split
  · rename_i h; simp [hb.mp h]
  · rename_i h
    step as ⟨ c, hc ⟩
    have : signer ≠ root := fun e => h (hb.mpr e)
    cases c <;> simp_all

/-- `vouched_after`: the vouched devices after link `l`; on the recovery path (a hand-over with
none vouched) its witness alone. -/
def VAfter (v : List Hash) (root : Hash) (prev l : account.Link) : List Hash :=
  if l.hands_over = true ∧ v = [] then VStep [l.witness] [] l.devices.val false
  else VStep v prev.devices.val l.devices.val (byVouched v root l.signer)

@[step]
theorem account.vouched_after_spec (v : Slice Hash) (root : Hash) (prev l : account.Link) :
    account.vouched_after v root prev l ⦃ r => r.val = VAfter v.val root prev l ⦄ := by
  unfold account.vouched_after VAfter
  split
  · rename_i hh
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      have : v.val = [] := by simpa using hb.mp hbt
      step as ⟨ w, hw ⟩
      step as ⟨ s1, hs1 ⟩
      step as ⟨ r, hr ⟩
      rw [hr]; simp [hh, this, Vec.deref_val, hs1, hw]
    · rename_i hbt
      have : ¬ v.val = [] := fun e => hbt (hb.mpr (by simpa using e))
      step as ⟨ bd, hbd ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hbd]; simp [hh, this, Vec.deref_val]
  · rename_i hh
    step as ⟨ bd, hbd ⟩
    step as ⟨ r, hr ⟩
    rw [hr, hbd]; simp [hh, Vec.deref_val]

/-- `vouched`'s loop: link by link from `i`. -/
def VLoop (L : List account.Link) (upto : ℕ) (v : List Hash) (root : Hash) (i : ℕ) : List Hash :=
  if h : 1 ≤ i ∧ i < upto ∧ i < L.length then
    VLoop L upto (VAfter v root (L[i - 1]'(by omega)) (L[i]'h.2.2)) (rootAfter root (L[i]'h.2.2)) (i + 1)
  else v
termination_by L.length - i

/-- The vouched devices after the links before `upto` (`account.vouched`). -/
def Vouched (first : Hash) (L : List account.Link) (upto : ℕ) : List Hash :=
  if h : upto = 0 ∨ L = [] then []
  else VLoop L upto (VStep (L[0]'(by cases L <;> simp_all)).devices.val [] (L[0]'(by cases L <;> simp_all)).devices.val false) first 1

@[step]
theorem account.vouched_loop_spec (links : Slice account.Link) (upto : Usize)
    (v : alloc.vec.Vec Hash) (root : Hash) (i : Usize) (h1 : 1 ≤ i.val) :
    account.vouched_loop links upto v root i ⦃ r => r.val = VLoop links.val upto.val v.val root i.val ⦄ := by
  unfold account.vouched_loop
  simp only []
  split
  · rename_i hup
    split
    · rename_i hlen
      step as ⟨ i2, hi2 ⟩
      step as ⟨ l, hl ⟩
      step as ⟨ l1, hl1 ⟩
      step as ⟨ v1, hv1 ⟩
      step as ⟨ r1, hr1 ⟩
      step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      all_goals try scalar_tac
      rw [hr, hi3, hr1, hv1]
      conv_rhs => rw [VLoop]
      have hc : 1 ≤ i.val ∧ i.val < upto.val ∧ i.val < links.val.length := ⟨h1, by scalar_tac, by scalar_tac⟩
      rw [dif_pos hc]
      have e1 : l = links.val[i.val - 1]'(by omega) := by subst hl; simp only [hi2]
      subst e1; subst hl1; simp [Vec.deref_val]
    · rename_i hlen
      rw [WP.spec_ok]; rw [VLoop, dif_neg (by scalar_tac)]
  · rename_i hup
    rw [WP.spec_ok]; rw [VLoop, dif_neg (by scalar_tac)]
termination_by links.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

@[step]
theorem account.vouched_spec (first : Hash) (links : Slice account.Link) (upto : Usize) :
    account.vouched first links upto ⦃ r => r.val = Vouched first links.val upto.val ⦄ := by
  unfold account.vouched Vouched
  split
  · rename_i h; rw [WP.spec_ok]; simp_all
  · rename_i h
    step as ⟨ e, he ⟩
    split
    · rename_i het
      rw [WP.spec_ok]; simp_all
    · rename_i het
      have hne : links.val ≠ [] := fun x => het (he.mpr (by simp [x]))
      step as ⟨ l, hl ⟩
      step as ⟨ s1, hs1 ⟩
      step as ⟨ v, hv ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hv, dif_neg (by simp_all)]
      subst hl; simp [Vec.deref_val, hs1]

/-- `witness_ok`: a vouched device of the link before; any of its devices when none is. -/
def WitnessOk (first : Hash) (L : List account.Link) (i : ℕ) (hi : i < L.length) (h1 : 1 ≤ i) : Prop :=
  if Vouched first L i = [] then (L[i]).witness ∈ (L[i - 1]'(by omega)).devices.val
  else (L[i]).witness ∈ Vouched first L i

@[step]
theorem account.witness_ok_spec (first : Hash) (links : Slice account.Link) (i : Usize)
    (h1 : 1 ≤ i.val) (hi : i.val < links.length) :
    account.witness_ok first links i ⦃ r => r = true ↔ WitnessOk first links.val i.val (by scalar_tac) h1 ⦄ := by
  unfold account.witness_ok WitnessOk
  step as ⟨ v, hv ⟩
  step as ⟨ b, hb ⟩
  split
  · rename_i hbt
    have hv0 : Vouched first links.val i.val = [] := by rw [← hv]; simpa using hb.mp hbt
    rw [if_pos hv0]
    step as ⟨ i1, hi1 ⟩
    step as ⟨ l, hl ⟩
    step as ⟨ l1, hl1 ⟩
    step as ⟨ c, hc ⟩
    rw [hc]
    have e1 : l = links.val[i.val - 1]'(by scalar_tac) := by subst hl; simp only [hi1]
    rw [e1, hl1]; simp [Vec.deref_val]
  · rename_i hbt
    have hv0 : Vouched first links.val i.val ≠ [] := by
      rw [← hv]; intro e; exact hbt (hb.mpr (by simpa using e))
    rw [if_neg hv0]
    step as ⟨ l, hl ⟩
    step as ⟨ c, hc ⟩
    rw [hc]; subst hl; simp [Vec.deref_val, hv]

/-- A hand-over by a device instead of the root (`device_hands_over`): signed and witnessed by
the same key, vouched for at the link before. -/
def DeviceHandsOver (first : Hash) (L : List account.Link) (i : ℕ) (hi : i < L.length) : Prop :=
  (L[i]).signer = (L[i]).witness ∧ (L[i]).signer ∈ Vouched first L i

@[step]
theorem account.device_hands_over_spec (first : Hash) (links : Slice account.Link) (i : Usize)
    (hi : i.val < links.length) :
    account.device_hands_over first links i ⦃ r => r = true ↔
      DeviceHandsOver first links.val i.val (by scalar_tac) ⦄ := by
  unfold account.device_hands_over DeviceHandsOver
  step as ⟨ next, hnext ⟩
  step as ⟨ v, hv ⟩
  step as ⟨ b, hb ⟩
  have en : links.val[i.val]'(by scalar_tac) = next := hnext.symm
  rw [en]
  split
  · rename_i hbt
    step as ⟨ c, hc ⟩
    rw [hc]
    simp [Vec.deref_val, hv, hb.mp hbt]
  · rename_i hbt
    rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
    intro h; exact absurd (hb.mpr h) hbt

@[step]
theorem account.root_or_device_spec (first : Hash) (links : Slice account.Link) (i : Usize)
    (byRoot : Bool) (hi : i.val < links.length) :
    account.root_or_device first links i byRoot ⦃ r => r = true ↔
      (byRoot = true ∨ DeviceHandsOver first links.val i.val (by scalar_tac)) ⦄ := by
  unfold account.root_or_device
  split
  · rename_i hb; rw [WP.spec_ok]; simp [hb]
  · rename_i hb
    step as ⟨ d, hd ⟩
    rw [hd]; simp [hb]

/-- `k` is a device of a link before `upto` (`was_device`). -/
def WasDevice (L : List account.Link) (upto : ℕ) (k : Hash) : Prop :=
  ∃ j, j < upto ∧ ∃ (h : j < L.length), k ∈ (L[j]).devices.val

@[step]
theorem account.was_device_loop_spec (links : Slice account.Link) (upto : Usize) (k : Hash)
    (i : Usize) :
    account.was_device_loop links upto k i ⦃ r => r = true ↔
      ∃ j, i.val ≤ j ∧ j < upto.val ∧ ∃ (h : j < links.length), k ∈ (links.val[j]).devices.val ⦄ := by
  unfold account.was_device_loop
  simp only []
  split
  · rename_i hup
    split
    · rename_i hlen
      step as ⟨ l, hl ⟩
      step as ⟨ b, hb ⟩
      simp only [Vec.deref_val] at hb
      split
      · rename_i hbt
        rw [WP.spec_ok]; simp only [true_iff]
        exact ⟨i.val, le_rfl, by scalar_tac, by scalar_tac, by rw [← hl]; exact hb.mp hbt⟩
      · rename_i hbt
        step as ⟨ i2, hi2 ⟩
        step as ⟨ r, hr ⟩
        rw [hr]
        constructor
        · rintro ⟨j, hj1, hj2, hj3, hj4⟩; exact ⟨j, by scalar_tac, hj2, hj3, hj4⟩
        · rintro ⟨j, hj1, hj2, hj3, hj4⟩
          refine ⟨j, ?_, hj2, hj3, hj4⟩
          rcases Nat.eq_or_lt_of_le hj1 with he | hlt
          · subst he; exact absurd (hb.mpr (by rw [hl]; exact hj4)) hbt
          · scalar_tac
    · rename_i hlen
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists, not_and]
      intro j hj1 _ hj3; exfalso; scalar_tac
  · rename_i hup
    rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists, not_and]
    intro j hj1 hj2; exfalso; scalar_tac
termination_by upto.val - i.val
decreasing_by all_goals (simp_all; scalar_tac)

@[step]
theorem account.was_device_spec (links : Slice account.Link) (upto : Usize) (k : Hash) :
    account.was_device links upto k ⦃ r => r = true ↔ WasDevice links.val upto.val k ⦄ := by
  unfold account.was_device WasDevice
  step as ⟨ r, hr ⟩
  rw [hr]
  constructor
  · rintro ⟨j, _, hj2, hj3, hj4⟩; exact ⟨j, hj2, hj3, hj4⟩
  · rintro ⟨j, hj2, hj3, hj4⟩; exact ⟨j, by simp, hj2, hj3, hj4⟩

/-- A hand-over at link `i`: by the root in force or a vouched device (`DeviceHandsOver`),
moving the generation and sealing the one before, to a key never a root before nor a device of
the link before. -/
def HandOverOk (first : Hash) (L : List account.Link) (i : ℕ) (hi : i < L.length) (h1 : 1 ≤ i)
    (byRoot : Prop) : Prop :=
  (byRoot ∨ DeviceHandsOver first L i hi) ∧
    (L[i - 1]'(by omega)).gen.val < (L[i]).gen.val ∧ (L[i]).sealed_prev = true ∧
    WitnessOk first L i hi h1 ∧
    ¬ WasRoot first L i (L[i]).new_root ∧ ¬ WasDevice L i (L[i]).new_root

/-- The recovery half stays but at a hand-over. -/
def RecOk (first : Hash) (L : List account.Link) (i : ℕ) (hi : i < L.length) (h1 : 1 ≤ i)
    (byRoot : Prop) : Prop :=
  if (L[i]).hands_over = true then HandOverOk first L i hi h1 byRoot
  else (L[i]).recovery = (L[i - 1]'(by omega)).recovery

@[step]
theorem account.hand_over_ok_spec (first : Hash) (links : Slice account.Link) (i : Usize)
    (byRoot : Bool) (h1 : 1 ≤ i.val) (hi : i.val < links.length) :
    account.hand_over_ok first links i byRoot ⦃ r => r = true ↔
      HandOverOk first links.val i.val (by scalar_tac) h1 (byRoot = true) ⦄ := by
  unfold account.hand_over_ok
  step as ⟨ i1, hi1 ⟩
  step as ⟨ prev, hprev ⟩
  step as ⟨ next, hnext ⟩
  have ep : links.val[i.val - 1]'(by scalar_tac) = prev := by subst hprev; congr 1; scalar_tac
  have en : links.val[i.val]'(by scalar_tac) = next := hnext.symm
  step as ⟨ by_, hby' ⟩
  unfold HandOverOk
  simp only [ep, en] at hby' ⊢
  split
  · rename_i hbr
    have hbr := hby'.mp hbr
    split
    · rename_i hg
      split
      · rename_i hs
        step as ⟨ w, hwk ⟩
        split
        · rename_i hwt
          have hw := hwk.mp hwt
          step as ⟨ b, hb ⟩
          split
          · rename_i hbt
            rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
            intro _ _ _ _ hwr; exact absurd (hb.mp hbt) hwr
          · rename_i hbt
            step as ⟨ c, hc ⟩
            simp only [decide_eq_true_eq]
            constructor
            · intro hnc
              exact ⟨hbr, by scalar_tac, hs, hw, fun h => hbt (hb.mpr h), fun h => hnc (hc.mpr h)⟩
            · rintro ⟨_, _, _, _, _, hd⟩ hcon
              exact hd (hc.mp hcon)
        · rename_i hwt
          rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
          intro _ _ _ hw; exact absurd (hwk.mpr hw) hwt
      · rename_i hs
        rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
        intro _ _ h; simp_all
    · rename_i hg
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
      intro _ h; exfalso; scalar_tac
  · rename_i hbr
    rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
    intro h; exact absurd (hby'.mpr h) hbr

@[step]
theorem account.recovery_ok_spec (first : Hash) (links : Slice account.Link) (i : Usize)
    (byRoot : Bool) (h1 : 1 ≤ i.val) (hi : i.val < links.length) :
    account.recovery_ok first links i byRoot ⦃ r => r = true ↔
      RecOk first links.val i.val (by scalar_tac) h1 (byRoot = true) ⦄ := by
  unfold account.recovery_ok
  step as ⟨ l, hl ⟩
  have el : links.val[i.val]'(by scalar_tac) = l := hl.symm
  unfold RecOk
  split
  · rename_i hh
    rw [if_pos (by rw [el]; exact hh)]
    step as ⟨ r, hr ⟩
    exact hr
  · rename_i hh
    rw [if_neg (by rw [el]; simpa using hh)]
    step as ⟨ i1, hi1 ⟩
    step as ⟨ l1, hl1 ⟩
    step as ⟨ b, hb ⟩
    have e1 : links.val[i.val - 1]'(by scalar_tac) = l1 := by subst hl1; congr 1; scalar_tac
    rw [hb, el, e1]

/-- Link `j` follows the one before: signed by the root in force there or a device of the link
before; a valid step of generation and devices; seals only to its recovery half and devices;
the recovery half kept but at a hand-over (by the root, to a fresh key); no root as a device. -/
def LinkOk (first : Hash) (L : List account.Link) (j : ℕ) (hj : j < L.length) (h1 : 1 ≤ j) :
    Prop :=
  let prev := L[j - 1]'(by omega)
  let next := L[j]
  let r := RootAt first L j
  (next.signer = r ∨ next.signer ∈ prev.devices.val) ∧
    ((next.signer = r ∧ prev.gen.val < next.gen.val) ∨
      (next.signer ≠ r ∧ next.gen.val = prev.gen.val + 1) ∨
      (next.gen = prev.gen ∧ (∀ x ∈ prev.devices.val, x ∈ next.devices.val) ∧
        next.sealed_prev = false)) ∧
    SealsOk next ∧ RecOk first L j hj h1 (next.signer = r) ∧
    ∀ d ∈ next.devices.val, ¬ WasRoot first L (j + 1) d

@[step]
theorem account.links_ok_spec (first root : Hash) (links : Slice account.Link) (i : Usize)
    (h1 : 1 ≤ i.val) (hi : i.val ≤ links.length) (hroot : root = RootAt first links.val i.val) :
    account.links_ok first root links i ⦃ r => r = true ↔
      ∀ j (hj : j < links.length) (hij : i.val ≤ j), LinkOk first links.val j hj (by omega) ⦄ := by
  unfold account.links_ok
  simp only []
  split
  · rw [WP.spec_ok]; simp only [true_iff]
    intro j hj hij; exfalso; scalar_tac
  · rename_i hlt
    have hil : i.val < links.length := by scalar_tac
    step as ⟨ i2, hi2 ⟩
    step as ⟨ prev, hprev ⟩
    step as ⟨ next, hnext ⟩
    have ep : links.val[i.val - 1]'(by scalar_tac) = prev := by subst hprev; congr 1; scalar_tac
    have en : links.val[i.val]'hil = next := hnext.symm
    have here : (∀ j (hj : j < links.length) (hij : i.val ≤ j), LinkOk first links.val j hj (by omega)) →
        LinkOk first links.val i.val hil h1 := fun hall => hall i.val hil le_rfl
    have hsplit : (∀ j (hj : j < links.length) (hij : i.val ≤ j), LinkOk first links.val j hj (by omega)) ↔
        LinkOk first links.val i.val hil h1 ∧
          ∀ j (hj : j < links.length) (hij : i.val + 1 ≤ j), LinkOk first links.val j hj (by omega) := by
      constructor
      · intro hall; exact ⟨hall _ hil le_rfl, fun j hj hij => hall j hj (by omega)⟩
      · rintro ⟨h0, hall⟩ j hj hij
        rcases Nat.eq_or_lt_of_le hij with he | hlt'
        · subst he; exact h0
        · exact hall j hj (by omega)
    step as ⟨ byRoot, hbr ⟩
    have hbr' : (byRoot = true) = (next.signer = root) := propext hbr
    step as ⟨ b, hb ⟩
    unfold LinkOk at here hsplit ⊢
    simp only [ep, en, ← hroot] at here hsplit ⊢
    split
    · rename_i hbt
      have P1 : next.signer = root ∨ next.signer ∈ prev.devices.val := by
        simpa [Vec.deref_val, or_comm, eq_comm] using hb.mp hbt
      step as ⟨ b1, hb1 ⟩
      split
      · rename_i hb1t
        have P2 : (next.signer = root ∧ prev.gen.val < next.gen.val) ∨
            (next.signer ≠ root ∧ next.gen.val = prev.gen.val + 1) ∨
            (next.gen = prev.gen ∧ (∀ x ∈ prev.devices.val, x ∈ next.devices.val) ∧
              next.sealed_prev = false) := by
          have := hb1.mp hb1t
          cases byRoot <;> simp_all [Vec.deref_val]
        step as ⟨ b2, hb2 ⟩
        split
        · rename_i hb2t
          have P3 : SealsOk next := hb2.mp hb2t
          step as ⟨ b3, hb3 ⟩
          split
          · rename_i hb3t
            have P4 := hb3.mp hb3t
            rw [hbr'] at P4
            step as ⟨ i3, hi3 ⟩
            step as ⟨ b4, hb4 ⟩
            split
            · rename_i hb4t
              have P5 : ∀ d ∈ next.devices.val, ¬ WasRoot first links.val (i.val + 1) d := by
                have := hb4.mp hb4t; simpa [Vec.deref_val, hi3] using this
              have hnr : nextRootL root next = RootAt first links.val (i.val + 1) := by
                rw [RootAt_succ first links.val i.val hil, en, hroot]
              split
              · rename_i hh
                step as ⟨ r, hr ⟩
                · rw [hi3, ← hnr]; simp [nextRootL, hh]
                · rw [hr, hsplit]
                  constructor
                  · intro hall; exact ⟨⟨P1, P2, P3, P4, P5⟩, fun j hj hij => hall j hj (by scalar_tac)⟩
                  · rintro ⟨_, hall⟩ j hj hij; exact hall j hj (by scalar_tac)
              · rename_i hh
                step as ⟨ r, hr ⟩
                · rw [hi3, ← hnr]; simp [nextRootL, hh]
                · rw [hr, hsplit]
                  constructor
                  · intro hall; exact ⟨⟨P1, P2, P3, P4, P5⟩, fun j hj hij => hall j hj (by scalar_tac)⟩
                  · rintro ⟨_, hall⟩ j hj hij; exact hall j hj (by scalar_tac)
            · rename_i hb4t
              rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
              intro hall
              have := (here hall).2.2.2.2
              exact hb4t (hb4.mpr (by simpa [Vec.deref_val, hi3] using this))
          · rename_i hb3t
            rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
            intro hall
            have := (here hall).2.2.2.1
            rw [← hbr'] at this
            exact hb3t (hb3.mpr this)
        · rename_i hb2t
          rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
          intro hall
          exact hb2t (hb2.mpr (here hall).2.2.1)
      · rename_i hb1t
        rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
        intro hall
        have := (here hall).2.1
        apply hb1t; apply hb1.mpr
        cases byRoot <;> simp_all [Vec.deref_val]
    · rename_i hbt
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
      intro hall
      have := (here hall).1
      exact hbt (hb.mpr (by simpa [Vec.deref_val, or_comm, eq_comm] using this))
termination_by links.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- The first link: the first root's, handing nothing over, sealing only to its recovery half
and devices, no root as a device. -/
def FirstOk (first : Hash) (L : List account.Link) (h0 : 0 < L.length) : Prop :=
  (L[0]).signer = first ∧ (L[0]).hands_over = false ∧ SealsOk (L[0]) ∧
    ∀ d ∈ (L[0]).devices.val, ¬ WasRoot first L 1 d

/-- `chain_ok`: the first link the first root's, every later one a valid step from the one
before under the root in force (the model's `Storage.HandOver.ChainOk`, with generations,
seals and recovery halves). -/
@[step]
theorem account.chain_ok_spec (first : Hash) (links : Slice account.Link) :
    account.chain_ok first links ⦃ r => r = true ↔
      ∃ (h0 : 0 < links.length), FirstOk first links.val h0 ∧
        ∀ j (hj : j < links.length) (h1 : 1 ≤ j), LinkOk first links.val j hj h1 ⦄ := by
  unfold account.chain_ok
  step as ⟨ e, he ⟩
  split
  · rename_i het
    rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists]
    intro h0; exfalso
    have h2 : links.val = [] := by simp_all
    simp [h2] at h0
  · rename_i het
    have h0 : 0 < links.length := by
      rcases Nat.eq_zero_or_pos links.length with h | h
      · exact absurd (he.mpr (by simpa using h)) het
      · exact h
    step as ⟨ l, hl ⟩
    have el : links.val[0]'h0 = l := hl.symm
    step as ⟨ b, hb ⟩
    have hr1 : RootAt first links.val 1 = nextRootL first l := by
      rw [RootAt_succ first links.val 0 h0, RootAt_zero, el]
    unfold FirstOk
    simp only [el]
    split
    · rename_i hbt
      split
      · rename_i hh
        rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
        rintro ⟨_, ⟨_, h, _⟩, _⟩; simp_all
      · rename_i hh
        step as ⟨ b2, hb2 ⟩
        split
        · rename_i hb2t
          step as ⟨ b3, hb3 ⟩
          split
          · rename_i hb3t
            step as ⟨ r, hr ⟩
            · have : RootAt first links.val 1 = first := by rw [hr1]; simp [nextRootL, hh]
              simpa using this.symm
            · rw [hr]
              have hd : ∀ d ∈ l.devices.val, ¬ WasRoot first links.val 1 d := by
                have := hb3.mp hb3t; simpa [Vec.deref_val] using this
              constructor
              · intro hall
                exact ⟨h0, hb.mp hbt, by simpa using hh, hb2.mp hb2t, hd, fun j hj h1 => hall j hj h1⟩
              · rintro ⟨_, _, _, _, _, hall⟩ j hj h1; exact hall j hj h1
          · rename_i hb3t
            rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
            rintro ⟨_, _, _, _, hd, _⟩
            exact hb3t (hb3.mpr (by simpa [Vec.deref_val] using hd))
        · rename_i hb2t
          rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
          rintro ⟨_, _, _, hs, _⟩
          exact hb2t (hb2.mpr hs)
    · rename_i hbt
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
      rintro ⟨_, ⟨hs, _⟩, _⟩
      exact hbt (hb.mpr hs)

@[step]
theorem account.opens_spec (held g : U64) :
    account.opens held g ⦃ r => r = true ↔ g.val ≤ held.val ⦄ := by
  unfold account.opens; simp

@[step]
theorem account.needs_rewrite_spec (g current : U64) :
    account.needs_rewrite g current ⦃ r => r = true ↔ g.val < current.val ⦄ := by
  unfold account.needs_rewrite; simp

@[step]
theorem account.next_rewrite_loop_spec (gens : Slice U64) (current : U64) (i : Usize)
    (hi : i.val ≤ gens.length) :
    account.next_rewrite_loop gens current i ⦃ o => match o with
      | none => ∀ j (hj : j < gens.length), i.val ≤ j → ¬ (gens.val[j]).val < current.val
      | some k => i.val ≤ k.val ∧ ∃ (hk : k.val < gens.length), (gens.val[k.val]).val < current.val ∧
          ∀ j (hj : j < k.val), i.val ≤ j → ¬ (gens.val[j]'(by scalar_tac)).val < current.val ⦄ := by
  unfold account.next_rewrite_loop
  simp only []
  split
  · step as ⟨ g, hg ⟩
    step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok]
      refine ⟨le_rfl, by scalar_tac, ?_, fun j hj hij => by scalar_tac⟩
      simp_all
    · step as ⟨ i3, hi3 ⟩
      step as ⟨ o, ho ⟩
      cases o with
      | none =>
        intro j hj hij
        by_cases hji : j = i.val
        · subst hji; simp_all
        · exact ho j hj (by scalar_tac)
      | some k =>
        obtain ⟨hik, hk, hlt, hbefore⟩ := ho
        refine ⟨by scalar_tac, hk, hlt, fun j hj hij => ?_⟩
        by_cases hji : j = i.val
        · subst hji; simp_all
        · exact hbefore j hj (by scalar_tac)
  · rw [WP.spec_ok]; intro j hj hij; scalar_tac
termination_by gens.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- `next_rewrite`: the first bundle older than the current generation; none when every bundle
is current, which is when a revoke's re-encryption is done. -/
@[step]
theorem account.next_rewrite_spec (gens : Slice U64) (current : U64) :
    account.next_rewrite gens current ⦃ o => match o with
      | none => ∀ g ∈ gens.val, current.val ≤ g.val
      | some k => ∃ (hk : k.val < gens.length), (gens.val[k.val]).val < current.val ∧
          ∀ j (hj : j < k.val), current.val ≤ (gens.val[j]'(by scalar_tac)).val ⦄ := by
  unfold account.next_rewrite
  step as ⟨ o, ho ⟩
  cases o with
  | none =>
    intro g hg
    obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hg
    have := ho j hj (by simp)
    omega
  | some k =>
    obtain ⟨_, hk, hlt, hb⟩ := ho
    exact ⟨hk, hlt, fun j hj => by have := hb j hj (by simp); omega⟩

/-- A hand-over from `from` on. -/
def HandsOverAfter (L : List account.Link) (f : ℕ) : Prop := ∃ l ∈ L.drop f, l.hands_over = true

@[step]
theorem account.hands_over_after_loop_spec (links : Slice account.Link) (i : Usize)
    (hi : i.val ≤ links.length) :
    account.hands_over_after_loop links i ⦃ r => r = true ↔ HandsOverAfter links.val i.val ⦄ := by
  unfold account.hands_over_after_loop HandsOverAfter
  simp only []
  split
  · have hil : i.val < links.val.length := by scalar_tac
    have hd : links.val.drop i.val = links.val[i.val] :: links.val.drop (i.val + 1) :=
      List.drop_eq_getElem_cons hil
    step as ⟨ l, hl ⟩
    rw [hd]
    split
    · rename_i hh
      rw [WP.spec_ok]; simp only [true_iff]
      exact ⟨l, by rw [hl]; exact List.mem_cons_self .., hh⟩
    · rename_i hh
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hi2]; unfold HandsOverAfter
      constructor
      · rintro ⟨x, hx, h1⟩; exact ⟨x, List.mem_cons_of_mem _ hx, h1⟩
      · rintro ⟨x, hx, h1⟩
        rcases List.mem_cons.mp hx with rfl | hx
        · rw [← hl] at h1; simp_all
        · exact ⟨x, hx, h1⟩
  · have : links.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by links.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

@[step]
theorem account.hands_over_after_spec (links : Slice account.Link) (f : Usize) (hf : f.val ≤ links.length) :
    account.hands_over_after links f ⦃ r => r = true ↔ HandsOverAfter links.val f.val ⦄ := by
  unfold account.hands_over_after
  step*

/-- `backed_from`: a device of `v` signed a link, or witnessed a hand-over, while still listed;
the set follows the branch (`VStep` with no one new). -/
def Backed : List account.Link → List Hash → Bool
  | [], _ => false
  | l :: rest, v =>
    decide (l.signer ∈ v) || (l.hands_over && decide (l.witness ∈ v)) ||
      Backed rest (VStep v [] l.devices.val false)

@[step]
theorem account.backed_from_loop_spec (links : Slice account.Link) (v : alloc.vec.Vec Hash)
    (i : Usize) (hi : i.val ≤ links.length) :
    account.backed_from_loop links v i ⦃ r => r = Backed (links.val.drop i.val) v.val ⦄ := by
  unfold account.backed_from_loop
  simp only []
  split
  · have hil : i.val < links.val.length := by scalar_tac
    have hd : links.val.drop i.val = links.val[i.val] :: links.val.drop (i.val + 1) :=
      List.drop_eq_getElem_cons hil
    step as ⟨ l, hl ⟩
    rw [hd, ← hl]
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      rw [WP.spec_ok]; simp [Backed, Vec.deref_val] at hb ⊢; simp [hb.mp hbt]
    · rename_i hbt
      have hns : l.signer ∉ v.val := fun h => hbt (hb.mpr (by simpa [Vec.deref_val] using h))
      split
      · rename_i hh
        step as ⟨ c, hc ⟩
        split
        · rename_i hct
          rw [WP.spec_ok]; have := hc.mp hct; simp [Vec.deref_val] at this; simp [Backed, hh, this]
        · rename_i hct
          have hnw : l.witness ∉ v.val := fun h => hct (hc.mpr (by simpa [Vec.deref_val] using h))
          step as ⟨ s3, hs3 ⟩
          step as ⟨ v1, hv1 ⟩
          step as ⟨ i2, hi2 ⟩
          step as ⟨ r, hr ⟩
          rw [hr, hv1, hi2]; simp [Backed, hns, hnw, Vec.deref_val, hs3]
      · rename_i hh
        step as ⟨ s2, hs2 ⟩
        step as ⟨ v1, hv1 ⟩
        step as ⟨ i2, hi2 ⟩
        step as ⟨ r, hr ⟩
        rw [hr, hv1, hi2]; simp [Backed, hns, hh, Vec.deref_val, hs2]
  · have : links.val.drop i.val = [] := by simp; scalar_tac
    rw [WP.spec_ok, this]; rfl
termination_by links.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

@[step]
theorem account.backed_from_spec (links : Slice account.Link) (f : Usize) (v0 : Slice Hash)
    (hf : f.val ≤ links.length) :
    account.backed_from links f v0 ⦃ r => r = Backed (links.val.drop f.val) v0.val ⦄ := by
  unfold account.backed_from
  step as ⟨ e, he ⟩
  step as ⟨ v, hv ⟩
  step as ⟨ r, hr ⟩
  rw [hr, hv, he, empty_slice_val, VStep_self]

/-- Two hand-overs from one old root, at the one fork `c` where the chains part: the new chain
hands over after it and a device vouched for at the fork took part in it; none took part in the
held chain from `c` on. -/
def RaceWins (first : Hash) (H N : List account.Link) (c : ℕ) : Prop :=
  0 < c ∧ c < H.length ∧ c < N.length ∧ HandsOverAfter N c ∧
    Backed (N.drop c) (Vouched first H c) = true ∧ Backed (H.drop c) (Vouched first H c) = false

@[step]
theorem account.race_wins_spec (first : Hash) (held new : Slice account.Link) (c : Usize) :
    account.race_wins first held new c ⦃ r => r = true ↔ RaceWins first held.val new.val c.val ⦄ := by
  unfold account.race_wins RaceWins
  by_cases h0 : c = 0#usize
  · simp only [h0, ↓reduceIte, WP.spec_ok, Bool.false_eq_true, false_iff]
    rintro ⟨h, -⟩; simp at h
  by_cases hh : c ≥ held.len
  · simp only [h0, hh, ↓reduceIte, WP.spec_ok, Bool.false_eq_true, false_iff]
    rintro ⟨-, h, -⟩; scalar_tac
  by_cases hn : c ≥ new.len
  · simp only [h0, hh, hn, ↓reduceIte, WP.spec_ok, Bool.false_eq_true, false_iff]
    rintro ⟨-, -, h, -⟩; scalar_tac
  simp only [h0, hh, hn, ↓reduceIte]
  have hc0 : 0 < c.val := by scalar_tac
  have hch : c.val < held.length := by scalar_tac
  have hcn : c.val < new.length := by scalar_tac
  step as ⟨ v, hv ⟩
  step as ⟨ b, hb ⟩
  split
  · rename_i hbt
    step as ⟨ b1, hb1 ⟩
    split
    · rename_i hb1t
      step as ⟨ b2, hb2 ⟩
      simp only [decide_eq_true_eq]
      rw [Vec.deref_val] at hb1 hb2
      rw [hv] at hb1 hb2
      constructor
      · intro h2
        exact ⟨hc0, hch, hcn, hb.mp hbt, by rw [← hb1]; exact hb1t, by
          cases hx : b2 <;> simp_all⟩
      · rintro ⟨-, -, -, -, -, h⟩ hb2t
        rw [← hb2, hb2t] at h; cases h
    · rename_i hb1t
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
      rintro ⟨-, -, -, -, h, -⟩
      rw [Vec.deref_val, hv] at hb1
      apply hb1t; rw [hb1]; exact h
  · rename_i hbt
    rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
    rintro ⟨-, -, -, h, -⟩
    exact hbt (hb.mpr h)

/-- `may_replace`: an extension; the race (`race`, `race_wins`); or a longer branch the root in
force signed that leaves the held chain after its last hand-over. -/
@[step]
theorem account.may_replace_spec (stored new common : U64) (byRoot : Bool) (pinned : U64) (race : Bool) :
    account.may_replace stored new common byRoot pinned race ⦃ r => r = true ↔
      (stored.val ≤ common.val ∧ stored.val ≤ new.val) ∨
        (common.val < stored.val ∧ race = true) ∨
        (common.val < stored.val ∧ race = false ∧ byRoot = true ∧ pinned.val ≤ common.val ∧
          common.val < new.val ∧ stored.val < new.val) ⦄ := by
  unfold account.may_replace
  split
  · rename_i h
    rw [WP.spec_ok]; simp only [decide_eq_true_eq]
    constructor
    · intro hn; left; exact ⟨by scalar_tac, by scalar_tac⟩
    · rintro (⟨_, hn⟩ | ⟨hc, _⟩ | ⟨hc, _⟩)
      · scalar_tac
      · exfalso; scalar_tac
      · exfalso; scalar_tac
  · rename_i h
    split
    · rename_i hr
      rw [WP.spec_ok]; simp only [true_iff]
      exact Or.inr (Or.inl ⟨by scalar_tac, hr⟩)
    · rename_i hr
      split
      · rename_i hb
        split
        · rename_i hp
          split
          · rename_i hcn
            rw [WP.spec_ok]; simp only [decide_eq_true_eq]
            constructor
            · intro hn
              exact Or.inr (Or.inr ⟨by scalar_tac, by simpa using hr, hb, by scalar_tac, by scalar_tac, by scalar_tac⟩)
            · rintro (⟨hc, _⟩ | ⟨_, hr'⟩ | ⟨_, _, _, _, _, hn⟩)
              · exfalso; scalar_tac
              · exact absurd hr' hr
              · scalar_tac
          · rename_i hcn
            rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_or, not_and]
            refine ⟨fun hc => by scalar_tac, fun _ h => absurd h hr, fun _ _ _ _ hc => absurd (by scalar_tac) hcn⟩
        · rename_i hp
          rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_or, not_and]
          refine ⟨fun hc => by scalar_tac, fun _ h => absurd h hr, fun _ _ _ hc => absurd (by scalar_tac) hp⟩
      · rename_i hb
        rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_or, not_and]
        refine ⟨fun hc => by scalar_tac, fun _ h => absurd h hr, fun _ _ h => absurd h (by simpa using hb)⟩

/-- What a box holds never gets shorter but by the race, and changes branch only for the root in
force or the race. -/
theorem account.may_replace_never_back (stored new common : U64) (byRoot : Bool) (pinned : U64)
    (race : Bool) :
    account.may_replace stored new common byRoot pinned race ⦃ r => r = true →
      race = true ∨ (stored.val ≤ new.val ∧ (common.val < stored.val → byRoot = true)) ⦄ := by
  apply WP.spec_mono (account.may_replace_spec stored new common byRoot pinned race)
  intro r hr h
  rcases hr.mp h with ⟨h1, h2⟩ | ⟨_, h2⟩ | ⟨h1, _, h2, _, _, h4⟩
  · exact Or.inr ⟨h2, fun h => by omega⟩
  · exact Or.inl h2
  · exact Or.inr ⟨by omega, fun _ => h2⟩

/-- Past a pin, only the race: a box holding a chain with a hand-over at link `i` (`pinned` is past
it, `account.pinned_spec`) takes a branch that leaves at or before `i` only when `race` is true,
that is when `race_wins` held (`account.race_wins_spec`, `RaceWins`): at the one fork where the
chains part, witnessed by a device of the last shared link. Everything else keeps link `i`. -/
theorem account.may_replace_keeps_hand_over (stored new common : U64) (byRoot : Bool)
    (pinned : U64) (race : Bool) (i : ℕ) (hpin : i + 1 ≤ pinned.val) (hi : i < stored.val) :
    account.may_replace stored new common byRoot pinned race ⦃ r =>
      r = true → i < common.val ∨ race = true ⦄ := by
  apply WP.spec_mono (account.may_replace_spec stored new common byRoot pinned race)
  intro r hr h
  rcases hr.mp h with ⟨h1, _⟩ | ⟨_, h2⟩ | ⟨_, _, _, h3, _, _⟩
  · left; omega
  · right; exact h2
  · left; omega

/-- The box's rule as the store calls it (`race` is `race_wins`'s answer): a branch that leaves
the held chain before its pin is taken only when `RaceWins`: at the one fork where the chains
part, the new link a hand-over by the root in force witnessed by a device of the last shared
link, against a held branch with one hand-over that no such device witnessed or signed for.
Everything else past a pin is refused. -/
theorem account.past_pin_only_race (first : Hash) (H N : List account.Link) (stored new common : U64)
    (byRoot race : Bool) (pinned : U64) (hrace : race = true ↔ RaceWins first H N common.val) :
    account.may_replace stored new common byRoot pinned race ⦃ r =>
      r = true → common.val < stored.val → common.val < pinned.val → RaceWins first H N common.val ⦄ := by
  apply WP.spec_mono (account.may_replace_spec stored new common byRoot pinned race)
  intro r hr h hc hp
  rcases hr.mp h with ⟨h1, _⟩ | ⟨_, h2⟩ | ⟨_, _, _, h3, _, _⟩
  · omega
  · exact hrace.mp h2
  · omega

/-! The old root after its hand-over, in a chain `chain_ok` takes. -/

theorem RootAt_cases (first : Hash) (L : List account.Link) :
    ∀ u, u ≤ L.length → RootAt first L u = first ∨
      ∃ m, m < u ∧ ∃ (hm : m < L.length), (L[m]).hands_over = true ∧ RootAt first L u = (L[m]).new_root
  | 0, _ => Or.inl (RootAt_zero first L)
  | u + 1, hu => by
    rw [RootAt_succ first L u (by omega)]
    unfold nextRootL
    split
    · rename_i hh; exact Or.inr ⟨u, by omega, by omega, hh, rfl⟩
    · rcases RootAt_cases first L u (by omega) with h | ⟨m, hm, hml, hh, he⟩
      · exact Or.inl h
      · exact Or.inr ⟨m, by omega, hml, hh, he⟩

theorem RootAt_was (first : Hash) (L : List account.Link) (u : ℕ) (hu : u ≤ L.length) :
    WasRoot first L u (RootAt first L u) := by
  rcases RootAt_cases first L u hu with h | ⟨m, hm, hml, hh, he⟩
  · exact Or.inl h
  · exact Or.inr ⟨m, hm, hml, hh, he.symm⟩

/-- After a hand-over at `i`, the root in force at any later link is a root handed over to at
or after `i`. -/
theorem RootAt_after (first : Hash) (L : List account.Link) (i : ℕ) (hi : i < L.length)
    (hh : (L[i]).hands_over = true) :
    ∀ n, i + 1 + n ≤ L.length → ∃ m, i ≤ m ∧ m < i + 1 + n ∧ ∃ (hm : m < L.length),
      (L[m]).hands_over = true ∧ RootAt first L (i + 1 + n) = (L[m]).new_root
  | 0, _ => ⟨i, le_rfl, by omega, hi, hh, by
      rw [show i + 1 + 0 = i + 1 by omega, RootAt_succ first L i hi]; simp [nextRootL, hh]⟩
  | n + 1, hn => by
    obtain ⟨m, hm1, hm2, hml, hmh, he⟩ := RootAt_after first L i hi hh n (by omega)
    rw [show i + 1 + (n + 1) = (i + 1 + n) + 1 by omega, RootAt_succ first L _ (by omega)]
    unfold nextRootL
    split
    · rename_i hh'; exact ⟨i + 1 + n, by omega, by omega, by omega, hh', rfl⟩
    · exact ⟨m, hm1, by omega, hml, hmh, he⟩

/-- The headline on the code (accounts.md, storage.md: what is proved 13): in a chain
`chain_ok` takes with a hand-over at link `i`, signed by the old root `R` (the root in force
there) or by a vouched device of the link before witnessing it itself (a lost key replaced,
where the users log holds the new root), no later link is signed by `R`, no link from `i` on
lists `R` as a device, and the root in force after any later link is not `R`. So the box's
`Signers` (the root in force and the newest devices, `may_sign`) never accept `R` once it holds
the hand-over. -/
theorem account.old_root_refused (first : Hash) (L : List account.Link) (h0 : 0 < L.length)
    (hfirst : FirstOk first L h0)
    (hlinks : ∀ j (hj : j < L.length) (h1 : 1 ≤ j), LinkOk first L j hj h1)
    (i : ℕ) (hi : i < L.length) (hh : (L[i]).hands_over = true) :
    ((L[i]).signer = RootAt first L i ∨ DeviceHandsOver first L i hi) ∧
      (∀ j (hj : j < L.length), i < j → (L[j]).signer ≠ RootAt first L i) ∧
      (∀ j (hj : j < L.length), i ≤ j → RootAt first L i ∉ (L[j]).devices.val) ∧
      (∀ u, i < u → u ≤ L.length → RootAt first L u ≠ RootAt first L i) := by
  have hi1 : 1 ≤ i := by
    rcases Nat.eq_zero_or_pos i with h | h
    · subst h; simp [hfirst.2.1] at hh
    · exact h
  have hlink := hlinks i hi hi1
  -- the hand-over is the root's or a vouched device's: RecOk at i
  have hrec := hlink.2.2.2.1
  unfold RecOk at hrec
  rw [if_pos hh] at hrec
  obtain ⟨hby, _, _, _, hfresh, _⟩ := hrec
  set R := RootAt first L i with hR
  -- R is the root before i, so a root at or before any later point
  have hRwas : ∀ u, i ≤ u → WasRoot first L u R := fun u hu =>
    WasRoot.mono hu (RootAt_was first L i (by omega))
  -- every root handed over to at or after i is not R
  have hnew : ∀ m (hm : m < L.length), i ≤ m → (L[m]).hands_over = true → (L[m]).new_root ≠ R := by
    intro m hm him hmh he
    have hm1 : 1 ≤ m := by omega
    have hrm := (hlinks m hm hm1).2.2.2.1
    unfold RecOk at hrm
    rw [if_pos hmh] at hrm
    exact hrm.2.2.2.2.1 (he ▸ hRwas m him)
  have hroots : ∀ u, i < u → u ≤ L.length → RootAt first L u ≠ R := by
    intro u hiu hu
    obtain ⟨m, hm1, _, hml, hmh, he⟩ := RootAt_after first L i hi hh (u - (i + 1)) (by omega)
    rw [show i + 1 + (u - (i + 1)) = u by omega] at he
    rw [he]; exact hnew m hml hm1 hmh
  have hdev : ∀ j (hj : j < L.length), i ≤ j → R ∉ (L[j]).devices.val := by
    intro j hj hij hd
    have := (hlinks j hj (by omega)).2.2.2.2 R hd
    exact this (hRwas (j + 1) (by omega))
  refine ⟨hby, ?_, hdev, hroots⟩
  intro j hj hij he
  have hl := (hlinks j hj (by omega)).1
  rcases hl with h | h
  · exact hroots j hij (by omega) (by rw [← h]; exact he)
  · rw [he] at h; exact hdev (j - 1) (by omega) (by omega) h

/-- Every generation made after a hand-over to the new root, until the next hand-over, is sealed
only to the new recovery half (the hand-over's) and the link's devices. -/
theorem account.sealed_after_hand_over (first : Hash) (L : List account.Link) (h0 : 0 < L.length)
    (hfirst : FirstOk first L h0)
    (hlinks : ∀ j (hj : j < L.length) (h1 : 1 ≤ j), LinkOk first L j hj h1)
    (i : ℕ) (hi : i < L.length) :
    ∀ n (hn : i + n < L.length),
      (∀ m, 0 < m → m ≤ n → ∀ (hm : i + m < L.length), (L[i + m]).hands_over = false) →
      (L[i + n]).recovery = (L[i]).recovery ∧
        ∀ t ∈ (L[i + n]).sealed_to.val, t = (L[i]).recovery ∨ t ∈ (L[i + n]).device_seals.val
  | 0, hn, _ => by
    refine ⟨by simp, ?_⟩
    intro t ht
    have hs : SealsOk (L[i]) := by
      rcases Nat.eq_zero_or_pos i with h | h
      · subst h; exact hfirst.2.2.1
      · exact (hlinks i hi h).2.2.1
    simpa using hs t (by simpa using ht)
  | n + 1, hn, hno => by
    obtain ⟨hr, _⟩ := account.sealed_after_hand_over first L h0 hfirst hlinks i hi n (by omega)
      (fun m h1 h2 hm => hno m h1 (by omega) hm)
    have hl := hlinks (i + (n + 1)) hn (by omega)
    have hrec := hl.2.2.2.1
    unfold RecOk at hrec
    rw [if_neg (by simp [hno (n + 1) (by omega) le_rfl hn])] at hrec
    have hrec' : (L[i + (n + 1)]).recovery = (L[i]).recovery := by
      rw [hrec]; simpa [show i + (n + 1) - 1 = i + n by omega] using hr
    refine ⟨hrec', ?_⟩
    intro t ht
    rcases hl.2.2.1 t ht with h | h
    · left; rw [h, hrec']
    · right; exact h

end StorageCore
