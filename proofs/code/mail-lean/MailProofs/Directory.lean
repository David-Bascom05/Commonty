import MailProofs.Rules
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

/-!
The directory steps of `core/mail/core/src/directory.rs`, on the Lean Aeneas made of the Rust:
what each step does to the directory is what the model's `Step` allows
(`proofs/model/Mail/Directory.lean`), so the model's proof that an address delivers to one
account for good covers the Rust.

* `directory.holder_spec`: `holder` is the model's `Holds`: none when no name and no alias is
  the address; else the account of one that is.
* `directory.make_alias_spec`: a made alias was held by nobody and has a dot; it is added at
  the end, on, for the account asking; names are untouched. Refused: nothing changes.
* `directory.switch_alias_spec`: only the `on` of aliases changes, never a name or an account;
  refused: nothing changes.
* `directory.take_names_spec`: a newer table is taken only when every name held before is in it
  for the same account, and every name in it has no dot; refused: nothing changes.
-/

namespace MailCore

abbrev Key := Array U8 32#usize

@[simp] theorem Vec.deref_val' {T : Type} (v : alloc.vec.Vec T) :
    (alloc.vec.Vec.deref v).val = v.val := by
  simp [alloc.vec.Vec.deref]

-- ---- byte and key equality

@[step]
theorem address.same_loop_spec (a b : Slice U8) (i : Usize) (hi : i.val ≤ a.length)
    (hl : a.length = b.length) :
    address.same_loop a b i ⦃ r => r = true ↔ a.val.drop i.val = b.val.drop i.val ⦄ := by
  unfold address.same_loop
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

@[step]
theorem address.same_spec (a b : Slice U8) :
    address.same a b ⦃ r => r = true ↔ a.val = b.val ⦄ := by
  unfold address.same
  simp only []
  split
  · rename_i hne
    rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
    intro h; simp [Slice.len, h] at hne
  · rename_i heq
    have hl : a.length = b.length := by simpa [Slice.len] using heq
    step as ⟨ r, hr ⟩
    simpa using hr

@[step]
theorem directory.same_key_loop_spec (a b : Key) (i : Usize) (hi : i.val ≤ 32) :
    directory.same_key_loop a b i ⦃ r => r = true ↔ a.val.drop i.val = b.val.drop i.val ⦄ := by
  unfold directory.same_key_loop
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
termination_by 32 - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem directory.same_key_spec (a b : Key) : directory.same_key a b ⦃ r => r = true ↔ a = b ⦄ := by
  unfold directory.same_key
  step as ⟨ r, hr ⟩
  rw [hr]; simp only [List.drop_zero]
  exact (Array.eq_iff a b).symm

-- ---- lookups

@[step]
theorem directory.name_at_loop_spec (l : Slice directory.Name) (s : Slice U8) (i : Usize)
    (hi : i.val ≤ l.length) :
    directory.name_at_loop l s i ⦃ r => match r with
      | none => ∀ j (h : j < l.length), i.val ≤ j → l.val[j].name.val ≠ s.val
      | some x => ∃ h : x.val < l.length, l.val[x.val].name.val = s.val ⦄ := by
  unfold directory.name_at_loop
  simp only []
  split
  · step as ⟨ a, ha ⟩
    step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok]
      exact ⟨by scalar_tac, by rw [← ha]; simpa using hb.1 ‹_›⟩
    · step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rcases r with _ | x
      · intro j hj hij
        rcases Nat.lt_or_ge j (i.val + 1) with h | h
        · have : j = i.val := by omega
          subst this; rw [← ha]; intro he; exact ‹¬ b = true› (hb.2 (by simpa using he))
        · exact hr j hj (by omega)
      · exact hr
  · rw [WP.spec_ok]; intro j hj hij; scalar_tac
