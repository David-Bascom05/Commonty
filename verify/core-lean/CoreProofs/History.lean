import CoreProofs.Order
open Aeneas Aeneas.Std Result

namespace StorageCore

/-- `b` is the newest of the first `n` times: latest time, ties to the later position. -/
def NewestUpTo (times : List U64) (n b : ℕ) : Prop :=
  b < n ∧ ∀ j < n, times[j]!.val ≤ times[b]!.val ∧ (times[j]!.val = times[b]!.val → j ≤ b)

@[step]
theorem history.newest_loop_spec (times : Slice U64) (best : Option Usize) (i : Usize)
    (hi : i.val ≤ times.length)
    (hbest : match best with
      | none => i.val = 0
      | some b => NewestUpTo times.val i.val b.val) :
    history.newest_loop times best i ⦃ r =>
      match r with
      | none => times.length = 0
      | some b => NewestUpTo times.val times.length b.val ⦄ := by
  unfold history.newest_loop
  simp only []
  split
  · have hlt : i.val < times.length := by scalar_tac
    have hx : times.val[i.val]! = times.val[i.val] := by simp [hlt]
    rcases best with _ | b
    · simp only []
      step as ⟨ i3, hi3 ⟩
      step
      · simp only [NewestUpTo, hi3]
        refine ⟨by omega, fun j hj => ?_⟩
        have : j = 0 := by omega
        subst this; simp_all
      · assumption
    · obtain ⟨hbi, hall⟩ := hbest
      simp only []
      step as ⟨ x, hxv ⟩
      step as ⟨ y, hyv ⟩
      have hy : times.val[b.val]! = y := by
        rw [hyv]; simp [List.getElem?_eq_getElem (by scalar_tac : b.val < times.val.length)]
      split
      · step as ⟨ i3, hi3 ⟩
        step
        · simp only [NewestUpTo, hi3]
          refine ⟨by omega, fun j hj => ?_⟩
          rcases Nat.lt_or_ge j i.val with hj' | hj'
          · have := hall j hj'
            rw [hx, ← hxv]; rw [hy] at this
            constructor
            · scalar_tac
            · intro _; omega
          · have : j = i.val := by omega
            subst this; simp
        · assumption
      · step as ⟨ i3, hi3 ⟩
        step
        · simp only [NewestUpTo, hi3]
          refine ⟨by omega, fun j hj => ?_⟩
          rcases Nat.lt_or_ge j i.val with hj' | hj'
          · exact hall j hj'
          · have : j = i.val := by omega
            subst this
            rw [hx, ← hxv, hy]
            constructor
            · scalar_tac
            · intro h; scalar_tac
        · assumption
  · have : i.val = times.length := by scalar_tac
    split at hbest <;> simp_all
termination_by times.length - i.val
decreasing_by all_goals (simp_all; try scalar_tac)

/-- `newest` picks the latest time, ties to the later position; none only for no versions. -/
@[step]
theorem history.newest_spec (times : Slice U64) :
    history.newest times ⦃ r =>
      match r with
      | none => times.length = 0
      | some b => NewestUpTo times.val times.length b.val ⦄ := by
  unfold history.newest
  step*

@[step]
theorem history.age_spec (now t : U64) :
    history.age now t ⦃ a => a.val = now.val - t.val ⦄ := by
  unfold history.age
  split
  · step*
  · simp; scalar_tac

@[step]
theorem history.tier_spec (a all_for daily_for : U64) :
    history.tier a all_for daily_for ⦃ _ => True ⦄ := by
  unfold history.tier; split <;> try split
  all_goals simp

@[step]
theorem history.bucket_spec (t : U64) (tier : U8) :
    history.bucket t tier ⦃ _ => True ⦄ := by
  unfold history.bucket
  simp only [history.DAY, history.MONTH]
  split <;> step*

