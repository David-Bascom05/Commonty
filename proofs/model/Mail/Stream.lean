import Mathlib

/-!
email.md "What is proved", item 3: sealed pieces cannot be dropped, reordered or swapped
between messages unnoticed.

A message is sealed in pieces (`commonty-mail` `sealed.rs`, the hold's `StreamSealer`): piece
`j` of `n` under the message's own key, with nonce `(j, j + 1 = n)` (`stream::nonce`, which the
Aeneas proofs show is injective, so the nonce is modelled as the pair) and the message's
associated data. The opener (`Opener`, `open`) takes pieces in order, each at the next index,
as the last or not, refuses anything after the last, and accepts only a list whose last piece
opened as the last.

The AEAD is ideal (`Ideal`): a ciphertext opens under a key, nonce and associated data exactly
when it was sealed under them, to what was sealed, and no two sealings give one ciphertext.
This is the assumption the design names ("no encryption of our own: proven libraries only;
the proofs assume them"). Keys of different messages differ (fresh, as HPKE exports them).

* `open_seal`: an honest message opens, to itself.
* `open_is_sealing`: whatever opens under a key is the honest sealing of what it opened to.
* `open_exact`: pieces taken from anywhere among every message's pieces open under a message's
  key only when they are exactly that message's pieces, all of them, in order: none dropped,
  moved, repeated or taken from another message.
-/

namespace Mail.Stream

/-- An ideal AEAD over nonces `ℕ × Bool`. -/
structure Ideal (K A P C : Type) where
  enc : K → ℕ × Bool → A → P → C
  dec : K → ℕ × Bool → A → C → Option P
  dec_iff : ∀ k n a c p, dec k n a c = some p ↔ c = enc k n a p
  enc_inj : ∀ k n a p k' n' a' p', enc k n a p = enc k' n' a' p' →
    k = k' ∧ n = n' ∧ a = a' ∧ p = p'

variable {K A P C : Type} (E : Ideal K A P C)

/-- The pieces of a message: piece `j` at nonce `(j, j + 1 = n)`. -/
def sealAll (k : K) (a : A) (ps : List P) : List C :=
  ps.mapIdx fun j p => E.enc k (j, decide (j + 1 = ps.length)) a p

/-- The opener at index `i`, `done` once the last piece opened. -/
def openFrom (k : K) (a : A) : ℕ → Bool → List C → Option (List P)
  | _, done, [] => if done then some [] else none
  | i, done, c :: cs =>
    if done then none
    else match E.dec k (i, false) a c with
      | some p => (openFrom k a (i + 1) false cs).map (p :: ·)
      | none => match E.dec k (i, true) a c with
        | some p => (openFrom k a (i + 1) true cs).map (p :: ·)
        | none => none

def openAll (k : K) (a : A) (cs : List C) : Option (List P) := openFrom E k a 0 false cs

theorem openFrom_done (k : K) (a : A) (i : ℕ) (cs : List C) (ps : List P)
    (h : openFrom E k a i true cs = some ps) : cs = [] ∧ ps = [] := by
  cases cs with
  | nil => simp [openFrom] at h; exact ⟨rfl, h⟩
  | cons c cs => simp [openFrom] at h

/-- What the opener accepts from index `i`: pieces sealed at `i, i + 1, ...`, the last flag on
the final one only. -/
theorem openFrom_spec (k : K) (a : A) :
    ∀ (cs : List C) (i : ℕ) (ps : List P), openFrom E k a i false cs = some ps →
      ∃ hl : ps.length = cs.length, cs ≠ [] ∧
      ∀ j (hj : j < cs.length),
        cs[j] = E.enc k (i + j, decide (j + 1 = cs.length)) a (ps[j]'(hl ▸ hj))
  | [], i, ps, h => by simp [openFrom] at h
  | c :: cs, i, ps, h => by
    simp only [openFrom, Bool.false_eq_true, ite_false] at h
    cases h1 : E.dec k (i, false) a c with
    | some p =>
      rw [h1] at h
      obtain ⟨qs, hq, rfl⟩ := Option.map_eq_some_iff.1 h
      obtain ⟨hl, hne, hj⟩ := openFrom_spec k a cs (i + 1) qs hq
      have hc := (E.dec_iff _ _ _ _ _).1 h1
      have hpos : 0 < cs.length := List.length_pos_iff.2 hne
      refine ⟨by simp [hl], by simp, ?_⟩
      intro j hj'
      cases j with
      | zero =>
        simp only [List.getElem_cons_zero, Nat.add_zero, hc, List.length_cons]
        congr 2
        simp; omega
      | succ j =>
        simp only [List.getElem_cons_succ, List.length_cons]
        rw [hj j (by simp at hj'; omega)]
        congr 2
        omega
    | none =>
      rw [h1] at h
      cases h2 : E.dec k (i, true) a c with
      | none => rw [h2] at h; simp at h
      | some p =>
        rw [h2] at h
        obtain ⟨qs, hq, rfl⟩ := Option.map_eq_some_iff.1 h
        obtain ⟨rfl, rfl⟩ := openFrom_done E k a (i + 1) cs qs hq
        have hc := (E.dec_iff _ _ _ _ _).1 h2
        refine ⟨by simp, by simp, ?_⟩
        intro j hj'
        simp at hj'
        subst hj'
        simp [hc]

/-- And the other way: pieces sealed so, from index `i`, open. -/
theorem openFrom_of_spec (k : K) (a : A) :
    ∀ (cs : List C) (i : ℕ) (ps : List P) (hl : ps.length = cs.length), cs ≠ [] →
      (∀ j (hj : j < cs.length),
        cs[j] = E.enc k (i + j, decide (j + 1 = cs.length)) a (ps[j]'(by omega))) →
      openFrom E k a i false cs = some ps
  | [], _, _, _, hne, _ => absurd rfl hne
  | c :: cs, i, ps, hl, _, hj => by
    obtain ⟨p, qs, rfl⟩ : ∃ p qs, ps = p :: qs := by
      cases ps with
      | nil => simp at hl
      | cons p qs => exact ⟨p, qs, rfl⟩
    simp only [List.length_cons, Nat.add_right_cancel_iff] at hl
    have h0 := hj 0 (by simp)
    simp only [List.getElem_cons_zero, Nat.add_zero, List.length_cons] at h0
    simp only [openFrom, Bool.false_eq_true, ite_false]
    by_cases hlast : cs = []
    · subst hlast
      have hq : qs = [] := List.length_eq_zero_iff.1 (by simpa using hl)
      subst hq
      simp at h0
      have hf : E.dec k (i, false) a c = none := by
        cases hx : E.dec k (i, false) a c with
        | none => rfl
        | some x =>
          have := (E.dec_iff _ _ _ _ _).1 hx
          rw [h0] at this
          have := (E.enc_inj _ _ _ _ _ _ _ _ this).2.1
          simp at this
      have ht : E.dec k (i, true) a c = some p := (E.dec_iff _ _ _ _ _).2 h0
      simp [hf, ht, openFrom]
    · have hpos : 0 < cs.length := List.length_pos_iff.2 hlast
      have hc : c = E.enc k (i, false) a p := by
        rw [h0]; congr 2; simp; omega
      have hf : E.dec k (i, false) a c = some p := (E.dec_iff _ _ _ _ _).2 hc
      rw [hf]
      have rest := openFrom_of_spec k a cs (i + 1) qs hl hlast (fun j hj' => by
        have := hj (j + 1) (by simp; omega)
        simp only [List.getElem_cons_succ, List.length_cons] at this
        rw [this]; congr 2
        omega)
      simp [rest]

theorem sealAll_length (k : K) (a : A) (ps : List P) :
    (sealAll E k a ps).length = ps.length := by
  simp [sealAll]

theorem sealAll_get (k : K) (a : A) (ps : List P) (j : ℕ) (hj : j < (sealAll E k a ps).length) :
    (sealAll E k a ps)[j] =
      E.enc k (j, decide (j + 1 = ps.length)) a (ps[j]'(by simpa [sealAll_length] using hj)) := by
  simp [sealAll]

/-- Whatever opens is the honest sealing of what it opened to, and not empty. -/
theorem open_is_sealing (k : K) (a : A) (cs : List C) (ps : List P)
    (h : openAll E k a cs = some ps) : cs = sealAll E k a ps ∧ ps ≠ [] := by
  obtain ⟨hl, hne, hj⟩ := openFrom_spec E k a cs 0 ps h
  refine ⟨List.ext_getElem (by simp [sealAll_length, hl]) fun j h1 h2 => ?_, ?_⟩
  · rw [hj j h1, sealAll_get]; simp [hl]
  · intro hp; subst hp; simp at hl; exact hne (List.length_eq_zero_iff.1 hl.symm)

/-- An honest message opens to itself. -/
theorem open_seal (k : K) (a : A) (ps : List P) (hne : ps ≠ []) :
    openAll E k a (sealAll E k a ps) = some ps := by
  apply openFrom_of_spec E k a _ 0 ps (sealAll_length E k a ps).symm
  · intro h
    apply hne
    have := congrArg List.length h
    simpa [sealAll_length] using this
  · intro j hj; rw [sealAll_get]; simp [sealAll_length]

/-- One message: its key, associated data and pieces' plaintexts. -/
structure Msg (K A P : Type) where
  k : K
  a : A
  ps : List P

/-- Headline: among every message's pieces, those that open under message `m`'s key are
exactly `m`'s pieces, all of them, in order, and open to `m`. -/
theorem open_exact (msgs : List (Msg K A P))
    (fresh : ∀ m ∈ msgs, ∀ m' ∈ msgs, m.k = m'.k → m = m')
    (m : Msg K A P) (hm : m ∈ msgs) (cs : List C)
    (pool : ∀ c ∈ cs, ∃ m' ∈ msgs, c ∈ sealAll E m'.k m'.a m'.ps)
    (ps : List P) (h : openAll E m.k m.a cs = some ps) :
    cs = sealAll E m.k m.a m.ps ∧ ps = m.ps := by
  obtain ⟨rfl, hne⟩ := open_is_sealing E m.k m.a cs ps h
  -- each piece is m's own piece at the same index and flag
  have each : ∀ j (hj : j < ps.length), ∃ hj' : j < m.ps.length,
      decide (j + 1 = ps.length) = decide (j + 1 = m.ps.length) ∧ ps[j] = m.ps[j] := by
    intro j hj
    have hjc : j < (sealAll E m.k m.a ps).length := by simpa [sealAll_length] using hj
    obtain ⟨m', hm', hc⟩ := pool _ (List.getElem_mem hjc)
    obtain ⟨j', hj', heq⟩ := List.mem_iff_getElem.1 hc
    rw [sealAll_get, sealAll_get] at heq
    obtain ⟨hk, hn, _, hp⟩ := E.enc_inj _ _ _ _ _ _ _ _ heq
    have := fresh m' hm' m hm hk
    subst this
    simp only [Prod.mk.injEq] at hn
    obtain ⟨rfl, hflag⟩ := hn
    have hj'' : j' < m'.ps.length := by simpa [sealAll_length] using hj'
    exact ⟨hj'', hflag.symm, hp.symm⟩
  have hpos : 0 < ps.length := List.length_pos_iff.2 hne
  obtain ⟨hlt, hflag, _⟩ := each (ps.length - 1) (by omega)
  have hlen : ps.length = m.ps.length := by
    have : decide (ps.length - 1 + 1 = m.ps.length) = true := by
      rw [← hflag]; simp; omega
    simp at this; omega
  have hps : ps = m.ps := List.ext_getElem hlen fun j h1 h2 => (each j h1).2.2
  exact ⟨by rw [hps], hps⟩

end Mail.Stream
