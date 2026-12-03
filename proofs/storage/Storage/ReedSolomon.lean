import Mathlib.LinearAlgebra.Lagrange

/-!
Reed-Solomon over any field: a stripe of `k` data symbols is the coefficient list of a
polynomial of degree `< k`; piece `i` is its value at the evaluation point `pts i`. Any `k`
pieces at distinct points rebuild the stripe (Lagrange interpolation). This is the MDS
property the rest of the model relies on, proved, not assumed.

An implementation usually uses the systematic form (the first `k` pieces are the data); it is
the same code up to an invertible change of basis, so the "any k of n" property is the same.
-/

open Polynomial Finset

namespace Storage.RS

variable {F : Type*} [Field F]

/-- The polynomial whose coefficients are the `k` data symbols of a stripe. -/
noncomputable def dataPoly {k : ℕ} (data : Fin k → F) : F[X] :=
  ∑ j : Fin k, C (data j) * X ^ (j : ℕ)

/-- Piece `i` of a stripe: `∑ j, data j * pts i ^ j`. -/
def encode {k n : ℕ} (pts : Fin n → F) (data : Fin k → F) : Fin n → F :=
  fun i => ∑ j : Fin k, data j * pts i ^ (j : ℕ)

/-- Rebuild a stripe from the pieces at the indices `S` (other entries of `pieces` are ignored). -/
noncomputable def decode {n : ℕ} (k : ℕ) (pts : Fin n → F) (S : Finset (Fin n))
    (pieces : Fin n → F) : Fin k → F :=
  fun j => (Lagrange.interpolate S pts pieces).coeff j

theorem encode_eq_eval {k n : ℕ} (pts : Fin n → F) (data : Fin k → F) (i : Fin n) :
    encode pts data i = (dataPoly data).eval (pts i) := by
  simp [encode, dataPoly, eval_finsetSum]

theorem coeff_dataPoly {k : ℕ} (data : Fin k → F) (j : Fin k) :
    (dataPoly data).coeff j = data j := by
  simp only [dataPoly, finsetSum_coeff, coeff_C_mul, coeff_X_pow]
  rw [Finset.sum_eq_single j]
  · simp
  · intro b _ hb
    have : (j : ℕ) ≠ (b : ℕ) := fun h => hb (Fin.ext h).symm
    simp [this]
  · simp

theorem degree_dataPoly_lt {k : ℕ} (data : Fin k → F) : (dataPoly data).degree < k :=
  degree_sum_fin_lt data

/-- MDS: if the received pieces agree with the encoding on a set `S` of at least `k` indices
with distinct evaluation points, decoding from `S` gives back the stripe. -/
theorem decode_of_agree {k n : ℕ} (pts : Fin n → F) (hpts : Function.Injective pts)
    (data : Fin k → F) (S : Finset (Fin n)) (hS : k ≤ S.card) (received : Fin n → F)
    (hagree : ∀ i ∈ S, received i = encode pts data i) :
    decode k pts S received = data := by
  have hinj : Set.InjOn pts S := fun a _ b _ h => hpts h
  have hdeg : (dataPoly data).degree < S.card :=
    lt_of_lt_of_le (degree_dataPoly_lt data) (by exact_mod_cast hS)
  have hp : dataPoly data = Lagrange.interpolate S pts received :=
    Lagrange.eq_interpolate_of_eval_eq received hinj hdeg
      (fun i hi => by rw [hagree i hi, encode_eq_eval])
  funext j
  simp only [decode, ← hp, coeff_dataPoly]

/-- Any `k` (or more) pieces of a stripe rebuild it. -/
theorem decode_encode {k n : ℕ} (pts : Fin n → F) (hpts : Function.Injective pts)
    (data : Fin k → F) (S : Finset (Fin n)) (hS : k ≤ S.card) :
    decode k pts S (encode pts data) = data :=
  decode_of_agree pts hpts data S hS _ (fun _ _ => rfl)

end Storage.RS