@[step]
theorem history.newest_in_bucket_loop_spec (times : Slice U64) (now : U64) (i : Usize)
    (all_for daily_for : U64) (ti : U8) (bi : U64) (j : Usize)
    (hi : i.val < times.length) (hj : j.val ≤ times.length) :
    history.newest_in_bucket_loop times now i all_for daily_for ti bi j ⦃ _ => True ⦄ := by
  unfold history.newest_in_bucket_loop
  step*
  split
  · simp
  · split
    · by_cases hji : j > i
      · simp [hji]
      · simp only [hji, decide_false]
        step*
    · step*
termination_by times.length - j.val
decreasing_by all_goals (simp_all; try scalar_tac)

@[step]
theorem history.newest_in_bucket_spec (times : Slice U64) (now : U64) (i : Usize)
    (all_for daily_for : U64) (hi : i.val < times.length) :
    history.newest_in_bucket times now i all_for daily_for ⦃ _ => True ⦄ := by
  unfold history.newest_in_bucket
  step*

/-- The policy's window: Forever keeps all, Thin keeps every version younger than `all_for`,
KeepFor every version younger than `secs`. -/
def InWindow (policy : history.Policy) (now t : ℕ) : Prop :=
  match policy with
  | .Forever => True
  | .Thin all_for _ => now - t < all_for.val
  | .KeepFor secs => now - t < secs.val

/-- Why version `i` must stay: the caller pinned it, it is the newest, or it is in the window. -/
def MustStay (times : List U64) (must_keep : List Bool) (now : ℕ) (policy : history.Policy)
    (top : Option Usize) (i : ℕ) : Prop :=
  must_keep[i]? = some true ∨ top.map (·.val) = some i ∨ InWindow policy now times[i]!.val

@[step]
theorem history.thin_loop_spec (times : Slice U64) (must_keep : Slice Bool) (now : U64)
    (policy : history.Policy) (top : Option Usize) (keep : alloc.vec.Vec Bool) (i : Usize)
    (hi : i.val ≤ times.length) (hlen : keep.length = i.val)
    (hkeep : ∀ j < i.val, MustStay times.val must_keep.val now.val policy top j →
      keep.val[j]! = true) :
    history.thin_loop times must_keep now policy top keep i ⦃ r =>
      r.length = times.length ∧ ∀ j < times.length,
        MustStay times.val must_keep.val now.val policy top j → r.val[j]! = true ⦄ := by
  unfold history.thin_loop
  simp only []
  split
  · have hlt : i.val < times.length := by scalar_tac
    have htop : (match top with
          | none => ok false
          | some t => ok (decide (t = i))) ⦃ f => f = true ↔ top = some i ⦄ := by
      cases top <;> simp
    step with htop as ⟨ f0, hf0 ⟩
    have hforced :
        (if i < must_keep.len then do
            let b ← must_keep.index_usize i
            if b = true then ok true else ok f0
          else ok f0)
        ⦃ f => f = true ↔ (must_keep.val[i.val]? = some true ∨ top = some i) ⦄ := by
      split
      · step as ⟨ b, hb ⟩
        have : must_keep.val[i.val]? = some b := by
          rw [hb]; exact List.getElem?_eq_getElem (by scalar_tac)
        split <;> simp_all
      · have : must_keep.val[i.val]? = none := by simp; scalar_tac
        simp_all
    step with hforced as ⟨ forced, hf ⟩
    step as ⟨ t, ht ⟩
    step as ⟨ a, ha ⟩
    have hk : (match policy with
          | history.Policy.Forever => ok true
          | history.Policy.Thin all_for daily_for =>
            if forced = true then ok true
            else if a < all_for then ok true else history.newest_in_bucket times now i all_for daily_for
          | history.Policy.KeepFor secs => if forced = true then ok true else ok (decide (a < secs)))
        ⦃ k => (forced = true ∨ InWindow policy now.val t.val) → k = true ⦄ := by
      cases policy with
      | Forever => simp
      | Thin all_for daily_for =>
        dsimp only
        by_cases hfo : forced = true
        · simp [hfo]
        · by_cases haf : a < all_for
          · simp [hfo, haf]
          · simp only [hfo, haf, Bool.false_eq_true, ite_false]
            step*
            simp only [InWindow, false_or] at *
            scalar_tac
      | KeepFor secs =>
        dsimp only
        by_cases hfo : forced = true
        · simp [hfo]
        · simp only [hfo, Bool.false_eq_true, ite_false, InWindow, false_or]
          simp; scalar_tac
    step with hk as ⟨ k, hk' ⟩
    step as ⟨ keep1, hkeep1 ⟩
    step as ⟨ i4, hi4 ⟩
    step
    · simp [alloc.vec.Vec.length, hkeep1, hi4]; scalar_tac
    · intro j hj hms
      rw [hkeep1]
      rcases Nat.lt_or_ge j i.val with hji | hji
      · have := hkeep j hji hms
        simp only [List.getElem!_eq_getElem?_getD] at this ⊢
        rw [List.getElem?_append_left (by scalar_tac)]; exact this
      · have : j = i.val := by scalar_tac
        subst this
        have hkl : keep.val.length = i.val := hlen
        have hget : (keep.val ++ [k])[i.val]! = k := by
          rw [← hkl]; simp
        rw [hget]
        apply hk'
        rcases hms with h | h | h
        · left; exact hf.mpr (Or.inl h)
        · left; apply hf.mpr; right
          cases top with
          | none => simp at h
          | some b => simp at h; congr 1; exact UScalar.eq_of_val_eq h
        · right; rw [ht]; simpa [hlt] using h
    · exact ⟨‹_›, ‹_›⟩
  · have : i.val = times.length := by scalar_tac
    simp_all
