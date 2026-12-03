import CoreProofs.Sort
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

/-- The order `nearest` sorts by: distance, then index. `x < 2^64`, so this is lexicographic. -/
def nkey (d : List U64) (x : U64) : ℕ := d[x.val]!.val * 2 ^ 64 + x.val

def AscBy (κ : U64 → ℕ) (l : List U64) : Prop := l.Pairwise (fun a b => κ a ≤ κ b)

theorem nkey_lt (d : List U64) (a b : U64) :
    nkey d a < nkey d b ↔ d[a.val]!.val < d[b.val]!.val ∨
      (d[a.val]!.val = d[b.val]!.val ∧ a.val < b.val) := by
  have ha := a.hBounds; have hb := b.hBounds
  simp only [UScalarTy.U64_numBits_eq] at ha hb
  unfold nkey
  constructor
  · intro h
    rcases Nat.lt_trichotomy d[a.val]!.val d[b.val]!.val with h1 | h1 | h1
    · exact Or.inl h1
    · right; refine ⟨h1, ?_⟩; rw [h1] at h; omega
    · exfalso
      have : (d[b.val]!.val + 1) * 2 ^ 64 ≤ d[a.val]!.val * 2 ^ 64 := Nat.mul_le_mul_right _ h1
      rw [Nat.add_mul, Nat.one_mul] at this; omega
  · rintro (h | ⟨h1, h2⟩)
    · have : (d[a.val]!.val + 1) * 2 ^ 64 ≤ d[b.val]!.val * 2 ^ 64 := Nat.mul_le_mul_right _ h
      rw [Nat.add_mul, Nat.one_mul] at this; omega
    · rw [h1]; omega

@[step]
theorem nearest.nearer_spec (distance : Slice U64) (a b : U64)
    (ha : a.val < distance.length) (hb : b.val < distance.length) :
    nearest.nearer distance a b ⦃ r => r = true ↔ nkey distance.val a < nkey distance.val b ⦄ := by
  unfold nearest.nearer
  have hmax := distance.property
  have hca : (UScalar.cast .Usize a).val = a.val := by
    rw [UScalar.cast_val_mod_pow_of_inBounds_eq]; have := Usize.bounds_eq; scalar_tac
  have hcb : (UScalar.cast .Usize b).val = b.val := by
    rw [UScalar.cast_val_mod_pow_of_inBounds_eq]; have := Usize.bounds_eq; scalar_tac
  simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
  step as ⟨ da, hda ⟩
  step as ⟨ db, hdb ⟩
  rw [nkey_lt]
  have e1 : distance.val[a.val]! = da := by
    rw [hda]; simp only [hca]
    simp [List.getElem?_eq_getElem (by scalar_tac : a.val < distance.val.length)]
  have e2 : distance.val[b.val]! = db := by
    rw [hdb]; simp only [hcb]
    simp [List.getElem?_eq_getElem (by scalar_tac : b.val < distance.val.length)]
  rw [e1, e2]
  split
  · rename_i hne
    have : da.val ≠ db.val := fun h => by simp at hne; exact hne h
    rw [WP.spec_ok]; simp; omega
  · rename_i heq
    have : da = db := UScalar.eq_of_val_eq (by simpa using heq)
    rw [WP.spec_ok]; subst this; simp

theorem ascBy_append {κ : U64 → ℕ} {A B : List U64} :
    AscBy κ (A ++ B) ↔ AscBy κ A ∧ AscBy κ B ∧ ∀ a ∈ A, ∀ b ∈ B, κ a ≤ κ b := by
  simp [AscBy, List.pairwise_append]

theorem ascBy_cons {κ : U64 → ℕ} {x : U64} {A : List U64} :
    AscBy κ (x :: A) ↔ (∀ a ∈ A, κ x ≤ κ a) ∧ AscBy κ A := by
  simp [AscBy, List.pairwise_cons]

theorem swap_val_vec (s : Slice U64) (a b : Usize) (ha : a.val < s.length) (hb : b.val < s.length) :
    core.slice.Slice.swap s a b ⦃ s' =>
      s'.val = (s.val.set a.val s.val[b.val]).set b.val s.val[a.val] ⦄ := swap_val s a b ha hb

