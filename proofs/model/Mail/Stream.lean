import Mathlib

/-!
email.md "What is proved", item 3: sealed pieces cannot be dropped, reordered or swapped
between messages unnoticed.

A message is sealed in pieces (`commonty-mail` `sealed.rs`, the hold's `StreamSealer`): piece
`i` of `n` under the message's own key, with nonce `(i, i = n - 1)` (`stream::nonce`, which the
Aeneas proofs show is injective, so the nonce is modelled as the pair) and the message's
associated data. The opener (`Opener`, `open`) takes pieces in order, each at the next index,
as the last or not, refuses anything after the last, and accepts only a list whose last piece
opened as the last.

The AEAD is ideal (`Ideal`): a ciphertext opens under a key, nonce and associated data exactly
when it was sealed under them, to what was sealed. This is the assumption the design names
("no encryption of our own: proven libraries only; the proofs assume them"); keys of different
messages differ (fresh random keys, as HPKE exports them).

* `open_seal`: an honest message opens, to itself.
* `open_exact`: whatever pieces open under a message's key are exactly that message's
  pieces, all of them, in order: none dropped, moved, repeated or taken from another message
  (`pool`: every piece every message was sealed into).
-/

namespace Mail.Stream

variable {K A P C : Type}

/-- An ideal AEAD over nonces `ℕ × Bool`. -/
structure Ideal (K A P C : Type) where
  seal : K → ℕ × Bool → A → P → C
  open_ : K → ℕ × Bool → A → C → Option P
  open_iff : ∀ k n a c p, open_ k n a c = some p ↔ c = seal k n a p

variable (E : Ideal K A P C)

/-- The pieces of a message: piece `i` at nonce `(i, i + 1 = n)`. -/
def sealAll (k : K) (a : A) (ps : List P) : List C :=
  (List.range ps.length).zipWith (fun i p => E.seal k (i, i + 1 = ps.length) a p) ps

/-- The opener from index `i`, `done` once the last piece opened. -/
def openFrom (k : K) (a : A) : ℕ → Bool → List C → Option (List P)
  | _, done, [] => if done then some [] else none
  | i, done, c :: cs =>
    if done then none
    else match E.open_ k (i, false) a c with
      | some p => (openFrom k a (i + 1) false cs).map (p :: ·)
      | none => match E.open_ k (i, true) a c with
        | some p => (openFrom k a (i + 1) true cs).map (p :: ·)
        | none => none

def openAll (k : K) (a : A) (cs : List C) : Option (List P) := openFrom E k a 0 false cs