termination_by times.length - i.val
decreasing_by all_goals (simp_all; try scalar_tac)

/-- Property 6 at the code level. `thin` returns one flag per version, and keeps every version
the caller pinned, every version in the policy's window (30 days by default), and a newest
version: one with the latest time (the later one on a tie). -/
theorem history.thin_keeps (times : Slice U64) (must_keep : Slice Bool) (now : U64)
    (policy : history.Policy) :
    history.thin times must_keep now policy ⦃ keep =>
      keep.length = times.length ∧
      (∀ i < times.length, must_keep.val[i]? = some true → keep.val[i]! = true) ∧
      (∀ i < times.length, InWindow policy now.val times.val[i]!.val → keep.val[i]! = true) ∧
      (0 < times.length → ∃ b, NewestUpTo times.val times.length b ∧ keep.val[b]! = true) ⦄ := by
  unfold history.thin
  step as ⟨ top, htop ⟩
  step as ⟨ keep, hlen, hkeep ⟩
  refine ⟨hlen, fun i hi h => hkeep i hi (Or.inl h),
    fun i hi h => hkeep i hi (Or.inr (Or.inr h)), fun hpos => ?_⟩
  cases top with
  | none =>
    have h0 : times.val.length = 0 := htop
    exact absurd hpos (by omega)
  | some b =>
    exact ⟨b.val, htop, hkeep b.val htop.1 (Or.inr (Or.inl rfl))⟩

/-- `MONTH` is 30 days and `DEFAULT_THIN` keeps every version for 30 days, then thins out to
365 days; neither overflows. -/
theorem history.MONTH_spec : history.MONTH ⦃ m => m.val = 30 * 86400 ⦄ := by
  unfold history.MONTH history.DAY
  step*

theorem history.DEFAULT_THIN_spec : history.DEFAULT_THIN ⦃ p => ∃ a b : U64,
    p = history.Policy.Thin a b ∧ a.val = 30 * 86400 ∧ b.val = 365 * 86400 ⦄ := by
  unfold history.DEFAULT_THIN history.DAY
  step*

end StorageCore
