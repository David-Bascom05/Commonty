import MailProofs.Directory
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

/-!
A newer names table (`check_names`, `take_names` in `directory.rs`), on the Rust: taken only
when its names are usernames (so none holds a dot), each named once, and every name held before
is in it for the same account; refused, nothing changes. These are the guards of the model's
`Step.names` (`proofs/model/Mail/Directory.lean`).
-/

namespace MailCore

/-- The guards of the model's names step, on a table. -/
def Kept (old new : List directory.Name) : Prop :=
  ∀ o ∈ old, ∃ n ∈ new, n.name.val = o.name.val ∧ n.account = o.account

def Dotless (new : List directory.Name) : Prop :=
  ∀ n ∈ new, 46 ∉ n.name.val.map (·.val)

def Once (new : List directory.Name) : Prop :=
  ∀ i j (hi : i < new.length) (hj : j < new.length), i ≠ j → new[i].name.val ≠ new[j].name.val

@[step]
theorem directory.names_shaped_loop_spec (l : Slice directory.Name) (i : Usize)
    (hi : i.val ≤ l.length) :
    directory.names_shaped_loop l i ⦃ r => r = .Ok () →
      ∀ j (h : j < l.length), i.val ≤ j → 46 ∉ l.val[j].name.val.map (·.val) ⦄ := by
  unfold directory.names_shaped_loop
  simp only []
  split
  · step as ⟨ n, hn ⟩
    step with address.username_ok_no_dot as ⟨ b, hb ⟩
    split
    · step as ⟨ i2, hi2 ⟩
      apply WP.spec_mono (directory.names_shaped_loop_spec l i2 (by scalar_tac))
      intro r hr hok j hj hij
      rcases Nat.lt_or_ge j (i.val + 1) with h | h
      · have : j = i.val := by omega
        subst this
        have := hb ‹_›
        simpa [bv, hn] using this
      · exact hr hok j hj (by omega)
    · simp
  · simp only [WP.spec_ok]; intro _ j hj hij; scalar_tac
termination_by l.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem directory.seen_before_loop_spec (l : Slice directory.Name) (i j : Usize)
    (hi : i.val < l.length) (hj : j.val ≤ i.val) :
    directory.seen_before_loop l i j ⦃ r => r = false →
      ∀ m (h : m < i.val), j.val ≤ m →
        (l.val[m]'(by scalar_tac)).name.val ≠ (l.val[i.val]'(by scalar_tac)).name.val ⦄ := by
  unfold directory.seen_before_loop
  split
  · step as ⟨ n, hn ⟩
    step as ⟨ n1, hn1 ⟩
    step as ⟨ b, hb ⟩
    split
    · simp
    · step as ⟨ j1, hj1 ⟩
      apply WP.spec_mono (directory.seen_before_loop_spec l i j1 hi (by scalar_tac))
      intro r hr hf m hm hjm
      rcases Nat.lt_or_ge m (j.val + 1) with h | h
      · have : m = j.val := by omega
        subst this
        intro he
        exact ‹¬ b = true› (hb.2 (by simpa [hn, hn1] using he))
      · exact hr hf m hm (by omega)
  · simp only [WP.spec_ok]; intro _ m hm hjm; scalar_tac
termination_by i.val - j.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem directory.names_once_loop_spec (l : Slice directory.Name) (i : Usize)
    (hi : i.val ≤ l.length) :
    directory.names_once_loop l i ⦃ r => r = .Ok () →
      ∀ k (hk : k < l.length), i.val ≤ k → ∀ m (h : m < k),
        (l.val[m]'(by scalar_tac)).name.val ≠ l.val[k].name.val ⦄ := by
  unfold directory.names_once_loop directory.seen_before
  simp only []
  split
  · step as ⟨ b, hb ⟩
    split
    · simp
    · step as ⟨ i2, hi2 ⟩
      apply WP.spec_mono (directory.names_once_loop_spec l i2 (by scalar_tac))
      intro r hr hok k hk hik m hm
      rcases Nat.lt_or_ge k (i.val + 1) with h | h
      · have : k = i.val := by omega
        subst this
        exact hb (by simpa using ‹¬ b = true›) m hm (Nat.zero_le _)
      · exact hr hok k hk (by omega) m hm
  · simp only [WP.spec_ok]; intro _ k hk hik; scalar_tac
termination_by l.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem directory.names_kept_loop_spec (old new : Slice directory.Name) (i : Usize)
    (hi : i.val ≤ old.length) :
    directory.names_kept_loop old new i ⦃ r => r = .Ok () →
      ∀ j (h : j < old.length), i.val ≤ j →
        ∃ n ∈ new.val, n.name.val = old.val[j].name.val ∧ n.account = old.val[j].account ⦄ := by
  unfold directory.names_kept_loop directory.name_at
  simp only []
  split
  · step as ⟨ o, ho ⟩
    step as ⟨ x, hx ⟩
    rcases x with _ | x
    · simp
    · obtain ⟨hxl, hxe⟩ := hx
      step as ⟨ n1, hn1 ⟩
      step as ⟨ b, hb ⟩
      split
      · step as ⟨ i2, hi2 ⟩
        apply WP.spec_mono (directory.names_kept_loop_spec old new i2 (by scalar_tac))
        intro r hr hok j hj hij
        rcases Nat.lt_or_ge j (i.val + 1) with h | h
        · have : j = i.val := by omega
          subst this
          refine ⟨n1, ?_, ?_, ?_⟩
          · rw [hn1]; exact List.getElem_mem (by simpa using hxl)
          · rw [hn1, ← ho]; simpa using hxe
          · rw [← ho]; exact hb.1 ‹_›
        · exact hr hok j hj (by omega)
      · simp
  · simp only [WP.spec_ok]; intro _ j hj hij; scalar_tac
termination_by old.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `take_names`: a table is taken only as the model's names step allows. -/
theorem directory.take_names_spec (d : directory.Directory) (new : alloc.vec.Vec directory.Name) :
    directory.take_names d new ⦃ p =>
      (p.1 = .Ok () → p.2.names = new ∧ p.2.aliases = d.aliases ∧
        Kept d.names.val new.val ∧ Dotless new.val ∧ Once new.val) ∧
      (p.1 ≠ .Ok () → p.2 = d) ⦄ := by
  unfold directory.take_names directory.check_names directory.names_shaped directory.names_once
    directory.names_kept
  step as ⟨ r, hr ⟩
  rcases r with _ | e
  · step as ⟨ r1, hr1 ⟩
    rcases r1 with _ | e1
    · step as ⟨ r2, hr2 ⟩
      rcases r2 with _ | e2
      · simp only [WP.spec_ok, ne_eq, not_true_eq_false, IsEmpty.forall_iff, and_true, true_and,
          forall_const]
        refine ⟨?_, ?_, ?_⟩
        · intro o ho
          obtain ⟨j, hj, rfl⟩ := List.mem_iff_getElem.1 ho
          simpa using hr2 rfl j (by simpa using hj) (Nat.zero_le _)
        · intro n hn
          obtain ⟨j, hj, rfl⟩ := List.mem_iff_getElem.1 hn
          simpa using hr rfl j (by simpa using hj) (Nat.zero_le _)
        · intro i j hi hj hij
          rcases Nat.lt_or_gt_of_ne hij with h | h
          · simpa using hr1 rfl j (by simpa using hj) (Nat.zero_le _) i h
          · intro he
            apply hr1 rfl i (by simpa using hi) (Nat.zero_le _) j h
            simpa using he.symm
      · simp
    · simp
  · simp

end MailCore
