import Accounts.Funs
import AccountsProofs.Model
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace AccountsCore

@[simp] theorem Vec.deref_val {T : Type} (v : alloc.vec.Vec T) :
    (alloc.vec.Vec.deref v).val = v.val := by
  simp [alloc.vec.Vec.deref]

/-- A byte slice as the model's list of naturals. -/
def bv (s : Slice U8) : List ℕ := s.val.map (·.val)

@[simp] theorem bv_length (s : Slice U8) : (bv s).length = s.length := by simp [bv]

@[simp] theorem bv_getElem (s : Slice U8) (i : ℕ) (h : i < (bv s).length) :
    (bv s)[i] = (s.val[i]'(by simpa [bv] using h)).val := by simp [bv]

@[step]
theorem username.same_loop_spec (a b : Slice U8) (i : Usize) (hi : i.val ≤ a.length)
    (hl : a.length = b.length) :
    username.same_loop a b i ⦃ r => r = true ↔ a.val.drop i.val = b.val.drop i.val ⦄ := by
  unfold username.same_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    step as ⟨ y, hy ⟩
    have hda : a.val.drop i.val = x :: a.val.drop (i.val + 1) := by
      rw [hx]; exact List.drop_eq_getElem_cons (by scalar_tac)
    have hdb : b.val.drop i.val = y :: b.val.drop (i.val + 1) := by
      rw [hy]; exact List.drop_eq_getElem_cons (by scalar_tac)
    split
    · rename_i hne
      rw [WP.spec_ok, hda, hdb]; simp only [Bool.false_eq_true, false_iff, List.cons.injEq]
      have hne' : x.val ≠ y.val := by simpa using hne
      exact fun h => hne' (by rw [h.1])
    · rename_i heq
      step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hda, hdb, hi3]
      have : x = y := (UScalar.eq_equiv x y).2 (by simpa using heq)
      simp [this]
  · have ha : a.val.drop i.val = [] := by simp; scalar_tac
    have hb : b.val.drop i.val = [] := by simp; scalar_tac
    simp [ha, hb]
termination_by a.length - i.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- `same` is equality of byte strings. -/
@[step]
theorem username.same_spec (a b : Slice U8) :
    username.same a b ⦃ r => r = true ↔ a.val = b.val ⦄ := by
  unfold username.same
  simp only []
  split
  · rename_i hne
    rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
    intro h; simp [Slice.len, h] at hne
  · rename_i heq
    have hl : a.length = b.length := by simpa [Slice.len] using heq
    step as ⟨ r, hr ⟩
    simpa using hr

/-- `name_byte` is the model's `NameByte`. -/
@[step]
theorem username.name_byte_spec (b : U8) :
    username.name_byte b ⦃ r => r = true ↔ Accounts.NameByte b.val ⦄ := by
  unfold username.name_byte Accounts.NameByte
  simp only [username.HYPHEN]
  split_ifs <;> simp only [WP.spec_ok, decide_eq_true_eq] <;> scalar_tac


