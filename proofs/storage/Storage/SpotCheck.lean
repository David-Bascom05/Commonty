import Storage.Basic

/-!
Property 12: a box missing part of its pieces passes `N` random checks only with a small
probability.

A box should hold `T` pieces (or piece leaves; see README.md, finding 5, on what a check must ask). It
still holds the set `held`. Each check names one of the `T` uniformly at random, independently
(with replacement); the box passes a check when it holds what is named. The `N` checks together
are a uniformly random function `Fin N → Fin T`.

* `pass_count`: exactly `held.card ^ N` of the `T ^ N` equally likely check sequences pass.
* `pass_probability`: the probability of passing all `N` is `(1 - p) ^ N`, `p` the fraction lost.
* `pass_probability_le_exp`: it is at most `exp (-p * N)`.
* `digest_only_box_passes`: if a check could be answered from a fingerprint alone, a box that
  kept only fingerprints would pass every check.
-/

open Finset

namespace Storage.SpotCheck

/-- The check sequences the box passes. -/
def passing (T N : ℕ) (held : Finset (Fin T)) : Finset (Fin N → Fin T) :=
  univ.filter fun c => ∀ j, c j ∈ held

theorem passing_eq_piFinset (T N : ℕ) (held : Finset (Fin T)) :
    passing T N held = Fintype.piFinset (fun _ : Fin N => held) := by
  ext c; simp [passing, Fintype.mem_piFinset]

theorem pass_count (T N : ℕ) (held : Finset (Fin T)) :
    (passing T N held).card = held.card ^ N := by
  rw [passing_eq_piFinset, Fintype.card_piFinset_const]

theorem total_count (T N : ℕ) : Fintype.card (Fin N → Fin T) = T ^ N := by simp

/-- The probability of passing all `N` checks: passing sequences over all sequences. -/
noncomputable def passProb (T N : ℕ) (held : Finset (Fin T)) : ℝ :=
  ((passing T N held).card : ℝ) / (Fintype.card (Fin N → Fin T) : ℝ)

/-- The fraction of pieces lost. -/
noncomputable def lostFraction (T : ℕ) (held : Finset (Fin T)) : ℝ :=
  ((T - held.card : ℕ) : ℝ) / T

theorem pass_probability (T N : ℕ) (hT : 0 < T) (held : Finset (Fin T)) :
    passProb T N held = (1 - lostFraction T held) ^ N := by
  have hle : held.card ≤ T := by simpa using card_le_univ held
  have hTr : (T : ℝ) ≠ 0 := by exact_mod_cast hT.ne'
  unfold passProb lostFraction
  rw [pass_count, total_count, Nat.cast_pow, Nat.cast_pow, Nat.cast_sub hle, ← div_pow]
  congr 1
  field_simp
  ring

theorem lostFraction_nonneg (T : ℕ) (held : Finset (Fin T)) : 0 ≤ lostFraction T held := by
  unfold lostFraction; positivity

theorem lostFraction_le_one (T : ℕ) (held : Finset (Fin T)) : lostFraction T held ≤ 1 := by
  unfold lostFraction
  rcases Nat.eq_zero_or_pos T with rfl | hT
  · simp
  · rw [div_le_one (by exact_mod_cast hT)]
    exact_mod_cast Nat.sub_le _ _

/-- Property 12: a box that lost a fraction `p` passes `N` checks with probability at most
`exp (-p * N)`. With `p = 0.1` and `N = 50`, that is under 0.7 %. -/
theorem pass_probability_le_exp (T N : ℕ) (hT : 0 < T) (held : Finset (Fin T)) :
    passProb T N held ≤ Real.exp (-(lostFraction T held) * N) := by
  rw [pass_probability T N hT held]
  have h0 : 0 ≤ 1 - lostFraction T held := by linarith [lostFraction_le_one T held]
  have h1 : 1 - lostFraction T held ≤ Real.exp (-(lostFraction T held)) :=
    Real.one_sub_le_exp_neg _
  calc (1 - lostFraction T held) ^ N ≤ Real.exp (-(lostFraction T held)) ^ N :=
        pow_le_pow_left₀ h0 h1 N
    _ = Real.exp (-(lostFraction T held) * N) := by rw [← Real.exp_nat_mul]; ring_nf

/-- A box that lost nothing always passes. -/
theorem full_box_passes (T N : ℕ) (hT : 0 < T) :
    passProb T N univ = 1 := by
  rw [pass_probability T N hT]
  simp [lostFraction]

/-! ### What a check must ask -/

/-- A check that is answered with a piece's fingerprint and compared with the fingerprint in the
signed sibling list can be passed by a box that threw the pieces away and kept the
fingerprints: here every challenge is answered correctly. -/
theorem digest_only_box_passes {Piece Digest : Type*} [DecidableEq Digest] (T : ℕ)
    (hash : Piece → Digest) (pieces : Fin T → Piece) :
    let kept : Fin T → Digest := fun i => hash (pieces i)
    let answer : Fin T → Digest := kept
    ∀ i, answer i = hash (pieces i) := by
  intro kept answer i; rfl

end Storage.SpotCheck
