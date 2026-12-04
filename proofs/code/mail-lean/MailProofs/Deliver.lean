import MailProofs.Names
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

/-!
The rest of `core/mail/core`'s address and directory functions, on the Rust:

* `address.kind_spec`: an address classed as a username has no dot, one classed as an alias has
  one (the model's `HasDot` split).
* `address.lower_spec`: `lower` is ASCII lowercasing, byte for byte.
* `directory.deliver_spec`: mail goes to `k` only as the model's `Delivers` says: the lowered
  address, with no dot, is a name of `k`; or, with a dot, an alias of `k` that is on.
* `directory.well_kept_spec`: `well_kept` true means the directory has the model's `Inv` shape:
  names dotless and each once, aliases with dots and each once.
-/

namespace MailCore

theorem address.kind_spec (s : Slice U8) :
    address.kind s ⦃ k => (k = .Username → 46 ∉ bv s) ∧ (k = .Alias → 46 ∈ bv s) ⦄ := by
  unfold address.kind
  step with address.username_ok_no_dot as ⟨ b, hb ⟩
  split
  · simp only [WP.spec_ok, reduceCtorEq, false_implies, and_true]
    exact fun _ => hb ‹_›
  · step with address.alias_ok_dot as ⟨ c, hc ⟩
    split
    · simp only [WP.spec_ok, reduceCtorEq, false_implies, true_and]
      exact fun _ => hc ‹_›
    · simp

def lowerNat (b : ℕ) : ℕ := if 65 ≤ b ∧ b ≤ 90 then b + 32 else b

@[step]
theorem address.lower_byte_spec (b : U8) : address.lower_byte b ⦃ r => r.val = lowerNat b.val ⦄ := by
  unfold address.lower_byte lowerNat
  split
  · split
    · step as ⟨ r, hr ⟩
      rw [hr]; split <;> scalar_tac
    · simp only [WP.spec_ok]; split <;> scalar_tac
  · simp only [WP.spec_ok]; split <;> scalar_tac

@[step]
theorem address.lower_loop_spec (s : Slice U8) (v : alloc.vec.Vec U8) (i : Usize)
    (hi : i.val ≤ s.length) (hv : v.length = i.val) :
    address.lower_loop s v i ⦃ w =>
      w.val.map (·.val) = v.val.map (·.val) ++ ((bv s).drop i.val).map lowerNat ⦄ := by
  unfold address.lower_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    step as ⟨ y, hy ⟩
    step as ⟨ v1, hv1 ⟩
    step as ⟨ j, hj ⟩
    apply WP.spec_mono (address.lower_loop_spec s v1 j (by scalar_tac) (by simp [hv1, hv, hj]))
    intro w hw
    rw [hw, hv1, hj]
    have hd : (bv s).drop i.val = x.val :: (bv s).drop (i.val + 1) := by
      rw [List.drop_eq_getElem_cons (by simp; scalar_tac)]
      simp [bv, hx]
    rw [hd]
    simp [hy]
  · have : (bv s).drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by s.length - i.val
decreasing_by all_goals scalar_decr_tac

theorem address.lower_spec (s : Slice U8) :
    address.lower s ⦃ w => w.val.map (·.val) = (bv s).map lowerNat ⦄ := by
  unfold address.lower
  apply WP.spec_mono (address.lower_loop_spec s (alloc.vec.Vec.new U8) 0#usize (by simp) (by simp))
  intro w hw
  simpa using hw

/-- The model's `Delivers`, on the Rust's directory: `w` with no dot is a name of `k`; with a
dot, an alias of `k` that is on. -/
def Delivers (d : directory.Directory) (w : List U8) (k : Key) : Prop :=
  (46 ∉ w.map (·.val) ∧ ∃ n ∈ d.names.val, n.name.val = w ∧ n.account = k) ∨
  (46 ∈ w.map (·.val) ∧ ∃ a ∈ d.aliases.val, a.name.val = w ∧ a.account = k ∧ a.on = true)

theorem directory.deliver_spec (d : directory.Directory) (t : Slice U8) :
    directory.deliver d t ⦃ r => ∀ k, r = some k →
      ∃ w : List U8, w.map (·.val) = (bv t).map lowerNat ∧ Delivers d w k ⦄ := by
  unfold directory.deliver directory.name_at directory.alias_at
  step with address.lower_spec as ⟨ s, hs ⟩
  step with address.kind_spec as ⟨ c, hc1, hc2 ⟩
  have hbv : bv (alloc.vec.Vec.deref s) = s.val.map (·.val) := by simp [bv]
  split
  · step as ⟨ o, ho ⟩
    rcases o with _ | i
    · simp
    · obtain ⟨hi, he⟩ := ho
      have hi' : i.val < d.names.length := by simpa [alloc.vec.Vec.deref, Slice.length] using hi
      step as ⟨ n, hn ⟩
      intro k hk
      simp at hk
      subst hk
      refine ⟨s.val, hs, Or.inl ⟨?_, n, ?_, ?_, rfl⟩⟩
      · rw [← hbv]; exact hc1 rfl
      · rw [hn]; exact List.getElem_mem (by simpa using hi)
      · rw [hn]; simpa using he
  · step as ⟨ o, ho ⟩
    rcases o with _ | j
    · simp
    · obtain ⟨hj, he⟩ := ho
      have hj' : j.val < d.aliases.length := by simpa [alloc.vec.Vec.deref, Slice.length] using hj
      step as ⟨ a, ha ⟩
      split
      · rw [WP.spec_ok]
        intro k hk
        simp at hk
        subst hk
        refine ⟨s.val, hs, Or.inr ⟨?_, a, ?_, ?_, rfl, ‹_›⟩⟩
        · rw [← hbv]; exact hc2 rfl
        · rw [ha]; exact List.getElem_mem (by simpa using hj)
        · rw [ha]; simpa using he
      · simp
  · simp

@[step]
theorem directory.alias_seen_before_loop_spec (l : Slice directory.Alias) (i j : Usize)
    (hi : i.val < l.length) (hj : j.val ≤ i.val) :
    directory.alias_seen_before_loop l i j ⦃ r => r = false →
      ∀ m (h : m < i.val), j.val ≤ m →
        (l.val[m]'(by scalar_tac)).name.val ≠ (l.val[i.val]'(by scalar_tac)).name.val ⦄ := by
  unfold directory.alias_seen_before_loop
  split
  · step as ⟨ n, hn ⟩
    step as ⟨ n1, hn1 ⟩
    step as ⟨ b, hb ⟩
    split
    · simp
    · step as ⟨ j1, hj1 ⟩
      apply WP.spec_mono (directory.alias_seen_before_loop_spec l i j1 hi (by scalar_tac))
      intro r hr hf m hm hjm
      rcases Nat.lt_or_ge m (j.val + 1) with h | h
      · have : m = j.val := by omega
        subst this
        intro he
        exact ‹¬ b = true› (hb.2 (by simpa [hn, hn1] using he))
      · exact hr hf m hm (by omega)
  · simp only [WP.spec_ok]; intro _ m hm hjm; scalar_tac
termination_by i.val - j.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem directory.well_kept_loop_spec (v : alloc.vec.Vec directory.Alias) (i : Usize)
    (hi : i.val ≤ v.length) :
    directory.well_kept_loop v i ⦃ r => r = true →
      ∀ k (hk : k < v.length), i.val ≤ k → 46 ∈ bv (alloc.vec.Vec.deref v.val[k].name) ∧
        ∀ m (h : m < k), (v.val[m]'(by scalar_tac)).name.val ≠ v.val[k].name.val ⦄ := by
  unfold directory.well_kept_loop directory.alias_seen_before
  simp only []
  split
  · step as ⟨ a, ha ⟩
    step with address.alias_ok_dot as ⟨ b, hb ⟩
    split
    · have hil : i.val < (alloc.vec.Vec.deref v).length := by
        have h : i.val < v.length := by scalar_tac
        simpa [alloc.vec.Vec.deref, Slice.from_val] using h
      step as ⟨ c, hc ⟩
      split
      · simp
      · step as ⟨ i2, hi2 ⟩
        apply WP.spec_mono (directory.well_kept_loop_spec v i2 (by scalar_tac))
        intro r hr hok k hk hik
        rcases Nat.lt_or_ge k (i.val + 1) with h | h
        · have : k = i.val := by omega
          subst this
          refine ⟨by rw [← ha]; exact hb ‹_›, fun m hm => ?_⟩
          have := hc (by simpa using ‹¬ c = true›) m hm (Nat.zero_le _)
          simpa [alloc.vec.Vec.deref] using this
        · exact hr hok k hk (by omega)
    · simp
  · simp only [WP.spec_ok]; intro _ k hk hik; scalar_tac
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem directory.passed_spec (r : core.result.Result Unit directory.Refused) :
    directory.passed r ⦃ b => b = true ↔ r = .Ok () ⦄ := by
  unfold directory.passed
  split <;> simp

/-- `well_kept`: the model's `Inv` shape. -/
theorem directory.well_kept_spec (d : directory.Directory) :
    directory.well_kept d ⦃ r => r = true →
      Dotless d.names.val ∧ Once d.names.val ∧
      (∀ a ∈ d.aliases.val, 46 ∈ a.name.val.map (·.val)) ∧
      (∀ i j (hi : i < d.aliases.length) (hj : j < d.aliases.length), i ≠ j →
        d.aliases.val[i].name.val ≠ d.aliases.val[j].name.val) ⦄ := by
  unfold directory.well_kept directory.names_shaped directory.names_once
  step as ⟨ r, hr ⟩
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ r1, hr1 ⟩
    step as ⟨ b1, hb1 ⟩
    split
    · step as ⟨ r2, hr2 ⟩
      have h2 := hr2 ‹_›
      have e1 := hb.1 ‹_›
      have e2 := hb1.1 ‹_›
      refine ⟨?_, ?_, ?_, ?_⟩
      · intro n hn
        obtain ⟨j, hj, rfl⟩ := List.mem_iff_getElem.1 hn
        simpa using hr e1 j (by simpa using hj) (Nat.zero_le _)
      · intro i j hi hj hij
        rcases Nat.lt_or_gt_of_ne hij with h | h
        · simpa using hr1 e2 j (by simpa using hj) (Nat.zero_le _) i h
        · intro he
          apply hr1 e2 i (by simpa using hi) (Nat.zero_le _) j h
          simpa using he.symm
      · intro a ha
        obtain ⟨j, hj, rfl⟩ := List.mem_iff_getElem.1 ha
        simpa [bv] using (h2 j hj (Nat.zero_le _)).1
      · intro i j hi hj hij
        rcases Nat.lt_or_gt_of_ne hij with h | h
        · exact fun he => (h2 j hj (Nat.zero_le _)).2 i h he
        · exact fun he => (h2 i hi (Nat.zero_le _)).2 j h he.symm
    · simp
  · simp

theorem stream.pieces_for_spec (size : U64) :
    stream.pieces_for size ⦃ r => r.val = if size.val = 0 then 1 else (size.val - 1) / 1048576 + 1 ⦄ := by
  unfold stream.pieces_for stream.PIECE
  split
  · simp_all
  · step*
    simp_all

theorem stream.fits_spec (size : U64) : stream.fits size ⦃ r => r = true ↔ size.val ≤ 26214400 ⦄ := by
  unfold stream.fits stream.MOST
  step*

theorem stream.start_spec : stream.start ⦃ s => s.next.val = 0 ∧ s.done = false ⦄ := by
  unfold stream.start
  simp

theorem directory.new_directory_spec :
    directory.new_directory ⦃ d => d.names.val = [] ∧ d.aliases.val = [] ⦄ := by
  unfold directory.new_directory
  simp

end MailCore