def NoDouble (s : Slice U8) (n : ℕ) : Prop :=
  ∀ j (h : j + 1 < s.length), j < n →
    ¬ ((s.val[j]'(Nat.lt_of_succ_lt h)).val = 45 ∧ s.val[j + 1].val = 45)

def AllBytes (s : Slice U8) (n : ℕ) : Prop :=
  ∀ j (h : j < s.length), j < n → Accounts.NameByte s.val[j].val

@[step]
theorem username.bytes_ok_loop_spec (s : Slice U8) (i : Usize) (hi : i.val ≤ s.length)
    (h1 : AllBytes s i.val) (h2 : NoDouble s i.val) :
    username.bytes_ok_loop s i ⦃ r => r = true ↔ AllBytes s s.length ∧ NoDouble s s.length ⦄ := by
  unfold username.bytes_ok_loop
  simp only [username.HYPHEN]
  split
  · have hil : i.val < s.length := by scalar_tac
    step as ⟨ x, hx ⟩
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      have h1' : AllBytes s (i.val + 1) := by
        intro j hj hji
        rcases Nat.lt_or_ge j i.val with h | h
        · exact h1 j hj h
        · have : j = i.val := by omega
          subst this; rw [← hx]; exact hb.1 hbt
      split
      · rename_i hxh
        step as ⟨ i3, hi3 ⟩
        split
        · step as ⟨ y, hy ⟩
          split
          · rename_i hyh
            rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
            intro _ hnd
            have hj : i.val + 1 < s.length := by scalar_tac
            apply hnd i.val hj (by omega)
            have hyv : y = s.val[i.val + 1] := by rw [hy]; congr 1
            rw [← hx, ← hyv, hxh, hyh]; exact ⟨rfl, rfl⟩
          · rename_i hyh
            have h2' : NoDouble s (i.val + 1) := by
              intro j hj hji
              rcases Nat.lt_or_ge j i.val with h | h
              · exact h2 j hj h
              · have : j = i.val := by omega
                subst this
                have hyv : y = s.val[i.val + 1] := by rw [hy]; congr 1
                rw [← hyv]; intro hh; apply hyh
                exact (UScalar.eq_equiv y 45#u8).2 (by rw [hh.2]; rfl)
            step
            all_goals first | scalar_tac | (rw [hi3]; exact h1') | (rw [hi3]; exact h2')
        · have h2' : NoDouble s (i.val + 1) := by
            intro j hj hji
            rcases Nat.lt_or_ge j i.val with h | h
            · exact h2 j hj h
            · scalar_tac
          step
          all_goals first | scalar_tac | (rw [hi3]; exact h1') | (rw [hi3]; exact h2')
      · rename_i hxh
        have h2' : NoDouble s (i.val + 1) := by
          intro j hj hji
          rcases Nat.lt_or_ge j i.val with h | h
          · exact h2 j hj h
          · have : j = i.val := by omega
            subst this; rw [← hx]; intro hh; apply hxh
            exact (UScalar.eq_equiv x 45#u8).2 (by rw [hh.1]; rfl)
        step as ⟨ i3, hi3 ⟩
        step
        all_goals first | scalar_tac | (rw [hi3]; exact h1') | (rw [hi3]; exact h2')
    · rename_i hbf
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
      intro hall
      exact absurd (hb.2 (by have := hall i.val hil hil; rwa [← hx] at this)) hbf
  · rw [WP.spec_ok]; simp only [true_iff]
    have : i.val = s.length := by scalar_tac
    rw [← this]; exact ⟨h1, h2⟩
termination_by s.length - i.val
decreasing_by all_goals scalar_decr_tac

theorem username.bytes_ok_spec (s : Slice U8) :
    username.bytes_ok s ⦃ r => r = true ↔ AllBytes s s.length ∧ NoDouble s s.length ⦄ := by
  unfold username.bytes_ok
  step <;> first | scalar_tac | (intro j _ h; simp at h)

/-- `well_formed` is the model's `WellFormed`. -/
@[step]
theorem username.well_formed_spec (s : Slice U8) :
    username.well_formed s ⦃ r => r = true ↔ Accounts.WellFormed (bv s) ⦄ := by
  unfold username.well_formed Accounts.WellFormed
  simp only [username.HYPHEN, username.MIN_LEN, username.MAX_LEN, bv_length]
  split
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]; rintro ⟨h, -⟩; scalar_tac
  · split
    · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]; rintro ⟨-, h, -⟩; scalar_tac
    · step as ⟨ x, hx ⟩
      split
      · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
        rintro ⟨-, -, -, h0, -, -⟩
        apply h0 (by scalar_tac)
        simp [bv, ← hx]; scalar_tac
      · step as ⟨ i1, hi1 ⟩
        step as ⟨ y, hy ⟩
        split
        · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
          rintro ⟨-, -, -, -, hl, -⟩
          have hl2 : s.length - 1 < s.val.length := by scalar_tac
          apply hl (by scalar_tac)
          rw [bv_getElem]
          have : s.val[s.length - 1] = y := by rw [hy]; congr 1; scalar_tac
          rw [this]; scalar_tac
        · step with username.bytes_ok_spec as ⟨ b, hb ⟩
          rw [hb]
          have hx0 : (bv s)[0]'(by simp; scalar_tac) ≠ 45 := by
            simp [bv, ← hx]; scalar_tac
          have hl2 : s.length - 1 < s.val.length := by scalar_tac
          have hyl : (bv s)[s.length - 1]'(by simp; scalar_tac) ≠ 45 := by
            have : s.val[s.length - 1] = y := by rw [hy]; congr 1; scalar_tac
            rw [bv_getElem, this]; scalar_tac
          constructor
          · rintro ⟨ha, hd⟩
            refine ⟨by scalar_tac, by scalar_tac, fun j hj => ?_, fun _ => hx0, fun _ => ?_,
              fun j hj => ?_⟩
            · simp only [bv_getElem]; exact ha j (by simpa using hj) (by simpa using hj)
            · simpa using hyl
            · simp only [bv_getElem]
              exact hd j (by simp at hj; scalar_tac) (by simp at hj; scalar_tac)
          · rintro ⟨-, -, ha, -, -, hd⟩
            refine ⟨fun j hj _ => ?_, fun j hj _ => ?_⟩
            · have := ha j (by simpa using hj); simpa using this
            · have := hd j (by simp; scalar_tac); simpa using this

theorem bv_eq_iff (s : Slice U8) (l : List U8) : s.val = l ↔ bv s = l.map (·.val) := by
  unfold bv
  constructor
  · rintro h; rw [h]
  · intro h
    exact List.map_injective_iff.2 (fun a b hab => (UScalar.eq_equiv a b).2 hab) h

theorem lit_val {n : Usize} (l : List U8) (h : l.length = n.val) :
    (Array.to_slice (Array.make n l h)).val = l := by simp [Array.to_slice]

theorem reserved_at {s : Slice U8} {i : Usize} {k : ℕ} (heq : i.val = k)
    (hk : k < Accounts.reservedWords.length) {l : List U8}
    (hl : Accounts.reservedWords[k] = l.map (·.val)) :
    (s.val = l ↔ ∃ h : i.val < Accounts.reservedWords.length,
      bv s = Accounts.reservedWords[i.val]) := by
  subst heq
  rw [bv_eq_iff, ← hl]
  exact ⟨fun h => ⟨hk, h⟩, fun ⟨_, h⟩ => h⟩

@[step]
theorem username.www_spec (s : Slice U8) :
    username.www s ⦃ r => r = true ↔ s.val = [119#u8, 119#u8, 119#u8] ⦄ := by
  unfold username.www
  simp only []
  split
  · step as ⟨ a, ha ⟩
    split
    · step as ⟨ b, hb ⟩
      split
      · step as ⟨ c, hc ⟩
        have hl : s.val.length = 3 := by scalar_tac
        obtain ⟨x, y, z, hs⟩ := List.length_eq_three.1 hl
        simp only [hs, List.getElem_cons_zero, List.getElem_cons_succ] at ha hb hc
        subst ha hb hc
        simp_all
      · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
        intro h; simp [h] at hb; subst hb; simp_all
    · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
      intro h; simp [h] at ha; subst ha; simp_all
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
    intro h; simp [Slice.len, h] at *

/-- `reserved_is s i`: `s` is the `i`-th reserved word. -/
@[step]
theorem username.reserved_is_spec (s : Slice U8) (i : Usize) :
    username.reserved_is s i ⦃ r => r = true ↔ ∃ h : i.val < Accounts.reservedWords.length,
      bv s = Accounts.reservedWords[i.val] ⦄ := by
  unfold username.reserved_is
  split
  all_goals first
    | (simp only [lift, bind_ok]
       step with username.same_spec as ⟨ r, hr ⟩
       rw [hr, lit_val]
       exact reserved_at ‹i.val = _› (by decide) (by rfl))
    | (step with username.www_spec as ⟨ r, hr ⟩
       rw [hr]
       exact reserved_at ‹i.val = _› (by decide) (by rfl))
    | (rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists]
       intro h; have : Accounts.reservedWords.length = 96 := rfl
       simp only [imp_false] at *
       omega)

theorem reserved_length : Accounts.reservedWords.length = 96 := rfl

@[step]
theorem username.reserved_below_loop_spec (s : Slice U8) (n i : Usize) (hn : n.val ≤ 96)
    (hi : i.val ≤ n.val) :
    username.reserved_below_loop s n i ⦃ r => r = true ↔
      ∃ j, i.val ≤ j ∧ j < n.val ∧ ∃ h : j < Accounts.reservedWords.length,
        bv s = Accounts.reservedWords[j] ⦄ := by
  unfold username.reserved_below_loop
  split
  · step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      rw [WP.spec_ok]; simp only [true_iff]
      obtain ⟨h, he⟩ := hb.1 hbt
      exact ⟨i.val, le_rfl, by scalar_tac, h, he⟩
    · rename_i hbf
      step as ⟨ i1, hi1 ⟩
      step as ⟨ r, hr ⟩
      rw [hr]
      constructor
      · rintro ⟨j, hj, hjn, h, he⟩; exact ⟨j, by omega, hjn, h, he⟩
      · rintro ⟨j, hj, hjn, h, he⟩
        refine ⟨j, ?_, hjn, h, he⟩
        rcases Nat.lt_or_ge j (i.val + 1) with hlt | hge
        · have : j = i.val := by omega
          subst this; exact absurd (hb.2 ⟨h, he⟩) hbf
        · omega
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists, not_and]
    intro j hj hjn; scalar_tac
termination_by n.val - i.val
decreasing_by all_goals scalar_decr_tac

theorem mem_take_iff (l : List (List ℕ)) (n : ℕ) (x : List ℕ) :
    x ∈ l.take n ↔ ∃ j, j < n ∧ ∃ h : j < l.length, x = l[j] := by
  rw [List.mem_iff_getElem]
  constructor
  · rintro ⟨j, hj, he⟩
    simp only [List.length_take] at hj
    exact ⟨j, by omega, by omega, by rw [← he, List.getElem_take]⟩
  · rintro ⟨j, hjn, hj, he⟩
    exact ⟨j, by simp; omega, by rw [he, List.getElem_take]⟩

/-- `reserved_below s n`: `s` is one of the first `n` reserved words. -/
@[step]
theorem username.reserved_below_spec (s : Slice U8) (n : Usize) (hn : n.val ≤ 96) :
    username.reserved_below s n ⦃ r => r = true ↔ bv s ∈ Accounts.reservedWords.take n.val ⦄ := by
  unfold username.reserved_below
  step as ⟨ r, hr ⟩
  rw [hr, mem_take_iff]
  constructor
  · rintro ⟨j, -, hjn, h, he⟩; exact ⟨j, hjn, h, he⟩
  · rintro ⟨j, hjn, h, he⟩; exact ⟨j, by simp, hjn, h, he⟩

/-- `reserved` is membership in the model's reserved words. -/
@[step]
theorem username.reserved_spec (s : Slice U8) :
    username.reserved s ⦃ r => r = true ↔ bv s ∈ Accounts.reservedWords ⦄ := by
  unfold username.reserved
  simp only [username.RESERVED_COUNT]
  step as ⟨ r, hr ⟩
  rw [hr, List.take_of_length_le (by simp [reserved_length])]

/-- `looks` is the model's `Looks`. -/
@[step]
theorem username.looks_spec (b c : U8) :
    username.looks b c ⦃ r => r = true ↔ Accounts.Looks b.val c.val ⦄ := by
  unfold username.looks Accounts.Looks
  have e : ∀ x y : U8, x = y ↔ x.val = y.val := fun x y =>
    ⟨fun h => by rw [h], fun h => (UScalar.eq_equiv x y).2 h⟩
  split_ifs <;> simp_all [e] <;> omega

theorem bv_getD (s : Slice U8) (n : ℕ) (h : n < s.length) :
    (bv s).getD n 0 = (s.val[n]'(by scalar_tac)).val := by
  simp [bv, List.getD_eq_getElem?_getD, List.getElem?_map, List.getElem?_eq_getElem (by scalar_tac : n < s.val.length)]

@[step]
theorem username.stem_at_loop_spec (s w : Slice U8) (k j : Usize) (hj : j.val ≤ w.length)
    (hfit : w.length + k.val ≤ s.length) :
    username.stem_at_loop s k w j ⦃ r => r = true ↔ ∀ i < w.length, j.val ≤ i →
      Accounts.Looks ((bv s).getD (i + k.val) 0) ((bv w).getD i 0) ⦄ := by
  unfold username.stem_at_loop
  simp only []
  split
  · rename_i hjl
    step as ⟨ n, hn ⟩
    step as ⟨ x, hx ⟩
    step as ⟨ y, hy ⟩
    step as ⟨ b, hb ⟩
    have hgx : (bv s).getD (j.val + k.val) 0 = x.val := by
      rw [bv_getD s _ (by scalar_tac), hx]; congr 2; scalar_tac
    have hgy : (bv w).getD j.val 0 = y.val := by
      rw [bv_getD w _ (by scalar_tac), hy]
    split
    · rename_i hbt
      step as ⟨ j1, hj1 ⟩
      step as ⟨ r, hr ⟩
      rw [hr]
      constructor
      · intro hall i hi hji
        rcases Nat.lt_or_ge i (j.val + 1) with hlt | hge
        · have : i = j.val := by omega
          subst this; rw [hgx, hgy]; exact hb.1 hbt
        · exact hall i hi (by omega)
      · intro hall i hi hji; exact hall i hi (by omega)
    · rename_i hbf
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_forall]
      refine ⟨j.val, by scalar_tac, le_rfl, ?_⟩
      rw [hgx, hgy]; intro hl; exact hbf (hb.2 hl)
  · rw [WP.spec_ok]; simp only [true_iff]
    intro i hi hji; scalar_tac
termination_by w.length - j.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem username.stem_at_spec (s w : Slice U8) (k : Usize)
    (hfit : w.length + k.val ≤ s.length) :
    username.stem_at s k w ⦃ r => r = true ↔ Accounts.StemAt (bv s) (bv w) k.val ⦄ := by
  unfold username.stem_at
  step as ⟨ r, hr ⟩
  rw [hr]; unfold Accounts.StemAt
  simp only [bv_length]
  constructor
  · intro h; exact ⟨hfit, fun i hi => h i hi (by simp)⟩
  · rintro ⟨-, h⟩ i hi _; exact h i hi

@[step]
theorem username.contains_loop_spec (s w : Slice U8) (k : Usize) (hw0 : 0 < w.length)
    (hw : w.length ≤ s.length)
    (hk : k.val + w.length ≤ s.length + 1) :
    username.contains_loop s w k ⦃ r => r = true ↔
      ∃ m, k.val ≤ m ∧ Accounts.StemAt (bv s) (bv w) m ⦄ := by
  unfold username.contains_loop
  simp only []
  step as ⟨ d, hd ⟩
  split
  · rename_i hkd
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      rw [WP.spec_ok]; simp only [true_iff]
      exact ⟨k.val, le_rfl, hb.1 hbt⟩
    · rename_i hbf
      have : s.length ≤ Usize.max := by scalar_tac
      step as ⟨ k1, hk1 ⟩
      step as ⟨ r, hr ⟩
      rw [hr]
      constructor
      · rintro ⟨m, hm, h⟩; exact ⟨m, by omega, h⟩
      · rintro ⟨m, hm, h⟩
        refine ⟨m, ?_, h⟩
        rcases Nat.lt_or_ge m (k.val + 1) with hlt | hge
        · have : m = k.val := by omega
          subst this; exact absurd (hb.2 h) hbf
        · omega
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists, not_and]
    rintro m hm ⟨hl, -⟩
    simp only [bv_length] at hl
    scalar_tac