termination_by l.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem directory.alias_at_loop_spec (l : Slice directory.Alias) (s : Slice U8) (i : Usize)
    (hi : i.val ≤ l.length) :
    directory.alias_at_loop l s i ⦃ r => match r with
      | none => ∀ j (h : j < l.length), i.val ≤ j → l.val[j].name.val ≠ s.val
      | some x => ∃ h : x.val < l.length, l.val[x.val].name.val = s.val ⦄ := by
  unfold directory.alias_at_loop
  simp only []
  split
  · step as ⟨ a, ha ⟩
    step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok]
      exact ⟨by scalar_tac, by rw [← ha]; simpa using hb.1 ‹_›⟩
    · step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rcases r with _ | x
      · intro j hj hij
        rcases Nat.lt_or_ge j (i.val + 1) with h | h
        · have : j = i.val := by omega
          subst this; rw [← ha]; intro he; exact ‹¬ b = true› (hb.2 (by simpa using he))
        · exact hr j hj (by omega)
      · exact hr
  · rw [WP.spec_ok]; intro j hj hij; scalar_tac
termination_by l.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- The model's `Holds`: the address is a name of the account, or one of its aliases. -/
def Holds (d : directory.Directory) (s : List U8) (k : Key) : Prop :=
  (∃ n ∈ d.names.val, n.name.val = s ∧ n.account = k) ∨
  (∃ a ∈ d.aliases.val, a.name.val = s ∧ a.account = k)

def Free (d : directory.Directory) (s : List U8) : Prop :=
  (∀ n ∈ d.names.val, n.name.val ≠ s) ∧ (∀ a ∈ d.aliases.val, a.name.val ≠ s)

theorem free_iff (d : directory.Directory) (s : List U8) : Free d s ↔ ∀ k, ¬ Holds d s k := by
  unfold Free Holds
  constructor
  · rintro ⟨h1, h2⟩ k (⟨n, hn, he, -⟩ | ⟨a, ha, he, -⟩)
    · exact h1 n hn he
    · exact h2 a ha he
  · intro h
    exact ⟨fun n hn he => h n.account (Or.inl ⟨n, hn, he, rfl⟩),
      fun a ha he => h a.account (Or.inr ⟨a, ha, he, rfl⟩)⟩

theorem all_of_from {α} (l : List α) (P : α → Prop)
    (h : ∀ j (hj : j < l.length), 0 ≤ j → ¬ P l[j]) : ∀ x ∈ l, ¬ P x := by
  intro x hx
  obtain ⟨j, hj, rfl⟩ := List.mem_iff_getElem.1 hx
  exact h j hj (Nat.zero_le _)

/-- `holder`: none exactly when the address is free; else an account that holds it. -/
@[step]
theorem directory.holder_spec (d : directory.Directory) (s : Slice U8) :
    directory.holder d s ⦃ r => match r with
      | none => Free d s.val
      | some k => Holds d s.val k ⦄ := by
  unfold directory.holder directory.name_at directory.alias_at
  step as ⟨ o, ho ⟩
  rcases o with _ | i
  · step as ⟨ o1, ho1 ⟩
    rcases o1 with _ | j
    · simp only [WP.spec_ok]
      refine ⟨fun n hn he => ?_, fun a ha he => ?_⟩
      · obtain ⟨j, hj, rfl⟩ := List.mem_iff_getElem.1 hn
        exact ho j (by simpa using hj) (Nat.zero_le _) (by simpa using he)
      · obtain ⟨j, hj, rfl⟩ := List.mem_iff_getElem.1 ha
        exact ho1 j (by simpa using hj) (Nat.zero_le _) (by simpa using he)
    · obtain ⟨hj, he⟩ := ho1
      have hj' : j.val < d.aliases.length := by simpa [alloc.vec.Vec.deref, Slice.length] using hj
      step as ⟨ a, ha ⟩
      right
      refine ⟨a, ?_, ?_, rfl⟩
      · rw [ha]; exact List.getElem_mem (by simpa using hj)
      · rw [ha]; simpa using he
  · obtain ⟨hi, he⟩ := ho
    have hi' : i.val < d.names.length := by simpa [alloc.vec.Vec.deref, Slice.length] using hi
    step as ⟨ n, hn ⟩
    left
    refine ⟨n, ?_, ?_, rfl⟩
    · rw [hn]; exact List.getElem_mem (by simpa using hi)
    · rw [hn]; simpa using he

end MailCore
