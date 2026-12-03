import AccountsProofs.Username
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace AccountsCore

/-- ⌈a / b⌉, as the model's `Accounts.Limits.ceilDiv`. -/
def ceilN (a b : ℕ) : ℕ := (a + b - 1) / b

theorem ceilN_of_bounds {a b q : ℕ} (h1 : a ≤ q * b) (h2 : q * b < a + b) : ceilN a b = q := by
  unfold ceilN
  apply Nat.div_eq_of_lt_le
  · rw [Nat.mul_comm] at *; omega
  · rw [Nat.succ_mul]; omega

theorem ceilN_bounds {a b : ℕ} (hb : 0 < b) : a ≤ ceilN a b * b ∧ ceilN a b * b < a + b := by
  unfold ceilN
  have h1 := Nat.div_add_mod (a + b - 1) b
  have h2 := Nat.mod_lt (a + b - 1) hb
  rw [Nat.mul_comm]
  generalize b * ((a + b - 1) / b) = X at *
  omega

/-- `ceil_div`: none for a zero divisor, else ⌈a / b⌉. -/
@[step]
theorem usage.ceil_div_spec (a b : U64) :
    usage.ceil_div a b ⦃ r => (r = none ↔ b.val = 0) ∧
      ∀ q, r = some q → q.val = ceilN a.val b.val ⦄ := by
  unfold usage.ceil_div
  split
  · rename_i hb
    rw [WP.spec_ok]; simp only [true_iff, reduceCtorEq, false_imp_iff, implies_true, and_true]
    scalar_tac
  · rename_i hb
    have hb0 : 0 < b.val := by scalar_tac
    step as ⟨ d, hd ⟩
    step as ⟨ r, hr ⟩
    have h1 := Nat.div_add_mod a.val b.val
    have h2 := Nat.mod_lt a.val hb0
    split
    · rename_i hr0
      rw [WP.spec_ok]
      simp only [reduceCtorEq, false_iff, Option.some.injEq, forall_eq']
      refine ⟨by scalar_tac, ?_⟩
      have hr0' : a.val % b.val = 0 := by scalar_tac
      rw [hd]
      apply (ceilN_of_bounds _ _).symm <;> rw [Nat.mul_comm] <;>
        generalize b.val * (a.val / b.val) = X at * <;> omega
    · rename_i hr0
      have hr0' : a.val % b.val ≠ 0 := by scalar_tac
      have hb2 : 2 ≤ b.val := by
        rcases Nat.lt_or_ge b.val 2 with h | h
        · have : b.val = 1 := by omega
          rw [this, Nat.mod_one] at hr0'; exact absurd rfl hr0'
        · exact h
      have hle : a.val / b.val ≤ a.val / 2 := Nat.div_le_div_left hb2 (by omega)
      step as ⟨ q, hq ⟩
      simp only [reduceCtorEq, false_iff, Option.some.injEq, forall_eq']
      refine ⟨by scalar_tac, ?_⟩
      rw [hq, hd]
      apply (ceilN_of_bounds _ _).symm <;> rw [Nat.add_mul, Nat.one_mul, Nat.mul_comm] <;>
        generalize b.val * (a.val / b.val) = X at * <;> omega


/-- `stored`: k + m pieces of ⌈len / k⌉ bytes, when that fits in a u64; none for k = 0. -/
@[step]
theorem usage.stored_spec (len k m : U64) :
    usage.stored len k m ⦃ r =>
      (r = none ↔ (k.val = 0 ∨ U64.max < k.val + m.val ∨
        U64.max < ceilN len.val k.val * (k.val + m.val))) ∧
      ∀ s, r = some s → s.val = ceilN len.val k.val * (k.val + m.val) ⦄ := by
  unfold usage.stored
  simp only [lift, bind_ok]
  have h := U64.checked_add_bv_spec k m
  split at h <;> rename_i n heq <;> rw [heq] <;> simp only []
  · obtain ⟨hle, hn, -⟩ := h
    step as ⟨ o, ho1, ho2 ⟩
    cases o with
    | none =>
      try rw [WP.spec_ok]
      simp only [true_iff, reduceCtorEq, false_imp_iff, implies_true, and_true]
      exact Or.inl (ho1.1 rfl)
    | some p =>
      have hpv := ho2 p rfl
      have hk : k.val ≠ 0 := fun h0 => by cases ho1.2 h0
      have hm := U64.checked_mul_bv_spec p n
      try rw [WP.spec_ok]
      split at hm <;> rename_i c hc <;> rw [hc]
      · obtain ⟨hle2, hc2, -⟩ := hm
        simp only [reduceCtorEq, false_iff, Option.some.injEq, forall_eq']
        rw [hpv, hn] at hc2 hle2
        refine ⟨by omega, hc2⟩
      · simp only [true_iff, reduceCtorEq, false_imp_iff, implies_true, and_true]
        rw [hpv, hn] at hm
        exact Or.inr (Or.inr hm)
  · rw [WP.spec_ok]
    simp only [true_iff, reduceCtorEq, false_imp_iff, implies_true, and_true]
    exact Or.inr (Or.inl h)

/-- `limit`: the larger of what was granted and what the boxes give. -/
@[step]
theorem usage.limit_spec (granted contributed : U64) :
    usage.limit granted contributed ⦃ r => r.val = max granted.val contributed.val ⦄ := by
  unfold usage.limit
  split <;> rw [WP.spec_ok] <;> scalar_tac

/-- `capacity`: ⌊limit / (k + m)⌋ · k file bytes, never more than the limit; none exactly when
k = 0 or k + m overflows. -/
@[step]
theorem usage.capacity_spec (limit k m : U64) :
    usage.capacity limit k m ⦃ r =>
      (r = none ↔ (k.val = 0 ∨ U64.max < k.val + m.val)) ∧
      ∀ c, r = some c → c.val = limit.val / (k.val + m.val) * k.val ∧ c.val ≤ limit.val ⦄ := by
  unfold usage.capacity
  simp only [lift, bind_ok]
  have h := U64.checked_add_bv_spec k m
  split at h <;> rename_i n heq <;> rw [heq] <;> simp only []
  · obtain ⟨hle, hn, -⟩ := h
    split
    · rw [WP.spec_ok]
      simp only [true_iff, reduceCtorEq, false_imp_iff, implies_true, and_true]
      left; scalar_tac
    · rename_i hk
      have hk0 : 0 < k.val := by scalar_tac
      step as ⟨ i, hi ⟩
      have hb1 : i.val * k.val ≤ i.val * n.val := Nat.mul_le_mul_left _ (by omega)
      have hb2 : i.val * n.val ≤ limit.val := by rw [hi]; exact Nat.div_mul_le_self _ _
      have hm := U64.checked_mul_bv_spec i k
      try rw [WP.spec_ok]
      split at hm <;> rename_i c hc <;> rw [hc]
      · obtain ⟨-, hc2, -⟩ := hm
        simp only [reduceCtorEq, false_iff, Option.some.injEq, forall_eq']
        refine ⟨by omega, ?_, ?_⟩
        · rw [hc2, hi, hn]
        · omega
      · exfalso; have := limit.hBounds; scalar_tac
  · rw [WP.spec_ok]
    simp only [true_iff, reduceCtorEq, false_imp_iff, implies_true, and_true]
    exact Or.inr h

/-- `charge`: the new usage exactly when it stays within the limit. -/
@[step]
theorem usage.charge_spec (used limit add : U64) :
    usage.charge used limit add ⦃ r =>
      (r = none ↔ limit.val < used.val + add.val) ∧
      ∀ t, r = some t → t.val = used.val + add.val ∧ t.val ≤ limit.val ⦄ := by
  unfold usage.charge
  simp only [lift, bind_ok]
  have h := U64.checked_add_bv_spec used add
  split at h <;> rename_i t heq <;> rw [heq] <;> simp only []
  · obtain ⟨hle, ht, -⟩ := h
    split
    · rw [WP.spec_ok]
      simp only [reduceCtorEq, false_iff, Option.some.injEq, forall_eq']
      refine ⟨by scalar_tac, by scalar_tac, by scalar_tac⟩
    · rw [WP.spec_ok]
      simp only [true_iff, reduceCtorEq, false_imp_iff, implies_true, and_true]
      scalar_tac
  · rw [WP.spec_ok]
    simp only [true_iff, reduceCtorEq, false_imp_iff, implies_true, and_true]
    have := limit.hBounds; scalar_tac

/-- `release`: usage less what was freed, never below zero. -/
@[step]
theorem usage.release_spec (used freed : U64) :
    usage.release used freed ⦃ r => r.val = used.val - freed.val ⦄ := by
  unfold usage.release
  split
  · rw [WP.spec_ok]; scalar_tac
  · step as ⟨ r, hr ⟩; scalar_tac


/-- Every member's share fits its limit. -/
def FitsUpTo (used limits : Slice U64) (share : U64) (n : ℕ) : Prop :=
  ∀ j (h : j < used.length), j < n → ∃ h' : j < limits.length,
    used.val[j].val + share.val ≤ limits.val[j].val

@[step]
theorem usage.all_fit_loop_spec (used limits : Slice U64) (share : U64) (i : Usize)
    (hi : i.val ≤ used.length) (hpre : FitsUpTo used limits share i.val) :
    usage.all_fit_loop used limits share i ⦃ r =>
      r = true ↔ FitsUpTo used limits share used.length ⦄ := by
  unfold usage.all_fit_loop
  simp only []
  split
  · split
    · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
      intro h
      obtain ⟨h', -⟩ := h i.val (by scalar_tac) (by scalar_tac)
      scalar_tac
    · step as ⟨ x, hx ⟩
      step as ⟨ y, hy ⟩
      step as ⟨ o, ho1, ho2 ⟩
      cases o with
      | none =>
        try rw [WP.spec_ok]
        simp only [Bool.false_eq_true, false_iff]
        intro h
        obtain ⟨h', hf⟩ := h i.val (by scalar_tac) (by scalar_tac)
        have := ho1.1 rfl
        rw [hx, hy] at this
        omega
      | some t =>
        have hle := (ho2 t rfl)
        step as ⟨ i5, hi5 ⟩
        step
        all_goals first
          | scalar_tac
          | (intro j hj hji
             rcases Nat.lt_or_ge j i.val with h | h
             · exact hpre j hj h
             · have : j = i.val := by scalar_tac
               subst this
               refine ⟨by scalar_tac, ?_⟩
               have := hle.1 ▸ hle.2
               rw [hx, hy] at this; exact this)
  · rw [WP.spec_ok]; simp only [true_iff]
    have : i.val = used.length := by scalar_tac
    rw [← this]; exact hpre
termination_by used.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `all_fit`: every member (paired by position with a limit) has room for its share. -/
@[step]
theorem usage.all_fit_spec (used limits : Slice U64) (share : U64) :
    usage.all_fit used limits share ⦃ r => r = true ↔ FitsUpTo used limits share used.length ⦄ := by
  unfold usage.all_fit
  step <;> first | scalar_tac | (intro j _ h; simp at h)

def addOne (share : U64) (x : U64) : ℕ := min (x.val + share.val) U64.max

theorem u64_max_val' : (core.num.U64.MAX).val = U64.max := by
  simp [core.num.U64.MAX]; simp [U64.rMax, U64.max, U64.numBits]

@[step]
theorem usage.add_each_loop_spec (used : Slice U64) (share : U64) (v : alloc.vec.Vec U64)
    (i : Usize) (hi : i.val ≤ used.length)
    (hv : v.val.map (·.val) = (used.val.take i.val).map (addOne share)) :
    usage.add_each_loop used share v i ⦃ r =>
      r.val.map (·.val) = used.val.map (addOne share) ⦄ := by
  unfold usage.add_each_loop
  simp only [lift, bind_ok]
  split
  · step as ⟨ x, hx ⟩
    have hvl : v.length = i.val := by
      have := congrArg List.length hv; simp at this; simp [alloc.vec.Vec.length, this]; scalar_tac
    have hpush : v.length < Usize.max := by have := used.property; scalar_tac
    have htake : (used.val.take (i.val + 1)).map (addOne share) =
        (used.val.take i.val).map (addOne share) ++ [addOne share x] := by
      rw [hx, List.take_succ_eq_append_getElem (by scalar_tac), List.map_append]; rfl
    have h := U64.checked_add_bv_spec x share
    split at h <;> rename_i t heq <;> rw [heq] <;> simp only []
    · obtain ⟨hle, ht, -⟩ := h
      have ht' : t.val = addOne share x := by unfold addOne; omega
      step as ⟨ v1, hv1 ⟩
      step as ⟨ i3, hi3 ⟩
      step
      all_goals first | scalar_tac |
        (rw [hv1, hi3, htake, List.map_append, hv]
         simp only [List.map_cons, List.map_nil, ht'])
    · have hmax : (core.num.U64.MAX).val = addOne share x := by
        rw [u64_max_val']; unfold addOne; omega
      step as ⟨ v1, hv1 ⟩
      step as ⟨ i3, hi3 ⟩
      step
      all_goals first | scalar_tac |
        (rw [hv1, hi3, htake, List.map_append, hv]
         simp only [List.map_cons, List.map_nil, hmax])
  · rw [WP.spec_ok]
    have : used.val.take i.val = used.val := by simp; scalar_tac
    rw [hv, this]
termination_by used.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `add_each`: every usage plus the share, saturating at `u64::MAX`. -/
@[step]
theorem usage.add_each_spec (used : Slice U64) (share : U64) :
    usage.add_each used share ⦃ r => r.val.map (·.val) = used.val.map (addOne share) ⦄ := by
  unfold usage.add_each
  step <;> first | assumption | simp


/-- `charge_shared`: a shared organisation stores `add` more. With `n` counting members and
share = ⌈add / n⌉: refused exactly when the lists differ in length, there is nobody, or some
member's share does not fit; otherwise each usage grows by the share, stays within its limit,
and the shares together cover `add`. -/
theorem usage.charge_shared_spec (used limits : Slice U64) (add : U64) :
    usage.charge_shared used limits add ⦃ r =>
      (r = none ↔ (used.length ≠ limits.length ∨ used.length = 0 ∨
        ¬ ∀ j (h : j < used.length) (h' : j < limits.length),
          used.val[j].val + ceilN add.val used.length ≤ limits.val[j].val)) ∧
      ∀ v, r = some v → v.val.length = used.length ∧
        add.val ≤ used.length * ceilN add.val used.length ∧
        ∀ j (h : j < v.val.length) (hu : j < used.length) (hl : j < limits.length),
          v.val[j].val = used.val[j].val + ceilN add.val used.length ∧
          v.val[j].val ≤ limits.val[j].val ⦄ := by
  unfold usage.charge_shared
  simp only [lift, bind_ok]
  split
  · rename_i hne
    rw [WP.spec_ok]
    simp only [true_iff, reduceCtorEq, false_imp_iff, implies_true, and_true]
    left; scalar_tac
  · rename_i heq
    have hlen : used.length = limits.length := by scalar_tac
    have hc : (UScalar.cast .U64 used.len).val = used.length := by
      have := used.property; have := Usize.bounds_eq
      rw [UScalar.cast_val_mod_pow_of_inBounds_eq] <;> scalar_tac
    step as ⟨ o, ho1, ho2 ⟩
    cases o with
    | none =>
      try rw [WP.spec_ok]
      simp only [true_iff, reduceCtorEq, false_imp_iff, implies_true, and_true]
      right; left; rw [← hc]; exact ho1.1 rfl
    | some sh =>
      have hsh := ho2 sh rfl
      rw [hc] at hsh
      have hn : used.length ≠ 0 := fun h0 => by
        have := ho1.2 (by rw [hc]; exact h0); cases this
      step as ⟨ b, hb ⟩
      split
      · rename_i hbt
        have hfit := hb.1 hbt
        step as ⟨ v, hv ⟩
        simp only [reduceCtorEq, false_iff, Option.some.injEq, forall_eq', not_or, not_not]
        have hvlen : v.val.length = used.length := by
          have := congrArg List.length hv; simpa using this
        have hcov := (ceilN_bounds (a := add.val) (Nat.pos_of_ne_zero hn)).1
        refine ⟨⟨by omega, hn, fun j h h' => ?_⟩, hvlen, by rw [Nat.mul_comm]; exact hcov, ?_⟩
        · obtain ⟨_, hf⟩ := hfit j h h
          rw [← hsh]; exact hf
        · intro j h hu hl
          obtain ⟨_, hf⟩ := hfit j hu hu
          have hvj : v.val[j].val = addOne sh used.val[j] := by
            have := congrArg (fun l => l[j]?) hv
            simp [h, hu] at this
            exact this
          have hlim := limits.val[j].hBounds
          rw [hvj, ← hsh]
          unfold addOne
          constructor <;> scalar_tac
      · rename_i hbf
        rw [WP.spec_ok]
        simp only [true_iff, reduceCtorEq, false_imp_iff, implies_true, and_true]
        right; right
        intro hall
        apply hbf; apply hb.2
        intro j h _
        refine ⟨by omega, ?_⟩
        rw [hsh]; exact hall j h (by omega)

end AccountsCore