termination_by s.length + 1 - k.val
decreasing_by all_goals scalar_decr_tac

/-- `contains s w`: `w` can be read somewhere in `s`. -/
@[step]
theorem username.contains_spec (s w : Slice U8) (hw0 : 0 < w.length) :
    username.contains s w ⦃ r => r = true ↔
      ∃ k < (bv s).length + 1, Accounts.StemAt (bv s) (bv w) k ⦄ := by
  unfold username.contains
  simp only []
  split
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists, not_and]
    rintro k - ⟨hl, -⟩; simp only [bv_length] at hl; scalar_tac
  · step as ⟨ r, hr ⟩
    rw [hr]
    constructor
    · rintro ⟨m, -, h⟩; exact ⟨m, by have := h.1; simp only [bv_length] at this ⊢; omega, h⟩
    · rintro ⟨m, -, h⟩; exact ⟨m, by omega, h⟩

theorem stem_lit {s : Slice U8} {i : Usize} {k : ℕ} (heq : i.val = k)
    (hk : k < Accounts.stems.length) {w : Slice U8}
    (hl : Accounts.stems[k] = bv w) :
    ((∃ m < (bv s).length + 1, Accounts.StemAt (bv s) (bv w) m) ↔
      ∃ h : i.val < Accounts.stems.length,
        ∃ m < (bv s).length + 1, Accounts.StemAt (bv s) Accounts.stems[i.val] m) := by
  subst heq; rw [← hl]
  exact ⟨fun h => ⟨hk, h⟩, fun ⟨_, h⟩ => h⟩