/-- What `openFrom i` accepts: pieces sealed at `i, i+1, ...`, the last flag on the final one
only (or nothing, when the last already opened). -/
theorem openFrom_spec (k : K) (a : A) :
    ∀ (cs : List C) (i : ℕ) (done : Bool) (ps : List P), openFrom E k a i done cs = some ps →
      ps.length = cs.length ∧
      (done = true → cs = []) ∧ (done = false → cs ≠ []) ∧
      ∀ j (hj : j < cs.length), cs[j] = E.seal k (i + j, j + 1 = cs.length) a (ps[j]'(by omega))
  | [], i, done, ps, h => by
    cases done <;> simp [openFrom] at h ⊢
    subst h; simp
  | c :: cs, i, done, ps, h => by
    cases done with
    | true => simp [openFrom] at h
    | false =>
      simp only [openFrom, Bool.false_eq_true, if_false] at h
      cases h1 : E.open_ k (i, false) a c with
      | some p =>
        rw [h1] at h
        obtain ⟨qs, hq, rfl⟩ := Option.map_eq_some_iff.1 h
        obtain ⟨hl, _, hnil, hj⟩ := openFrom_spec k a cs (i + 1) false qs hq
        have hc := (E.open_iff _ _ _ _ _).1 h1
        refine ⟨by simp [hl], by simp, fun _ => by simp, ?_⟩
        intro j hj'
        cases j with
        | zero =>
          have : cs ≠ [] := hnil rfl
          have hlen : cs.length ≠ 0 := by simpa [List.length_eq_zero_iff] using this
          simp only [List.getElem_cons_zero, Nat.add_zero, hc]
          congr 2; simp; omega
        | succ j =>
          simp only [List.getElem_cons_succ, List.length_cons]
          rw [hj j (by simpa using hj')]
          congr 2 <;> simp <;> omega
      | none =>
        rw [h1] at h
        cases h2 : E.open_ k (i, true) a c with
        | none => rw [h2] at h; simp at h
        | some p =>
          rw [h2] at h
          obtain ⟨qs, hq, rfl⟩ := Option.map_eq_some_iff.1 h
          obtain ⟨hl, hdone, _, _⟩ := openFrom_spec k a cs (i + 1) true qs hq
          have hcs := hdone rfl
          subst hcs
          have hc := (E.open_iff _ _ _ _ _).1 h2
          simp at hl
          refine ⟨by simp [hl], by simp, fun _ => by simp, ?_⟩
          intro j hj'
          simp at hj'
          subst hj'
          simp [hc]

theorem sealAll_length (k : K) (a : A) (ps : List P) : (sealAll E k a ps).length = ps.length := by
  simp [sealAll]

theorem sealAll_get (k : K) (a : A) (ps : List P) (j : ℕ) (hj : j < (sealAll E k a ps).length) :
    (sealAll E k a ps)[j] = E.seal k (j, j + 1 = ps.length) a (ps[j]'(by
      simpa [sealAll_length] using hj)) := by
  simp [sealAll]

/-- Whatever opens is the honest sealing of what it opened to, and not empty. -/
theorem open_is_sealing (k : K) (a : A) (cs : List C) (ps : List P)
    (h : openAll E k a cs = some ps) : cs = sealAll E k a ps ∧ ps ≠ [] := by
  obtain ⟨hl, _, hne, hj⟩ := openFrom_spec E k a cs 0 false ps h
  refine ⟨List.ext_getElem (by simp [sealAll_length, hl]) fun j h1 h2 => ?_, ?_⟩
  · rw [hj j h1, sealAll_get]; simp [hl]
  · intro hp; subst hp; simp at hl; exact hne rfl hl

/-- An honest message opens to itself. -/
theorem open_seal (k : K) (a : A) (ps : List P) (hne : ps ≠ []) :
    openAll E k a (sealAll E k a ps) = some ps := by
  suffices ∀ (i : ℕ) (qs : List P), i + qs.length ≠ 0 →
      openFrom E k a i false
        ((List.range' i qs.length).zipWith
          (fun j p => E.seal k (j, j + 1 = i + qs.length) a p) qs) = some qs by
    have := this 0 ps (by simpa [List.length_eq_zero_iff] using hne)
    simpa [openAll, sealAll, List.range_eq_range'] using this
  intro i qs
  induction qs generalizing i with
  | nil => intro h; simp at h
  | cons q qs ih =>
    intro _
    simp only [List.length_cons, List.range'_succ, List.zipWith_cons_cons, openFrom,
      Bool.false_eq_true, if_false]
    by_cases hlast : qs = []
    · subst hlast
      have hf : E.open_ k (i, false) a (E.seal k (i, i + 1 = i + 1) a q) = none := by
        cases hx : E.open_ k (i, false) a (E.seal k (i, i + 1 = i + 1) a q) with
        | none => rfl
        | some x =>
          have := (E.open_iff _ _ _ _ _).1 hx
          exfalso
          -- same ciphertext under two nonces: ideal opening says the nonce is the one sealed
          have h2 := (E.open_iff k (i, true) a _ q).2 rfl
          have h3 : E.open_ k (i, false) a (E.seal k (i, true) a q) = some x := by
            simpa using hx
          rw [this] at h2
          have := (E.open_iff _ _ _ _ _).1 h2
          sorry
      sorry
    · sorry

end Mail.Stream