@[step]
theorem nearest.by_distance_loop1_loop0_spec (distance : Slice U64) (order : alloc.vec.Vec U64)
    (h : Usize) (S1 S2 rest : List U64) (x : U64)
    (hl : order.val = S1 ++ x :: S2 ++ rest) (hj : h.val = S1.length)
    (hasc : AscBy (nkey distance.val) (S1 ++ S2))
    (hx : ∀ y ∈ S2, nkey distance.val x < nkey distance.val y)
    (hval : ∀ y ∈ order.val, y.val < distance.length) :
    nearest.by_distance_loop1_loop0 distance order h ⦃ r =>
      ∃ P, r.val = P ++ rest ∧ AscBy (nkey distance.val) P ∧ P.Perm (S1 ++ x :: S2) ⦄ := by
  unfold nearest.by_distance_loop1_loop0
  have hlen : order.length = S1.length + 1 + S2.length + rest.length := by
    simp [alloc.vec.Vec.length, hl]; omega
  split
  · obtain ⟨S1', y, rfl⟩ : ∃ S1' y, S1 = S1' ++ [y] := by
      rcases List.eq_nil_or_concat S1 with h0 | ⟨L, b, h0⟩
      · subst h0; simp at hj; scalar_tac
      · exact ⟨L, b, by simpa using h0⟩
    simp only [List.length_append, List.length_singleton] at hj hlen
    step as ⟨ a, ha ⟩
    step as ⟨ i1, hi1 ⟩
    step as ⟨ b, hb ⟩
    have hav : a = x := by
      rw [ha]; simp only [hl, hj]
      simp [List.getElem_append_left, List.getElem_append_right]
    have hbv : b = y := by
      rw [hb]; simp only [hl, hi1, hj]
      simp [List.getElem_append_left, List.getElem_append_right]
    have hxv : x.val < distance.length := hval x (by rw [hl]; simp)
    have hyv : y.val < distance.length := hval y (by rw [hl]; simp)
    subst hav hbv
    step as ⟨ c, hc ⟩
    split
    · rename_i hct
      have hyx : nkey distance.val a < nkey distance.val b := hc.mp hct
      simp only [lift, alloc.vec.Vec.deref_mut, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      have hsl : order.slice.length = order.length := rfl
      step with swap_val order.slice i1 h (by rw [hsl]; scalar_tac)
          (by rw [hsl]; scalar_tac) as ⟨ l1, hl1 ⟩
      have e : order.slice.val = S1' ++ b :: a :: (S2 ++ rest) := by
        have : order.slice.val = order.val := rfl
        rw [this, hl]; simp
      have hi' : i1.val = S1'.length := by scalar_tac
      have hj' : h.val = S1'.length + 1 := by scalar_tac
      have hl1' : (alloc.vec.Vec.mk l1).val = S1' ++ a :: (b :: S2) ++ rest := by
        show l1.val = _
        rw [hl1]; simp only [e, hi', hj']
        simp [List.getElem_append_right, List.set_append_right]
      step as ⟨ r, P, hP1, hP2, hP3 ⟩
      · intro z hz
        rcases List.mem_cons.mp hz with rfl | hz
        · exact hyx
        · exact hx z hz
      · intro z hz; rw [hl1'] at hz; apply hval; rw [hl]; simp at hz ⊢; tauto
      exact ⟨P, hP1, hP2, hP3.trans (by simp; exact List.Perm.append_left _ (List.Perm.swap _ _ _))⟩
    · rename_i hcf
      have hyx : nkey distance.val b ≤ nkey distance.val a := by
        have := mt hc.mpr hcf; omega
      rw [WP.spec_ok]
      refine ⟨S1' ++ [b] ++ a :: S2, by rw [hl], ?_, List.Perm.refl _⟩
      rw [ascBy_append] at hasc
      obtain ⟨h1, h2, h3⟩ := hasc
      rw [ascBy_append]
      refine ⟨h1, ascBy_cons.mpr ⟨fun z hz => (hx z hz).le, h2⟩, ?_⟩
      intro u hu v hv
      rcases List.mem_cons.mp hv with rfl | hv
      · rw [ascBy_append] at h1
        simp at hu
        rcases hu with hu | rfl
        · exact le_trans (h1.2.2 u hu _ (by simp)) hyx
        · exact hyx
      · exact h3 u hu v hv
  · have : S1 = [] := by
      have : h.val = 0 := by scalar_tac
      rw [this] at hj; exact List.eq_nil_of_length_eq_zero hj.symm
    subst this
    rw [WP.spec_ok]
    refine ⟨x :: S2, by simp [hl], ascBy_cons.mpr ⟨fun z hz => (hx z hz).le, by simpa using hasc⟩,
      List.Perm.refl _⟩
termination_by h.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem nearest.by_distance_loop0_spec (distance : Slice U64) (order : alloc.vec.Vec U64)
    (i : Usize) (hi : i.val ≤ distance.length) (ho : order.val.map (·.val) = List.range i.val) :
    nearest.by_distance_loop0 distance order i ⦃ r =>
      r.val.map (·.val) = List.range distance.length ⦄ := by
  unfold nearest.by_distance_loop0
  simp only []
  split
  · have hmax := distance.property
    have hol : order.length = i.val := by
      have := congrArg List.length ho; simp at this; exact this
    have hc : (UScalar.cast .U64 i).val = i.val := by
      rw [UScalar.cast_val_mod_pow_of_inBounds_eq]; have := Usize.bounds_eq; scalar_tac
    simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
    step as ⟨ o1, ho1 ⟩
    step as ⟨ i3, hi3 ⟩
    step
    · rw [ho1, hi3]; simp [ho, hc, List.range_succ]
    · assumption
  · have : i.val = distance.length := by scalar_tac
    rw [WP.spec_ok, ← this]; exact ho
termination_by distance.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem nearest.by_distance_loop1_spec (distance : Slice U64) (order : alloc.vec.Vec U64)
    (j : Usize) (hasc : AscBy (nkey distance.val) (order.val.take j.val))
    (hval : ∀ y ∈ order.val, y.val < distance.length) :
    nearest.by_distance_loop1 distance order j ⦃ r =>
      AscBy (nkey distance.val) r.val ∧ r.val.Perm order.val ⦄ := by
  unfold nearest.by_distance_loop1
  simp only []
  split
  · have hjl : j.val < order.val.length := by scalar_tac
    step with nearest.by_distance_loop1_loop0_spec distance order j (order.val.take j.val) []
      (order.val.drop (j.val + 1)) order.val[j.val] (by
        conv => lhs; rw [← List.take_append_drop j.val order.val]
        rw [List.drop_eq_getElem_cons hjl]; simp) (by simp; omega) (by simpa using hasc) (by simp)
      hval as ⟨ l1, P, hP1, hP2, hP3 ⟩
    have hPlen : P.length = j.val + 1 := by
      have := hP3.length_eq; simp at this; omega
    have hperm : l1.val.Perm order.val := by
      rw [hP1]
      have h1 : List.Perm (P ++ order.val.drop (j.val + 1))
          ((order.val.take j.val ++ [order.val[j.val]]) ++ order.val.drop (j.val + 1)) :=
        List.Perm.append_right _ (by simpa using hP3)
      refine h1.trans ?_
      rw [List.append_assoc]; simp
    step as ⟨ j1, hj1 ⟩
    step as ⟨ r, hr1, hr2 ⟩
    · rw [hj1, hP1, ← hPlen, List.take_left]; exact hP2
    · intro y hy; exact hval y (hperm.subset hy)
    · exact ⟨hr1, hr2.trans hperm⟩
  · rw [WP.spec_ok]
    refine ⟨?_, List.Perm.refl _⟩
    have : order.val.take j.val = order.val := by simp; scalar_tac
    rw [← this]; exact hasc
termination_by order.length - j.val
decreasing_by all_goals scalar_decr_tac

/-- `by_distance` lists every piece index exactly once, nearest first (ties to the lower
index). -/
@[step]
theorem nearest.by_distance_spec (distance : Slice U64) :
    nearest.by_distance distance ⦃ r =>
      AscBy (nkey distance.val) r.val ∧ (r.val.map (·.val)).Perm (List.range distance.length) ⦄ := by
  unfold nearest.by_distance
  step as ⟨ o, ho ⟩
  · simp
  have hval : ∀ y ∈ o.val, y.val < distance.length := by
    intro y hy
    have : y.val ∈ o.val.map (·.val) := List.mem_map_of_mem hy
    rw [ho] at this; simpa using this
  step as ⟨ r, hr1, hr2 ⟩
  · simp only [AscBy]; rcases o.val with _ | ⟨a, l⟩ <;> simp
  refine ⟨hr1, ?_⟩
  rw [← ho]; exact hr2.map _

/-- A piece somebody holds: its distance is not `u64::MAX`. -/
def Held (d : List U64) (x : U64) : Bool := d[x.val]!.val != U64.max

@[step]
theorem nearest.nearest_loop_spec (distance : Slice U64) (k : U64) (order out : alloc.vec.Vec U64)
    (i : Usize) (hi : i.val ≤ order.length) (hval : ∀ y ∈ order.val, y.val < distance.length)
    (hout : out.val = (order.val.take i.val).filter (Held distance.val))
    (hk : out.length ≤ k.val) :
    nearest.nearest_loop distance k order out i ⦃ r =>
      r.val = (order.val.filter (Held distance.val)).take k.val ⦄ := by
  unfold nearest.nearest_loop
  have hmax := distance.property
  have hol : out.length ≤ i.val := by
    simp only [alloc.vec.Vec.length, hout]; exact (List.length_filter_le _ _).trans (by simp)
  have hstop : out.length = k.val → out.val = (order.val.filter (Held distance.val)).take k.val := by
    intro hkk
    conv => rhs; rw [← List.take_append_drop i.val order.val, List.filter_append]
    rw [← hout, List.take_append_of_le_length (by simp only [alloc.vec.Vec.length] at hkk; omega)]
    rw [List.take_of_length_le (by simp only [alloc.vec.Vec.length] at hkk; omega)]
  simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
  split
  · have hil : i.val < order.val.length := by scalar_tac
    have hcast : (UScalar.cast .U64 out.len).val = out.length := by
      have := out.property; have := Usize.bounds_eq
      rw [UScalar.cast_val_mod_pow_of_inBounds_eq] <;> scalar_tac
    split
    · step as ⟨ x, hx ⟩
      have hxv : x.val < distance.length := hval x (by rw [hx]; exact List.getElem_mem _)
      have hcx : (UScalar.cast .Usize x).val = x.val := by
        rw [UScalar.cast_val_mod_pow_of_inBounds_eq]; have := Usize.bounds_eq; scalar_tac
      step as ⟨ dx, hdx ⟩
      have hdx' : distance.val[x.val]! = dx := by
        rw [hdx]; simp only [hcx]
        simp [List.getElem?_eq_getElem (by scalar_tac : x.val < distance.val.length)]
      have htake : order.val.take (i.val + 1) = order.val.take i.val ++ [x] := by
        rw [hx]; exact List.take_succ_eq_append_getElem hil
      have hmx : (core.num.U64.MAX).val = U64.max := by
        simp [core.num.U64.MAX]; simp [U64.rMax, U64.max, U64.numBits]
      split
      · rename_i hne
        have hh : Held distance.val x = true := by
          have h1 : dx ≠ core.num.U64.MAX := by simpa using hne
          have h2 : dx.val ≠ U64.max := fun h => h1 (UScalar.eq_of_val_eq (by rw [h, hmx]))
          simp [Held, hdx', h2]
        step as ⟨ o1, ho1 ⟩
        step as ⟨ i7, hi7 ⟩
        step
        · rw [ho1, hout, hi7, htake, List.filter_append]; simp [hh]
        · simp [alloc.vec.Vec.length, ho1]; scalar_tac
        · assumption
      · rename_i heq
        have hh : Held distance.val x = false := by
          simp at heq
          have h2 : dx.val = U64.max := by rw [heq]; simp [U64.rMax, U64.max, U64.numBits]
          simp [Held, hdx', h2]
        step as ⟨ i7, hi7 ⟩
        step
        · rw [hout, hi7, htake, List.filter_append]; simp [hh]
        · assumption
    · rw [WP.spec_ok]; apply hstop; scalar_tac
  · rw [WP.spec_ok]
    have : order.val.take i.val = order.val := by simp; scalar_tac
    rw [hout, this, List.take_of_length_le]
    rw [← this, ← hout]; exact hk
termination_by order.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `nearest` returns at most `k` valid, distinct indices of held pieces, in order of distance
(ties to the lower index), and they are the nearest: any held piece left out is no nearer than
any piece returned. -/
theorem nearest.nearest_spec (distance : Slice U64) (k : U64) :
    nearest.nearest distance k ⦃ r =>
      r.length ≤ k.val ∧ (r.val.map (·.val)).Nodup ∧
      (∀ x ∈ r.val, x.val < distance.length ∧ distance.val[x.val]!.val ≠ U64.max) ∧
      AscBy (nkey distance.val) r.val ∧
      (r.length < k.val → ∀ y : U64, y.val < distance.length →
        distance.val[y.val]!.val ≠ U64.max → y ∈ r.val) ∧
      (∀ x ∈ r.val, ∀ y : U64, y.val < distance.length → distance.val[y.val]!.val ≠ U64.max →
        y ∉ r.val → nkey distance.val x ≤ nkey distance.val y) ⦄ := by
  unfold nearest.nearest
  step as ⟨ order, hasc, hperm ⟩
  have hval : ∀ y ∈ order.val, y.val < distance.length := by
    intro y hy
    have : y.val ∈ List.range distance.length := hperm.subset (List.mem_map_of_mem hy)
    simpa using this
  have hnd : (order.val.map (·.val)).Nodup := hperm.nodup_iff.mpr (List.nodup_range)
  apply WP.spec_mono (nearest.nearest_loop_spec distance k order (alloc.vec.Vec.new U64) 0#usize
    (by simp) hval (by simp) (by simp))
  intro r hr
  set F := order.val.filter (Held distance.val) with hF
  have hFsub : F.Sublist order.val := List.filter_sublist
  have hrsub : r.val.Sublist order.val := by rw [hr]; exact (List.take_sublist _ _).trans hFsub
  refine ⟨?_, (hrsub.map _).nodup hnd, ?_, hasc.sublist hrsub, ?_, ?_⟩
  · simp only [alloc.vec.Vec.length, hr]; exact List.length_take_le _ _
  · intro x hx
    refine ⟨hval x (hrsub.subset hx), ?_⟩
    have : x ∈ F := (List.take_sublist _ _).subset (hr ▸ hx)
    simp [hF, Held] at this; simpa [List.getElem!_eq_getElem?_getD] using this.2
  · intro hlt y hy hheld
    have hyo : y ∈ order.val := by
      have : y.val ∈ order.val.map (·.val) := hperm.symm.subset (by simpa using hy)
      obtain ⟨z, hz, hzy⟩ := List.mem_map.mp this
      have := UScalar.eq_of_val_eq hzy; subst this; exact hz
    have hyF : y ∈ F := by
      simp only [List.getElem!_eq_getElem?_getD] at hheld; simp [hF, Held, hyo, hheld]
    rw [hr, List.take_of_length_le]
    · exact hyF
    · simp only [alloc.vec.Vec.length, hr] at hlt
      rw [List.length_take] at hlt; omega
  · intro x hx y hy hheld hyr
    have hyo : y ∈ order.val := by
      have : y.val ∈ order.val.map (·.val) := hperm.symm.subset (by simpa using hy)
      obtain ⟨z, hz, hzy⟩ := List.mem_map.mp this
      have := UScalar.eq_of_val_eq hzy; subst this; exact hz
    have hyF : y ∈ F := by
      simp only [List.getElem!_eq_getElem?_getD] at hheld; simp [hF, Held, hyo, hheld]
    have hFasc : AscBy (nkey distance.val) F := hasc.sublist hFsub
    rw [hr] at hx hyr
    have hyd : y ∈ F.drop k.val := by
      rw [← List.take_append_drop k.val F] at hyF
      rcases List.mem_append.mp hyF with h | h
      · exact absurd h hyr
      · exact h
    rw [← List.take_append_drop k.val F] at hFasc
    exact (ascBy_append.mp hFasc).2.2 x hx y hyd

end StorageCore