/-- `stem_is s i`: `s` holds the `i`-th stem. -/
@[step]
theorem username.stem_is_spec (s : Slice U8) (i : Usize) :
    username.stem_is s i ⦃ r => r = true ↔ ∃ h : i.val < Accounts.stems.length,
      ∃ m < (bv s).length + 1, Accounts.StemAt (bv s) Accounts.stems[i.val] m ⦄ := by
  unfold username.stem_is
  split
  all_goals first
    | (simp only [lift, bind_ok]
       step with username.contains_spec as ⟨ r, hr ⟩
       all_goals first
         | (rw [hr]; exact stem_lit ‹i.val = _› (by decide) (by simp [bv, Array.to_slice]; rfl))
         | simp [Array.to_slice])
    | (rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists]
       intro h; have : Accounts.stems.length = 5 := rfl
       simp only [imp_false] at *
       omega)

theorem stems_length : Accounts.stems.length = 5 := rfl

@[step]
theorem username.has_stem_loop_spec (s : Slice U8) (i : Usize) (hi : i.val ≤ 5) :
    username.has_stem_loop s i ⦃ r => r = true ↔
      ∃ j, i.val ≤ j ∧ ∃ h : j < Accounts.stems.length,
        ∃ m < (bv s).length + 1, Accounts.StemAt (bv s) Accounts.stems[j] m ⦄ := by
  unfold username.has_stem_loop
  simp only [username.STEM_COUNT]
  split
  · step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      rw [WP.spec_ok]; simp only [true_iff]
      obtain ⟨h, he⟩ := hb.1 hbt
      exact ⟨i.val, le_rfl, h, he⟩
    · rename_i hbf
      step as ⟨ i1, hi1 ⟩
      step as ⟨ r, hr ⟩
      rw [hr]
      constructor
      · rintro ⟨j, hj, h, he⟩; exact ⟨j, by omega, h, he⟩
      · rintro ⟨j, hj, h, he⟩
        refine ⟨j, ?_, h, he⟩
        rcases Nat.lt_or_ge j (i.val + 1) with hlt | hge
        · have : j = i.val := by omega
          subst this; exact absurd (hb.2 ⟨h, he⟩) hbf
        · omega
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists, not_and]
    intro j hj h; rw [stems_length] at h; scalar_tac
