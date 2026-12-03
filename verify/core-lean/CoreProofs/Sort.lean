import CoreProofs.Order
open Aeneas Aeneas.Std Result

namespace StorageCore

theorem swap_val (s : Slice U64) (a b : Usize) (ha : a.val < s.length) (hb : b.val < s.length) :
    core.slice.Slice.swap s a b ⦃ s' =>
      s'.val = (s.val.set a.val s.val[b.val]).set b.val s.val[a.val] ⦄ := by
  unfold core.slice.Slice.swap
  step*
  simp_all

theorem adj_swap (S T : List U64) (x y : U64) :
    ((S ++ y :: x :: T).set S.length (S ++ y :: x :: T)[S.length + 1]!).set (S.length + 1)
      (S ++ y :: x :: T)[S.length]! = S ++ x :: y :: T := by
  simp [List.set_append_right, List.getElem!_eq_getElem?_getD, List.getElem?_append_right]

/-- Ascending by value. -/
def Asc (l : List U64) : Prop := l.Pairwise (fun a b => a.val ≤ b.val)

theorem asc_append {A B : List U64} : Asc (A ++ B) ↔ Asc A ∧ Asc B ∧ ∀ a ∈ A, ∀ b ∈ B, a.val ≤ b.val := by
  simp [Asc, List.pairwise_append]

theorem asc_cons {x : U64} {A : List U64} : Asc (x :: A) ↔ (∀ a ∈ A, x.val ≤ a.val) ∧ Asc A := by
  simp [Asc, List.pairwise_cons]

@[step]
theorem order.sort_u64_loop0_loop0_spec (list : Slice U64) (j : Usize)
    (S1 S2 rest : List U64) (x : U64)
    (hl : list.val = S1 ++ x :: S2 ++ rest) (hj : j.val = S1.length)
    (hasc : Asc (S1 ++ S2)) (hx : ∀ y ∈ S2, x.val < y.val) :
    order.sort_u64_loop0_loop0 list j ⦃ r =>
      ∃ P, r.val = P ++ rest ∧ Asc P ∧ P.Perm (S1 ++ x :: S2) ⦄ := by
  unfold order.sort_u64_loop0_loop0
  have hlen : list.length = S1.length + 1 + S2.length + rest.length := by
    simp [Slice.length, hl]; omega
  split
  · obtain ⟨S1', y, rfl⟩ : ∃ S1' y, S1 = S1' ++ [y] := by
      rcases List.eq_nil_or_concat S1 with h | ⟨L, b, h⟩
      · subst h; simp at hj; scalar_tac
      · exact ⟨L, b, by simpa using h⟩
    simp only [List.length_append, List.length_singleton] at hj hlen
    step as ⟨ i, hi ⟩
    step as ⟨ a, ha ⟩
    step as ⟨ b, hb ⟩
    have hav : a = y := by
      rw [ha]; simp only [hl, hi, hj]
      simp [List.getElem_append_left, List.getElem_append_right]
    have hbv : b = x := by
      rw [hb]; simp only [hl, hj]
      simp [List.getElem_append_left, List.getElem_append_right]
    split
    · rename_i hgt
      have hyx : x.val < y.val := by rw [← hav, ← hbv]; scalar_tac
      step with swap_val list i j (by scalar_tac) (by scalar_tac) as ⟨ l1, hl1 ⟩
      have hl1' : l1.val = S1' ++ x :: (y :: S2) ++ rest := by
        rw [hl1]
        have e : list.val = S1' ++ y :: x :: (S2 ++ rest) := by rw [hl]; simp
        have hi' : i.val = S1'.length := by scalar_tac
        have hj' : j.val = S1'.length + 1 := by scalar_tac
        simp only [hi', hj', e]
        simp [List.getElem_append_right, List.set_append_right]
      step as ⟨ r, P, hP1, hP2, hP3 ⟩
      case hx =>
        intro z hz
        rcases List.mem_cons.mp hz with rfl | hz
        · exact hyx
        · exact hx z hz
      exact ⟨P, hP1, hP2, hP3.trans (by simp; exact List.Perm.append_left _ (List.Perm.swap _ _ _))⟩
    · rename_i hle
      have hyx : y.val ≤ x.val := by rw [← hav, ← hbv]; scalar_tac
      rw [WP.spec_ok]
      refine ⟨S1' ++ [y] ++ x :: S2, by rw [hl], ?_, List.Perm.refl _⟩
      rw [asc_append] at hasc
      obtain ⟨h1, h2, h3⟩ := hasc
      rw [asc_append]
      refine ⟨h1, asc_cons.mpr ⟨fun a ha => (hx a ha).le, h2⟩, ?_⟩
      intro a ha b hb
      rcases List.mem_cons.mp hb with rfl | hb
      · rw [asc_append] at h1
        simp at ha
        rcases ha with ha | rfl
        · exact le_trans (h1.2.2 a ha y (by simp)) hyx
        · exact hyx
      · exact h3 a ha b hb
  · have : S1 = [] := by
      have : j.val = 0 := by scalar_tac
      rw [this] at hj; exact List.eq_nil_of_length_eq_zero hj.symm
    subst this
    rw [WP.spec_ok]
    refine ⟨x :: S2, by simp [hl], asc_cons.mpr ⟨fun a ha => (hx a ha).le, by simpa using hasc⟩,
      List.Perm.refl _⟩
termination_by j.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem order.sort_u64_loop0_spec (list : Slice U64) (i : Usize)
    (hasc : Asc (list.val.take i.val)) :
    order.sort_u64_loop0 list i ⦃ r => Asc r.val ∧ r.val.Perm list.val ⦄ := by
  unfold order.sort_u64_loop0
  simp only []
  split
  · have hil : i.val < list.val.length := by scalar_tac
    step with order.sort_u64_loop0_loop0_spec list i (list.val.take i.val) [] (list.val.drop (i.val + 1))
      list.val[i.val] (by
        conv => lhs; rw [← List.take_append_drop i.val list.val]
        rw [List.drop_eq_getElem_cons hil]; simp) (by simp; omega) (by simpa using hasc) (by simp) as ⟨ l1, P, hP1, hP2, hP3 ⟩
    have hPlen : P.length = i.val + 1 := by
      have := hP3.length_eq; simp at this; omega
    have hl1len : l1.val.length = list.val.length := by
      rw [hP1]; simp [hPlen]; omega
    step as ⟨ i2, hi2 ⟩
    step as ⟨ r, hr1, hr2 ⟩
    · rw [hi2, hP1, ← hPlen, List.take_left]; exact hP2
    · refine ⟨hr1, hr2.trans ?_⟩
      rw [hP1]
      have h1 : List.Perm (P ++ list.val.drop (i.val + 1))
          ((list.val.take i.val ++ [list.val[i.val]]) ++ list.val.drop (i.val + 1)) :=
        List.Perm.append_right _ (by simpa using hP3)
      refine h1.trans ?_
      rw [List.append_assoc]; simp
  · rw [WP.spec_ok]
    refine ⟨?_, List.Perm.refl _⟩
    have : list.val.take i.val = list.val := by simp; scalar_tac
    rw [← this]; exact hasc
termination_by list.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- The insertion sort sorts: ascending, and a permutation of its input. -/
@[step]
theorem order.sort_u64_spec (list : Slice U64) :
    order.sort_u64 list ⦃ r => Asc r.val ∧ r.val.Perm list.val ⦄ := by
  unfold order.sort_u64
  step as ⟨ r, h1, h2 ⟩
  · simp only [Asc]
    rcases list.val with _ | ⟨a, l⟩ <;> simp
  · exact ⟨h1, h2⟩

end StorageCore
