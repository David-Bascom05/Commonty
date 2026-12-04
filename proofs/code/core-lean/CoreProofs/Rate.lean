import CoreProofs.History
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

/-- Versions saved at `since` or later. -/
def CountSince (times : List U64) (since : ℕ) : ℕ :=
  (times.filter fun t => decide (since ≤ t.val)).length

@[step]
theorem history.count_since_loop_spec (times : Slice U64) (since n : U64) (i : Usize)
    (hi : i.val ≤ times.length) (hn : n.val ≤ i.val) :
    history.count_since_loop times since n i ⦃ r =>
      r.val = n.val + CountSince (times.val.drop i.val) since.val ⦄ := by
  unfold history.count_since_loop
  simp only []
  have hmax : times.length ≤ U64.max := by
    have := times.property; have := Usize.bounds_eq; scalar_tac
  split
  · step as ⟨ y, hy ⟩
    have hd : times.val.drop i.val = y :: times.val.drop (i.val + 1) := by
      rw [hy]; exact List.drop_eq_getElem_cons (by scalar_tac)
    split
    · rename_i hyx
      step as ⟨ n1, hn1 ⟩
      step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hn1, hi3, CountSince, CountSince, List.filter_cons]
      have : since.val ≤ y.val := by scalar_tac
      simp [this]; omega
    · rename_i hyx
      step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi3, CountSince, CountSince, List.filter_cons]
      have : ¬ since.val ≤ y.val := by scalar_tac
      simp [this]
  · have : times.val.drop i.val = [] := by simp; scalar_tac
    simp [this, CountSince]
termination_by times.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `count_since` counts the versions saved at `since` or later. -/
@[step]
theorem history.count_since_spec (times : Slice U64) (since : U64) :
    history.count_since times since ⦃ r => r.val = CountSince times.val since.val ⦄ := by
  unfold history.count_since
  step*
  simp_all

theorem history.LARGE_FILE_spec : history.LARGE_FILE ⦃ x => x.val = 8 * 1024 * 1024 ⦄ := by
  unfold history.LARGE_FILE
  step*

@[step]
theorem history.WEEK_spec : history.WEEK ⦃ x => x.val = 7 * 86400 ⦄ := by
  unfold history.WEEK history.DAY
  step*

@[step]
theorem history.RATE_WINDOW_spec : history.RATE_WINDOW ⦃ x => x.val = 13 * 7 * 86400 ⦄ := by
  unfold history.RATE_WINDOW
  step*

/-- A file changes often: at least one version a week over the last 13 weeks, counted exactly
(the products are in u128 and cannot overflow). -/
def ChangesOften (times : List U64) (now : ℕ) : Prop :=
  CountSince times (now - 13 * 7 * 86400) * (7 * 86400) ≥ 1 * (13 * 7 * 86400)

@[step]
theorem history.changes_often_spec (times : Slice U64) (now : U64) :
    history.changes_often times now ⦃ b => b = true ↔ ChangesOften times.val now.val ⦄ := by
  unfold history.changes_often
  step as ⟨ w, hw ⟩
  split
  · rename_i hgt
    step as ⟨ s, hs ⟩
    step as ⟨ c, hc ⟩
    step*
    unfold ChangesOften
    simp_all [history.OFTEN_PER_WEEK]
  · rename_i hle
    step as ⟨ c, hc ⟩
    have h0 : now.val - 13 * 7 * 86400 = 0 := by scalar_tac
    have hc' : c.val = CountSince times.val (now.val - 13 * 7 * 86400) := by
      rw [h0]; simpa using hc
    step*
    unfold ChangesOften
    rw [← hc']
    simp only [history.OFTEN_PER_WEEK] at *
    constructor <;> intro h <;> scalar_tac

/-- The default policy: thinned (`DEFAULT_THIN`) exactly for files of 8 MiB or more that change
often; every other file is kept forever. -/
theorem history.default_policy_spec (largest : U64) (times : Slice U64) (now : U64) :
    history.default_policy largest times now ⦃ p =>
      (largest.val ≥ 8 * 1024 * 1024 ∧ ChangesOften times.val now.val →
        ∃ a b : U64, p = history.Policy.Thin a b ∧ a.val = 30 * 86400 ∧ b.val = 365 * 86400) ∧
      (¬ (largest.val ≥ 8 * 1024 * 1024 ∧ ChangesOften times.val now.val) →
        p = history.Policy.Forever) ⦄ := by
  unfold history.default_policy
  step with history.LARGE_FILE_spec as ⟨ l, hl ⟩
  split
  · rename_i hge
    have hge' : largest.val ≥ 8 * 1024 * 1024 := by scalar_tac
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      have hc : ChangesOften times.val now.val := hb.mp hbt
      apply WP.spec_mono history.DEFAULT_THIN_spec
      intro p hp
      exact ⟨fun _ _ => hp, fun h => absurd ⟨hge', hc⟩ h⟩
    · rename_i hbf
      have hc : ¬ ChangesOften times.val now.val := fun h => hbf (hb.mpr h)
      rw [WP.spec_ok]
      exact ⟨fun _ h2 => absurd h2 hc, fun _ => rfl⟩
  · rename_i hlt
    have hlt' : ¬ largest.val ≥ 8 * 1024 * 1024 := by scalar_tac
    rw [WP.spec_ok]
    exact ⟨fun h1 _ => absurd h1 hlt', fun _ => rfl⟩

end StorageCore