termination_by 5 - i.val
decreasing_by all_goals scalar_decr_tac

/-- `has_stem` is the model's `HasStem`. -/
@[step]
theorem username.has_stem_spec (s : Slice U8) :
    username.has_stem s ⦃ r => r = true ↔ Accounts.HasStem (bv s) ⦄ := by
  unfold username.has_stem Accounts.HasStem
  step as ⟨ r, hr ⟩
  rw [hr]
  constructor
  · rintro ⟨j, -, h, he⟩; exact ⟨_, List.getElem_mem h, he⟩
  · rintro ⟨t, ht, he⟩
    obtain ⟨j, h, rfl⟩ := List.getElem_of_mem ht
    exact ⟨j, by simp, h, he⟩

/-- The tie to the model: `username::valid` decides exactly `Accounts.ValidName`, the rule for a
new name. -/
@[step]
theorem username.valid_spec (s : Slice U8) :
    username.valid s ⦃ r => r = true ↔ Accounts.ValidName (bv s) ⦄ := by
  unfold username.valid Accounts.ValidName
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ c, hc ⟩
    split
    · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
      exact fun _ h => absurd (hc.1 ‹_›) h
    · step as ⟨ d, hd ⟩
      simp only [decide_eq_true_eq]
      constructor
      · intro h
        exact ⟨hb.1 ‹_›, fun hm => ‹¬ c = true› (hc.2 hm), fun hs => h (hd.2 hs)⟩
      · rintro ⟨-, -, hs⟩ hd'; exact hs (hd.1 hd')
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
    exact fun h => absurd (hb.2 h) ‹_›

