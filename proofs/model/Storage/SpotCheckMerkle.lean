import Storage.SpotCheck

/-!
Spot checks over a per-piece Merkle root (finding 5, resolved).

A piece is `L` leaves. Its Merkle root is in the owner-signed sibling list. A check names a leaf
at random; the box answers with the leaf and its authentication path; the Worker verifies the
path against the root. The Merkle tree is abstract here: `Merkle` gives root, path and verify,
with `complete` (an honest answer verifies). The hash assumption is `Binding`: for the piece in
question, an answer that verifies is the real leaf (collision resistance of the tree hash).

* `pass_real_leaf`: under `Binding`, a box passes a check only by producing the real leaf.
* `fingerprint_box_pass_count`: a box that keeps only a fingerprint of the piece (any function
  of the leaves into `Digest`) and answers from it produces the real leaf of a given check for at
  most `|Digest| * |Leaf| ^ (L - 1)` of the `|Leaf| ^ L` possible pieces: since pieces are
  ciphertext, with probability at most `|Digest| / |Leaf|`, e.g. `2^256 / 2^32768` for 4 KiB
  leaves. With `Binding`, `fingerprint_box_pass_le`: it passes with at most that probability.
* `merkle_pass_probability`: a box missing a fraction `p` of a piece's leaves passes `N`
  independent uniform checks with probability exactly `(1 - p) ^ N` (and at most
  `exp (-p * N)` by `SpotCheck.pass_probability_le_exp`).
-/

open Finset

namespace Storage.SpotCheckMerkle

variable {L : ℕ} {Leaf Root Path : Type*}

structure Merkle (L : ℕ) (Leaf Root Path : Type*) where
  root : (Fin L → Leaf) → Root
  path : (Fin L → Leaf) → Fin L → Path
  verify : Root → Fin L → Leaf → Path → Bool
  complete : ∀ leaves i, verify (root leaves) i (leaves i) (path leaves i) = true

/-- The hash assumption for the piece `leaves`: an answer that verifies is the real leaf. -/
def Binding (M : Merkle L Leaf Root Path) (leaves : Fin L → Leaf) : Prop :=
  ∀ i leaf p, M.verify (M.root leaves) i leaf p = true → leaf = leaves i

/-- A box's answer to a check: a leaf and a path. -/
def passes (M : Merkle L Leaf Root Path) (leaves : Fin L → Leaf) (answer : Fin L → Leaf × Path)
    (i : Fin L) : Bool :=
  M.verify (M.root leaves) i (answer i).1 (answer i).2

theorem pass_real_leaf (M : Merkle L Leaf Root Path) (leaves : Fin L → Leaf)
    (hb : Binding M leaves) (answer : Fin L → Leaf × Path) (i : Fin L)
    (h : passes M leaves answer i = true) : (answer i).1 = leaves i :=
  hb i _ _ h

/-! ### A box that kept only a fingerprint -/

section fingerprint

variable [Fintype Leaf] [DecidableEq Leaf] {Digest : Type*} [Fintype Digest]

/-- Pieces for which an answer computed from the fingerprint alone gives the real leaf `i`. -/
def lucky (fp : (Fin L → Leaf) → Digest) (f : Digest → Fin L → Leaf × Path) (i : Fin L) :
    Finset (Fin L → Leaf) :=
  univ.filter fun x => (f (fp x) i).1 = x i

theorem fingerprint_box_pass_count (fp : (Fin L → Leaf) → Digest)
    (f : Digest → Fin L → Leaf × Path) (i : Fin L) :
    (lucky fp f i).card ≤ Fintype.card Digest * Fintype.card Leaf ^ Fintype.card {j // j ≠ i} := by
  classical
  have hinj : Set.InjOn (fun x : Fin L → Leaf => (fp x, fun j : {j // j ≠ i} => x j))
      (lucky fp f i) := by
    intro x hx y hy hxy
    simp only [lucky, coe_filter, mem_univ, true_and, Set.mem_ofPred_eq] at hx hy
    simp only [Prod.mk.injEq] at hxy
    funext j
    by_cases hj : j = i
    · subst hj; rw [← hx, ← hy, hxy.1]
    · exact congrFun hxy.2 ⟨j, hj⟩
  have := card_le_card_of_injOn _ (fun x _ => mem_univ _) hinj
  simpa [Fintype.card_prod, Fintype.card_fun] using this

/-- Under the hash assumption for every piece, a fingerprint-only box passes a given check for
at most that many of the possible pieces. -/
theorem fingerprint_box_pass_le (M : Merkle L Leaf Root Path) (fp : (Fin L → Leaf) → Digest)
    (f : Digest → Fin L → Leaf × Path) (i : Fin L)
    (hb : ∀ leaves, Binding M leaves) :
    (univ.filter fun x => passes M x (f (fp x)) i = true).card ≤
      Fintype.card Digest * Fintype.card Leaf ^ Fintype.card {j // j ≠ i} := by
  refine le_trans (card_le_card fun x hx => ?_) (fingerprint_box_pass_count fp f i)
  simp only [mem_filter, mem_univ, true_and] at hx
  simp only [lucky, mem_filter, mem_univ, true_and]
  exact pass_real_leaf M x (hb x) _ i hx

end fingerprint

/-! ### The bound for a box missing part of a piece -/

/-- A box holding the leaves `held` answers those honestly; for the others it cannot produce
the real leaf (that is what missing means). -/
structure Holds (M : Merkle L Leaf Root Path) (leaves : Fin L → Leaf)
    (answer : Fin L → Leaf × Path) (held : Finset (Fin L)) : Prop where
  honest : ∀ i ∈ held, answer i = (leaves i, M.path leaves i)
  missing : ∀ i ∉ held, (answer i).1 ≠ leaves i

theorem passes_iff_held (M : Merkle L Leaf Root Path) (leaves : Fin L → Leaf)
    (hb : Binding M leaves) (answer : Fin L → Leaf × Path) (held : Finset (Fin L))
    (hh : Holds M leaves answer held) (i : Fin L) : passes M leaves answer i = true ↔ i ∈ held := by
  constructor
  · intro h
    by_contra hi
    exact hh.missing i hi (pass_real_leaf M leaves hb answer i h)
  · intro hi
    simp only [passes, hh.honest i hi]
    exact M.complete leaves i

/-- `N` independent uniform checks: the passing sequences are exactly those naming held leaves,
so the probability of passing all is `(1 - p) ^ N`, `p` the fraction of leaves missing. -/
theorem merkle_pass_probability (M : Merkle L Leaf Root Path) (leaves : Fin L → Leaf)
    (hb : Binding M leaves) (answer : Fin L → Leaf × Path) (held : Finset (Fin L))
    (hh : Holds M leaves answer held) (N : ℕ) (hL : 0 < L) :
    ((univ.filter fun c : Fin N → Fin L => ∀ j, passes M leaves answer (c j) = true).card : ℝ) /
        (Fintype.card (Fin N → Fin L) : ℝ) =
      (1 - SpotCheck.lostFraction L held) ^ N := by
  have : (univ.filter fun c : Fin N → Fin L => ∀ j, passes M leaves answer (c j) = true) =
      SpotCheck.passing L N held := by
    ext c; simp [SpotCheck.passing, passes_iff_held M leaves hb answer held hh]
  rw [this]
  exact SpotCheck.pass_probability L N hL held

end Storage.SpotCheckMerkle
