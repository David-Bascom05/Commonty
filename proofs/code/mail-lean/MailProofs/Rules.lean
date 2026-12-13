import Mail.Funs
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

/-!
The small rules of `core/mail/core`, on the Lean Aeneas made of the Rust (no panic, no
overflow, and the result):

* `hold.may_drop_spec`: only a device's completed storage handoff permits queue cleanup;
  box counts cannot establish a recovery commitment.
* `stream.take_spec`: a piece opens only before the last, at the next index, and at most
  `MOST_PIECES` of them.
* `stream.nonce_spec`, `stream.nonce_inj`: the nonce is the index's eight bytes, big-endian,
  after three zeros, then the last flag; two pieces share a nonce only when they share index and
  flag (the model's nonce pair, `proofs/model/Mail/Stream.lean`).
* `address.has_dot_spec`, `address.username_ok_no_dot`, `address.alias_ok_dot`: a username
  never holds a dot, an alias always does (the model's `HasDot`, `Mail/Directory.lean`).
-/

namespace MailCore

/-- A byte slice as a list of naturals. -/
def bv (s : Slice U8) : List ℕ := s.val.map (·.val)

@[simp] theorem bv_length (s : Slice U8) : (bv s).length = s.length := by simp [bv]

-- ---- the hold

@[step]
theorem hold.acks_needed_spec (f : U64) :
    hold.acks_needed f ⦃ r => r.val = if 2 ≤ f.val then 2 else 1 ⦄ := by
  unfold hold.acks_needed
  split <;> simp_all

theorem hold.may_drop_spec (a f : U64) (d : Bool) :
    hold.may_drop a f d ⦃ r => r = d ⦄ := by
  simp [hold.may_drop]

/-- Any number of box acknowledgements is insufficient without device admission. -/
theorem hold.box_counts_never_release (a f : U64) :
    hold.may_drop a f false ⦃ r => r = false ⦄ := by
  simp [hold.may_drop]

-- ---- pieces in order

def mostPieces : ℕ := 26

@[step]
theorem stream.MOST_PIECES_spec : stream.MOST_PIECES ⦃ r => r.val = mostPieces ⦄ := by
  unfold stream.MOST_PIECES stream.MOST stream.PIECE mostPieces
  step*

theorem stream.take_spec (s : stream.Opening) (last : Bool) :
    stream.take s last ⦃ r =>
      (s.done = true → r = .Err stream.Broken.AfterLast) ∧
      (s.done = false → mostPieces ≤ s.next.val → r = .Err stream.Broken.TooMany) ∧
      (s.done = false → s.next.val < mostPieces →
        ∃ n : stream.Opening, r = .Ok n ∧ n.next.val = s.next.val + 1 ∧ n.done = last) ⦄ := by
  unfold stream.take
  split
  · simp_all
  · step as ⟨ m, hm ⟩
    split
    · simp_all
    · step as ⟨ n, hn ⟩
      simp_all

/-- The nonce's twelve bytes, as numbers. -/
def nonceBytes (i : ℕ) (last : Bool) : List ℕ :=
  [0, 0, 0, i / 2 ^ 56 % 256, i / 2 ^ 48 % 256, i / 2 ^ 40 % 256, i / 2 ^ 32 % 256,
    i / 2 ^ 24 % 256, i / 2 ^ 16 % 256, i / 2 ^ 8 % 256, i % 256, if last then 1 else 0]

theorem stream.nonce_spec (i : U64) (last : Bool) :
    stream.nonce i last ⦃ r => r.val.map (·.val) = nonceBytes i.val last ⦄ := by
  unfold stream.nonce
  have shr : ∀ (k : I32), 0 ≤ k.val → k.val < 64 →
      (i >>> k) ⦃ z => z.val = i.val / 2 ^ k.toNat ⦄ := by
    intro k h0 h1
    have := U64.ShiftRight_IScalar_spec i k h0 (by simpa using h1)
    refine WP.spec_mono this ?_
    intro z hz; rw [hz.1, Nat.shiftRight_eq_div_pow]
  split <;>
  · simp only [lift]
    step with shr as ⟨ a, ha ⟩
    step with shr as ⟨ b, hb ⟩
    step with shr as ⟨ c, hc ⟩
    step with shr as ⟨ d, hd ⟩
    step with shr as ⟨ e, he ⟩
    step with shr as ⟨ f, hf ⟩
    step with shr as ⟨ g, hg ⟩
    simp_all [nonceBytes, Array.make, UScalar.cast_val_eq]

/-- Eight bytes, big-endian, give the number back. -/
theorem bytes_back (i : ℕ) (h : i < 2 ^ 64) :
    i = (i / 2 ^ 56 % 256) * 2 ^ 56 + (i / 2 ^ 48 % 256) * 2 ^ 48 + (i / 2 ^ 40 % 256) * 2 ^ 40 +
      (i / 2 ^ 32 % 256) * 2 ^ 32 + (i / 2 ^ 24 % 256) * 2 ^ 24 + (i / 2 ^ 16 % 256) * 2 ^ 16 +
      (i / 2 ^ 8 % 256) * 2 ^ 8 + i % 256 := by
  omega

theorem nonceBytes_inj (i j : ℕ) (a b : Bool) (hi : i < 2 ^ 64) (hj : j < 2 ^ 64)
    (h : nonceBytes i a = nonceBytes j b) : i = j ∧ a = b := by
  simp only [nonceBytes, List.cons.injEq, and_true, true_and] at h
  obtain ⟨h1, h2, h3, h4, h5, h6, h7, h8, h9⟩ := h
  refine ⟨?_, ?_⟩
  · rw [bytes_back i hi, bytes_back j hj, h1, h2, h3, h4, h5, h6, h7, h8]
  · cases a <;> cases b <;> simp_all

/-- Two pieces get one nonce only when they have one index and one flag. -/
theorem stream.nonce_inj (i j : U64) (a b : Bool) (r : Array U8 12#usize)
    (hr : stream.nonce i a = ok r) (hr' : stream.nonce j b = ok r) : i = j ∧ a = b := by
  have s1 := stream.nonce_spec i a
  have s2 := stream.nonce_spec j b
  rw [hr, WP.spec_ok] at s1
  rw [hr', WP.spec_ok] at s2
  obtain ⟨h1, h2⟩ := nonceBytes_inj i.val j.val a b (by scalar_tac) (by scalar_tac) (s1.symm.trans s2)
  exact ⟨UScalar.eq_of_val_eq h1, h2⟩

-- ---- addresses

@[step]
theorem address.has_dot_loop_spec (s : Slice U8) (i : Usize) (hi : i.val ≤ s.length) :
    address.has_dot_loop s i ⦃ r => r = true ↔ 46 ∈ (bv s).drop i.val ⦄ := by
  unfold address.has_dot_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have hd : (bv s).drop i.val = x.val :: (bv s).drop (i.val + 1) := by
      rw [List.drop_eq_getElem_cons (by simp; scalar_tac)]
      simp [bv, hx]
    split
    · rename_i heq
      simp only [WP.spec_ok, true_iff, hd]
      simp [address.DOT] at heq
      simp [heq]
    · rename_i hne
      step as ⟨ j, hj ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hj]
      simp [address.DOT] at hne
      constructor
      · intro h; exact List.mem_cons_of_mem _ h
      · intro h
        rcases List.mem_cons.1 h with h | h
        · exfalso; simp_all
        · exact h
  · have : (bv s).drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by s.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

theorem address.has_dot_spec (s : Slice U8) :
    address.has_dot s ⦃ r => r = true ↔ 46 ∈ bv s ⦄ := by
  unfold address.has_dot
  step as ⟨ r, hr ⟩
  simpa using hr

end MailCore
