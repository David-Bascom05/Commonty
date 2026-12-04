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

/-- One link follows another: signed by the root or a device of the one before, and a valid
step of generation and devices (a device moves the generation to the next; the root past any). -/
def LinkStep (root : Hash) (prev next : account.Link) : Prop :=
  (next.signer = root ∨ next.signer ∈ prev.devices.val) ∧
    ((next.signer = root ∧ prev.gen.val < next.gen.val) ∨
      (next.signer ≠ root ∧ next.gen.val = prev.gen.val + 1) ∨
      (next.gen = prev.gen ∧ (∀ x ∈ prev.devices.val, x ∈ next.devices.val) ∧
        next.sealed_prev = false))

@[step]
theorem account.links_ok_spec (root : Hash) (links : Slice account.Link) (i : Usize)
    (h1 : 1 ≤ i.val) (hi : i.val ≤ links.length) :
    account.links_ok root links i ⦃ r => r = true ↔
      ∀ j (hj : j < links.length), i.val ≤ j →
        LinkStep root (links.val[j - 1]'(by scalar_tac)) (links.val[j]'(by scalar_tac)) ⦄ := by
  unfold account.links_ok
  simp only []
  split
  · rw [WP.spec_ok]; simp only [true_iff]
    intro j hj hij; scalar_tac
  · step as ⟨ i2, hi2 ⟩
    step as ⟨ prev, hprev ⟩
    step as ⟨ next, hnext ⟩
    have e1 : links.val[i.val - 1]'(by scalar_tac) = prev := by
      subst hprev; congr 1; omega
    have e2 : links.val[i.val]'(by scalar_tac) = next := hnext.symm
    have here : ∀ (hall : ∀ j (hj : j < links.length), i.val ≤ j →
        LinkStep root (links.val[j - 1]'(by scalar_tac)) (links.val[j]'(by scalar_tac))),
        LinkStep root prev next := by
      intro hall
      have := hall i.val (by scalar_tac) le_rfl
      rw [e1, e2] at this
      exact this
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      step as ⟨ b1, hb1 ⟩
      step as ⟨ c0, hc0 ⟩
      have hc : c0 = true ↔ ((next.signer = root ∧ prev.gen.val < next.gen.val) ∨
          (next.signer ≠ root ∧ next.gen.val = prev.gen.val + 1) ∨
          (next.gen = prev.gen ∧ (∀ x ∈ prev.devices.val, x ∈ next.devices.val) ∧
        next.sealed_prev = false)) := by
        rw [hc0]
        cases b1 <;> simp_all
      split
      · rename_i hct
        step as ⟨ i3, hi3 ⟩
        step as ⟨ r, hr ⟩
        rw [hr]
        constructor
        · intro hall j hj hij
          by_cases hji : j = i.val
          · subst hji
            rw [e1, e2]
            refine ⟨?_, ?_⟩
            · simpa [Vec.deref_val] using hb.mp hbt
            · simpa [Vec.deref_val] using hc.mp hct
          · exact hall j hj (by scalar_tac)
        · intro hall j hj hij; exact hall j hj (by scalar_tac)
      · rename_i hct
        rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
        intro hall
        exact hct (hc.mpr (by simpa [Vec.deref_val] using (here hall).2))
    · rename_i hbt
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
      intro hall
      exact hbt (hb.mpr (by simpa [Vec.deref_val] using (here hall).1))
termination_by links.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- `chain_ok`: the first link the root's, every later one a valid step from the one before
(the model's `Storage.AccountChain.ChainOk`, with generations). -/
@[step]
theorem account.chain_ok_spec (root : Hash) (links : Slice account.Link) :
    account.chain_ok root links ⦃ r => r = true ↔
      ∃ (h0 : 0 < links.length), (links.val[0]'h0).signer = root ∧
        ∀ j (hj : j < links.length), 1 ≤ j →
          LinkStep root (links.val[j - 1]'(by scalar_tac)) (links.val[j]'hj) ⦄ := by
  unfold account.chain_ok
  step as ⟨ e, he ⟩
  split
  · rename_i het
    rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists]
    intro h0
    exfalso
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
    split
    · rename_i hbt
      step as ⟨ r, hr ⟩
      rw [hr]
      constructor
      · intro hall; exact ⟨h0, by rw [el]; exact hb.mp hbt, fun j hj h1 => hall j hj h1⟩
      · rintro ⟨_, _, hall⟩; exact fun j hj h1 => hall j hj h1
    · rename_i hbt
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists, not_and]
      intro _ hs _
      exact hbt (hb.mpr (by rw [← el]; exact hs))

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

/-- `may_replace`: an extension, or a longer branch the root signed. -/
@[step]
theorem account.may_replace_spec (stored new common : U64) (byRoot : Bool) :
    account.may_replace stored new common byRoot ⦃ r => r = true ↔
      (stored.val ≤ common.val ∧ stored.val ≤ new.val) ∨
        (common.val < stored.val ∧ byRoot = true ∧ common.val < new.val ∧
          stored.val < new.val) ⦄ := by
  unfold account.may_replace
  split
  · rename_i h
    have h' : stored.val ≤ common.val := by scalar_tac
    rw [WP.spec_ok]; simp only [decide_eq_true_eq]
    constructor
    · intro hn; left; exact ⟨h', by scalar_tac⟩
    · rintro (⟨_, hn⟩ | ⟨hc, _⟩)
      · scalar_tac
      · omega
  · rename_i h
    have h' : common.val < stored.val := by scalar_tac
    split
    · rename_i hr
      split
      · rename_i hcn
        rw [WP.spec_ok]; simp only [decide_eq_true_eq]
        constructor
        · intro hn; right; exact ⟨h', hr, by scalar_tac, by scalar_tac⟩
        · rintro (⟨hc, _⟩ | ⟨_, _, _, hn⟩)
          · omega
          · scalar_tac
      · rename_i hcn
        rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_or, not_and]
        exact ⟨fun hc => by omega, fun _ _ hc => absurd (by scalar_tac) hcn⟩
    · rename_i hr
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_or, not_and]
      exact ⟨fun hc => by omega, fun _ hb => absurd hb (by simpa using hr)⟩

/-- What a box holds never gets shorter, and changes branch only for the root. -/
theorem account.may_replace_never_back (stored new common : U64) (byRoot : Bool) :
    account.may_replace stored new common byRoot ⦃ r => r = true →
      stored.val ≤ new.val ∧ (common.val < stored.val → byRoot = true) ⦄ := by
  apply WP.spec_mono (account.may_replace_spec stored new common byRoot)
  intro r hr h
  rcases hr.mp h with ⟨h1, h2⟩ | ⟨h1, h2, _, h4⟩
  · exact ⟨h2, fun h => by omega⟩
  · exact ⟨by omega, fun _ => h2⟩

end StorageCore
