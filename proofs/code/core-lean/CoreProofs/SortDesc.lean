import CoreProofs.Nearest
open Aeneas Aeneas.Std Result

namespace StorageCore

/-- Descending by value is ascending by `U64.max - value`. -/
def dkey (x : U64) : ℕ := U64.max - x.val

def DescV (l : List U64) : Prop := AscBy dkey l

theorem descV_append {A B : List U64} : DescV (A ++ B) ↔ DescV A ∧ DescV B ∧ ∀ a ∈ A, ∀ b ∈ B, dkey a ≤ dkey b :=
  ascBy_append

theorem descV_cons {x : U64} {A : List U64} : DescV (x :: A) ↔ (∀ a ∈ A, dkey x ≤ dkey a) ∧ DescV A :=
  ascBy_cons

theorem descV_iff (l : List U64) : DescV l ↔ l.Pairwise (fun a b => b.val ≤ a.val) := by
  unfold DescV AscBy dkey
  constructor
  · intro h; refine h.imp (fun {a b} hab => ?_)
    have : a.val ≤ U64.max := by scalar_tac
    have : b.val ≤ U64.max := by scalar_tac
    omega
  · intro h; refine h.imp (fun {a b} hab => ?_)
    omega

@[step]
theorem order.sort_u64_descending_loop0_loop0_spec (list : Slice U64) (j : Usize)
    (S1 S2 rest : List U64) (x : U64)
    (hl : list.val = S1 ++ x :: S2 ++ rest) (hj : j.val = S1.length)
    (hasc : DescV (S1 ++ S2)) (hx : ∀ y ∈ S2, dkey x < dkey y) :
    order.sort_u64_descending_loop0_loop0 list j ⦃ r =>
      ∃ P, r.val = P ++ rest ∧ DescV P ∧ P.Perm (S1 ++ x :: S2) ⦄ := by
  unfold order.sort_u64_descending_loop0_loop0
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
      have hyx : dkey x < dkey y := by
        have := x.hBounds; have := y.hBounds; simp only [dkey]; rw [← hav, ← hbv]; scalar_tac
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
      have hyx : dkey y ≤ dkey x := by
        have := x.hBounds; have := y.hBounds; simp only [dkey]; rw [← hav, ← hbv]; scalar_tac
      rw [WP.spec_ok]
      refine ⟨S1' ++ [y] ++ x :: S2, by rw [hl], ?_, List.Perm.refl _⟩
      rw [descV_append] at hasc
      obtain ⟨h1, h2, h3⟩ := hasc
      rw [descV_append]
      refine ⟨h1, descV_cons.mpr ⟨fun a ha => (hx a ha).le, h2⟩, ?_⟩
      intro a ha b hb
      rcases List.mem_cons.mp hb with rfl | hb
      · rw [descV_append] at h1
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
    refine ⟨x :: S2, by simp [hl], descV_cons.mpr ⟨fun a ha => (hx a ha).le, by simpa using hasc⟩,
      List.Perm.refl _⟩
termination_by j.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem order.sort_u64_descending_loop0_spec (list : Slice U64) (i : Usize)
    (hasc : DescV (list.val.take i.val)) :
    order.sort_u64_descending_loop0 list i ⦃ r => DescV r.val ∧ r.val.Perm list.val ⦄ := by
  unfold order.sort_u64_descending_loop0
  simp only []
  split
  · have hil : i.val < list.val.length := by scalar_tac
    step with order.sort_u64_descending_loop0_loop0_spec list i (list.val.take i.val) [] (list.val.drop (i.val + 1))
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
theorem order.sort_u64_descending_spec' (list : Slice U64) :
    order.sort_u64_descending list ⦃ r => DescV r.val ∧ r.val.Perm list.val ⦄ := by
  unfold order.sort_u64_descending
  step as ⟨ r, h1, h2 ⟩
  · simp only [DescV, AscBy]
    rcases list.val with _ | ⟨a, l⟩ <;> simp
  · exact ⟨h1, h2⟩


/-- `sort_u64_descending` sorts largest first, a permutation of its input. -/
theorem order.sort_u64_descending_spec (list : Slice U64) :
    order.sort_u64_descending list ⦃ r => r.val.Pairwise (fun a b => b.val ≤ a.val) ∧
      r.val.Perm list.val ⦄ := by
  apply WP.spec_mono (order.sort_u64_descending_spec' list)
  intro r ⟨h1, h2⟩; exact ⟨(descV_iff _).mp h1, h2⟩

@[step]
theorem order.distinct_u64_loop_spec (list : Slice U64) (out : alloc.vec.Vec U64) (i : Usize)
    (hi : i.val ≤ list.length) (hlen : out.length ≤ i.val) (hnd : out.val.Nodup)
    (hset : ∀ x, x ∈ out.val ↔ x ∈ list.val.take i.val) :
    order.distinct_u64_loop list out i ⦃ r => r.val.Nodup ∧ ∀ x, x ∈ r.val ↔ x ∈ list.val ⦄ := by
  unfold order.distinct_u64_loop
  simp only []
  split
  · step as ⟨ y, hy ⟩
    have htake : list.val.take (i.val + 1) = list.val.take i.val ++ [y] := by
      rw [hy]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    step as ⟨ b, hb ⟩
    simp only [Vec.deref_val] at hb
    have hpush : out.length < Usize.max := by scalar_tac
    split
    · rename_i hbt
      step as ⟨ i3, hi3 ⟩
      have hset' : ∀ x, x ∈ out.val ↔ x ∈ list.val.take i3.val := by
        intro x; rw [hi3, htake, List.mem_append, ← hset]; simp
        rintro rfl; exact hb.mp hbt
      step
      all_goals first | exact hset' | exact ‹_› | scalar_tac
    · rename_i hbf
      have hnin : y ∉ out.val := fun h => hbf (hb.mpr h)
      step as ⟨ o1, ho1 ⟩
      step as ⟨ i3, hi3 ⟩
      have hset' : ∀ x, x ∈ o1.val ↔ x ∈ list.val.take i3.val := by
        intro x; rw [hi3, htake, ho1, List.mem_append, List.mem_append, hset]
      have hnd' : o1.val.Nodup := by rw [ho1, ← List.concat_eq_append]; exact hnd.concat hnin
      step
      all_goals first | exact hset' | exact hnd' | exact ‹_› |
        (simp [alloc.vec.Vec.length, ho1] at *; scalar_tac)
  · rw [WP.spec_ok]
    have : list.val.take i.val = list.val := by simp; scalar_tac
    rw [this] at hset; exact ⟨hnd, hset⟩
termination_by list.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `distinct_u64`: the distinct values of the list, ascending. -/
theorem order.distinct_u64_spec (list : Slice U64) :
    order.distinct_u64 list ⦃ r => Asc r.val ∧ r.val.Nodup ∧ ∀ x, x ∈ r.val ↔ x ∈ list.val ⦄ := by
  unfold order.distinct_u64
  step as ⟨ out, hnd, hset ⟩ <;> try (simp; done)
  simp only [lift, alloc.vec.Vec.deref_mut]
  step as ⟨ s1, hasc, hperm ⟩
  have hp : s1.val.Perm out.val := hperm
  refine ⟨hasc, hp.nodup_iff.mpr hnd, fun x => (hp.mem_iff).trans (hset x)⟩

end StorageCore