/-- `username::standing` decides exactly `Accounts.StandingName`, the rule a name in the log
keeps. -/
@[step]
theorem username.standing_spec (s : Slice U8) :
    username.standing s ⦃ r => r = true ↔ Accounts.StandingName (bv s) ⦄ := by
  unfold username.standing Accounts.StandingName Accounts.reservedBefore
  step as ⟨ b, hb ⟩
  split
  · simp only [username.RESERVED_BEFORE]
    step as ⟨ c, hc ⟩
    simp only [decide_eq_true_eq]
    constructor
    · intro h; exact ⟨hb.1 ‹_›, fun hm => h (hc.2 hm)⟩
    · rintro ⟨-, hm⟩ hc'; exact hm (hc.1 hc')
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
    exact fun h => absurd (hb.2 h) ‹_›

@[step]
theorem username.copy_bytes_loop_spec (s : Slice U8) (v : alloc.vec.Vec U8) (i : Usize)
    (hi : i.val ≤ s.length) (hv : v.val = s.val.take i.val) :
    username.copy_bytes_loop s v i ⦃ r => r.val = s.val ⦄ := by
  unfold username.copy_bytes_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have hvl : v.length < Usize.max := by
      have := s.property; simp [alloc.vec.Vec.length, hv]; scalar_tac
    step as ⟨ v1, hv1 ⟩
    step as ⟨ i3, hi3 ⟩
    step
    all_goals first | scalar_tac |
      (rw [hv1, hv, hi3, hx]; exact (List.take_succ_eq_append_getElem (by scalar_tac)).symm)
  · rw [WP.spec_ok, hv]; simp; scalar_tac
