import Mathlib

/-!
Password guesses (accounts.md, Signing in; `accounts-core`'s `guess.rs`). The Worker counts
every OPAQUE login it starts as a guess, and allows `free` of them in a row; after that each
guess locks the password for `lockFor spent`, an hour doubling, at most a week.

The adversary picks any attempt times (the Worker's clock: never going back).

* `no_guess_while_locked`: an attempt before the lock ends is not taken and changes nothing.
* `lock_after_free`: every guess from the `free`-th on locks for at least an hour.
* `at_most_free_per_hour`: of the guesses taken, any `free + 1` of them span at least an hour:
  at most `free` guesses in any window shorter than an hour, however the attempts are timed.
-/

namespace Accounts.Guess

def free : ℕ := 5
def lockSecs : ℕ := 60 * 60
def maxLock : ℕ := 7 * 24 * 60 * 60

structure G where
  spent : ℕ
  lockedUntil : ℕ

def fresh : G := ⟨0, 0⟩

def MayGuess (g : G) (t : ℕ) : Prop := g.lockedUntil ≤ t

instance (g : G) (t : ℕ) : Decidable (MayGuess g t) := by unfold MayGuess; infer_instance

/-- `guess::lock_for`. -/
def lockFor (spent : ℕ) : ℕ := if spent < free then 0 else min (lockSecs * 2 ^ (spent - free)) maxLock

/-- `guess::guessed`. -/
def guessed (g : G) (t : ℕ) : G :=
  ⟨g.spent + 1, if lockFor (g.spent + 1) = 0 then g.lockedUntil else t + lockFor (g.spent + 1)⟩

/-- The times at which attempts were taken as guesses, from state `g`. -/
def taken : G → List ℕ → List ℕ
  | _, [] => []
  | g, t :: ts => if MayGuess g t then t :: taken (guessed g t) ts else taken g ts

theorem no_guess_while_locked (g : G) (t : ℕ) (ts : List ℕ) (h : t < g.lockedUntil) :
    taken g (t :: ts) = taken g ts := by
  simp [taken, MayGuess, Nat.not_le.2 h]

theorem lock_after_free (g : G) (t : ℕ) (h : free ≤ g.spent + 1) :
    t + lockSecs ≤ (guessed g t).lockedUntil := by
  have hl : lockSecs ≤ lockFor (g.spent + 1) := by
    unfold lockFor
    rw [if_neg (show ¬ g.spent + 1 < free by omega)]
    refine le_min ?_ (by simp [lockSecs, maxLock])
    exact Nat.le_mul_of_pos_right _ (Nat.two_pow_pos _)
  have h0 : lockFor (g.spent + 1) ≠ 0 := by
    have : 0 < lockSecs := by simp [lockSecs]
    omega
  simp only [guessed, h0, ↓reduceIte]; omega

/-- The first guess taken from a state comes no sooner than its lock ends. -/
theorem taken_head_ge (g : G) (ts : List ℕ) (x : ℕ) (h : x ∈ (taken g ts).head?) :
    g.lockedUntil ≤ x := by
  induction ts with
  | nil => simp [taken] at h
  | cons t ts ih =>
      simp only [taken] at h; split at h
      · rename_i hm; simp at h; subst h; exact hm
      · exact ih h

theorem taken_sublist (g : G) (ts : List ℕ) : (taken g ts).Sublist ts := by
  induction ts generalizing g with
  | nil => simp [taken]
  | cons t ts ih =>
      simp only [taken]; split
      · exact (ih _).cons_cons t
      · exact (ih g).cons t

theorem spaced (g : G) (ts : List ℕ) :
    ∀ k (hk : k + 1 < (taken g ts).length), free ≤ g.spent + k + 1 →
      (taken g ts)[k] + lockSecs ≤ (taken g ts)[k + 1] := by
  induction ts generalizing g with
  | nil => simp [taken]
  | cons t ts ih =>
      intro k hk hf
      simp only [taken] at hk ⊢
      split
      · rename_i hm
        simp only [hm, ↓reduceIte] at hk
        cases k with
        | zero =>
            simp only [List.getElem_cons_zero, List.getElem_cons_succ]
            have hx : (taken (guessed g t) ts)[0]'(by simp at hk; omega) ∈
                (taken (guessed g t) ts).head? := by
              rw [List.head?_eq_getElem?]; simp
            exact le_trans (lock_after_free g t (by omega)) (taken_head_ge _ _ _ hx)
        | succ k =>
            simp only [List.getElem_cons_succ]
            exact ih (guessed g t) k (by simp at hk; omega) (by simp [guessed]; omega)
      · rename_i hm
        simp only [hm, ↓reduceIte] at hk
        exact ih g k hk hf

/-- However the attempts are timed, any `free + 1` guesses taken span at least an hour. -/
theorem at_most_free_per_hour (ts : List ℕ) (hs : ts.Pairwise (· ≤ ·)) :
    ∀ i j (hj : j < (taken fresh ts).length) (hij : i + free ≤ j),
      (taken fresh ts)[i]'(by have : free = 5 := rfl; omega) + lockSecs ≤ (taken fresh ts)[j] := by
  intro i j hj hij
  have hsorted : (taken fresh ts).Pairwise (· ≤ ·) := hs.sublist (taken_sublist _ _)
  have hfree : free = 5 := rfl
  obtain ⟨k, rfl⟩ : ∃ k, j = k + 1 := ⟨j - 1, by omega⟩
  have h1 := spaced fresh ts k hj (by simp only [fresh]; omega)
  have h2 : (taken fresh ts)[i]'(by omega) ≤ (taken fresh ts)[k] := by
    rcases Nat.eq_or_lt_of_le (show i ≤ k by omega) with h | h
    · simp [h]
    · exact List.pairwise_iff_getElem.1 hsorted i k (by omega) (by omega) h
  omega

end Accounts.Guess