termination_by s.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem username.copy_bytes_spec (s : Slice U8) :
    username.copy_bytes s ⦃ r => r.val = s.val ⦄ := by
  unfold username.copy_bytes
  step <;> first | assumption | simp

/-- `Name::new`: a name exactly when the bytes are valid, holding those bytes. -/
@[step]
theorem username.Name.new_spec (s : Slice U8) :
    username.Name.new s ⦃ r => (∀ n, r = some n → n.bytes.val = s.val ∧ Accounts.ValidName (bv s)) ∧
      (r = none ↔ ¬ Accounts.ValidName (bv s)) ⦄ := by
  unfold username.Name.new
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ v, hv ⟩
    simp only [Option.some.injEq, reduceCtorEq, false_iff, not_not]
    exact ⟨fun n hn => by subst hn; exact ⟨hv, hb.1 ‹_›⟩, hb.1 ‹_›⟩
  · rw [WP.spec_ok]
    simp only [reduceCtorEq, false_imp_iff, implies_true, true_iff, true_and]
    exact fun h => ‹¬ b = true› (hb.2 h)

/-- `Name::stored`: a name exactly when the bytes stand, holding those bytes. -/
@[step]
theorem username.Name.stored_spec (s : Slice U8) :
    username.Name.stored s ⦃ r => (∀ n, r = some n → n.bytes.val = s.val ∧ Accounts.StandingName (bv s)) ∧
      (r = none ↔ ¬ Accounts.StandingName (bv s)) ⦄ := by
  unfold username.Name.stored
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ v, hv ⟩
    simp only [Option.some.injEq, reduceCtorEq, false_iff, not_not]
    exact ⟨fun n hn => by subst hn; exact ⟨hv, hb.1 ‹_›⟩, hb.1 ‹_›⟩
  · rw [WP.spec_ok]
    simp only [reduceCtorEq, false_imp_iff, implies_true, true_iff, true_and]
    exact fun h => ‹¬ b = true› (hb.2 h)

@[step]
theorem username.Name.impl.bytes_spec (n : username.Name) :
    username.Name.impl.bytes n ⦃ r => r.val = n.bytes.val ⦄ := by
  unfold username.Name.impl.bytes; simp

/-- `same_name` is equality of the names' bytes. -/
theorem username.same_name_spec (a b : username.Name) :
    username.same_name a b ⦃ r => r = true ↔ a.bytes.val = b.bytes.val ⦄ := by
  unfold username.same_name
  step as ⟨ r, hr ⟩
  simpa using hr

end AccountsCore
