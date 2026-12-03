import CoreProofs.MergeIds
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

/-- `o` is the three-way comparison of `x` and `y`. -/
def CmpSpec {K : Type} [LinearOrder K] (o : Ordering) (x y : K) : Prop :=
  (o = .lt ↔ x < y) ∧ (o = .eq ↔ x = y) ∧ (o = .gt ↔ y < x)

theorem cmpL_cmpSpec (x y : List ℕ) : CmpSpec (cmpL x y) x y := by
  have := cmpL_spec x y
  exact ⟨by simpa using this.1, by simpa using this.2.1, by simpa using this.2.2⟩

def bkey (s : List U8) : List ℕ := s.map (·.val)

@[step]
theorem order.compare_bytes_loop_spec (a b : Slice U8) (i : Usize)
    (ha : i.val ≤ a.length) (hb : i.val ≤ b.length) :
    order.compare_bytes_loop a b i ⦃ o =>
      o = cmpL ((bkey a.val).drop i.val) ((bkey b.val).drop i.val) ⦄ := by
  unfold order.compare_bytes_loop
  have hla : a.length ≤ U64.max := by have := a.property; have := Usize.bounds_eq; scalar_tac
  have hlb : b.length ≤ U64.max := by have := b.property; have := Usize.bounds_eq; scalar_tac
  simp only []
  split
  · split
    · step as ⟨ x, hx ⟩
      step as ⟨ y, hy ⟩
      have hda : (bkey a.val).drop i.val = x.val :: (bkey a.val).drop (i.val + 1) := by
        rw [List.drop_eq_getElem_cons (by simp [bkey]; scalar_tac)]; simp [bkey, hx]
      have hdb : (bkey b.val).drop i.val = y.val :: (bkey b.val).drop (i.val + 1) := by
        rw [List.drop_eq_getElem_cons (by simp [bkey]; scalar_tac)]; simp [bkey, hy]
      rw [hda, hdb]
      split
      · have h1 : x.val < y.val := by scalar_tac
        simp only [cmpL, h1, ↓reduceIte]; simp
      · split
        · have h1 : ¬ x.val < y.val := by scalar_tac
          have h2 : y.val < x.val := by scalar_tac
          simp only [cmpL, h1, h2, ↓reduceIte]; simp
        · step as ⟨ i5, hi5 ⟩
          step as ⟨ o, ho ⟩
          have h1 : ¬ x.val < y.val := by scalar_tac
          have h2 : ¬ y.val < x.val := by scalar_tac
          simp only [cmpL, h1, h2, ↓reduceIte, ho, hi5]
    · have hib : i.val = b.length := by scalar_tac
      have hda : (bkey a.val).drop i.val ≠ [] := by simp [bkey]; scalar_tac
      have hdb : (bkey b.val).drop i.val = [] := by simp [bkey]; scalar_tac
      step*
      have h4 : i4.val = a.length := by
        rw [i4_post, UScalar.cast_val_mod_pow_of_inBounds_eq] <;> simp <;> scalar_tac
      have h6 : i6.val = b.length := by
        rw [i6_post, UScalar.cast_val_mod_pow_of_inBounds_eq] <;> simp <;> scalar_tac
      rw [hdb, o_post, h4, h6]
      obtain ⟨z, zs, hz⟩ := List.exists_cons_of_ne_nil hda
      rw [hz]
      have : b.length < a.length := by scalar_tac
      simp [cmpL, this, Nat.not_lt.mpr this.le]
  · step*
    have h4 : i4.val = a.length := by
      rw [i4_post, UScalar.cast_val_mod_pow_of_inBounds_eq] <;> simp <;> scalar_tac
    have h6 : i6.val = b.length := by
      rw [i6_post, UScalar.cast_val_mod_pow_of_inBounds_eq] <;> simp <;> scalar_tac
    have hia : i.val = a.length := by scalar_tac
    have hda : (bkey a.val).drop i.val = [] := by simp [bkey]; scalar_tac
    rw [hda, o_post, h4, h6]
    rcases Nat.lt_or_ge a.length b.length with hl | hl
    · have hdb : (bkey b.val).drop i.val ≠ [] := by simp [bkey]; scalar_tac
      obtain ⟨z, zs, hz⟩ := List.exists_cons_of_ne_nil hdb
      rw [hz]; simp [cmpL, hl]
    · have hdb : (bkey b.val).drop i.val = [] := by simp [bkey]; scalar_tac
      have : a.length = b.length := by omega
      rw [hdb]; simp [cmpL, this]
termination_by a.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem order.compare_bytes_spec (a b : Slice U8) :
    order.compare_bytes a b ⦃ o => CmpSpec o (bkey a.val) (bkey b.val) ⦄ := by
  unfold order.compare_bytes
  apply WP.spec_mono (order.compare_bytes_loop_spec a b 0#usize (by simp) (by simp))
  intro o ho; rw [ho]; simpa using cmpL_cmpSpec (bkey a.val) (bkey b.val)

/-- Chaining comparisons: the first field decides unless equal, then the rest. -/
theorem cmpSpec_cons {K : Type} [LinearOrder K] {o1 o2 : Ordering} {x y : K} {xs ys : List K}
    (h1 : CmpSpec o1 x y) (h2 : o1 = .eq → CmpSpec o2 xs ys) :
    CmpSpec (match o1 with | .lt => .lt | .eq => o2 | .gt => .gt) (x :: xs) (y :: ys) := by
  obtain ⟨hl, he, hg⟩ := h1
  cases o1 with
  | lt =>
    have : x < y := hl.mp rfl
    refine ⟨by simp [List.cons_lt_cons_iff, this], ?_, ?_⟩
    · simp; intro h; exact absurd h (ne_of_lt this)
    · simp [List.cons_lt_cons_iff]; exact ⟨this.le, fun h => absurd h (ne_of_gt this)⟩
  | gt =>
    have : y < x := hg.mp rfl
    refine ⟨?_, ?_, by simp [List.cons_lt_cons_iff, this]⟩
    · simp [List.cons_lt_cons_iff]; exact ⟨this.le, fun h => absurd h (ne_of_gt this)⟩
    · simp; intro h; exact absurd h.symm (ne_of_lt this)
  | eq =>
    have hxy : x = y := he.mp rfl
    subst hxy
    obtain ⟨hl2, he2, hg2⟩ := h2 rfl
    exact ⟨by simp [hl2], by simp [he2], by simp [hg2]⟩

theorem cmpSpec_of_cmpL {x y : List ℕ} {o : Ordering} (h : o = cmpL x y) : CmpSpec o x y :=
  h ▸ cmpL_cmpSpec x y

def pkey : Option index.VersionId → List ℕ
  | none => []
  | some x => idkey x

@[step]
theorem index.compare_parent_spec (a b : Option index.VersionId) :
    index.compare_parent a b ⦃ o => CmpSpec o (pkey a) (pkey b) ⦄ := by
  unfold index.compare_parent
  cases a <;> cases b <;> simp only []
  · simp [CmpSpec, pkey]
  · simp [CmpSpec, pkey, idkey]
  · simp [CmpSpec, pkey, idkey]
  · rename_i x y
    apply WP.spec_mono (index.compare_id_spec x y)
    intro o ⟨h1, h2, h3⟩
    exact ⟨by simpa [pkey] using h1, by simpa [pkey] using h2.trans ⟨fun h => h ▸ rfl, idkey_inj x y⟩, by simpa [pkey] using h3⟩

/-- Versions are ordered by path, id, parent, content, size, time, deleted: `compare_version`. -/
def vkey (v : index.Version) : List (List ℕ) :=
  [bkey v.path.val, idkey v.id, pkey v.parent, hkey v.content, [v.size.val], [v.time.val],
    [v.deleted.toNat]]

theorem vkey_inj : ∀ a b : index.Version, vkey a = vkey b → a = b := by
  rintro ⟨i1, p1, q1, c1, s1, t1, d1⟩ ⟨i2, p2, q2, c2, s2, t2, d2⟩ h
  simp only [vkey, List.cons.injEq, and_true] at h
  obtain ⟨hp, hi, hq, hc, hs, ht, hd⟩ := h
  have hp' : p1 = p2 := by
    apply alloc.vec.Vec.ext
    apply List.map_injective_iff.mpr _ hp
    intro x y hxy; exact UScalar.eq_of_val_eq hxy
  have hi' := idkey_inj _ _ hi
  have hq' : q1 = q2 := by
    cases q1 <;> cases q2 <;> simp_all [pkey, idkey]
    exact idkey_inj _ _ (by simp [idkey]; exact hq)
  have hc' := hkey_inj.mp hc
  have hs' := UScalar.eq_of_val_eq hs
  have ht' := UScalar.eq_of_val_eq ht
  have hd' : d1 = d2 := by cases d1 <;> cases d2 <;> simp_all
  subst_vars; rfl

theorem cmp_chain {K : Type} [LinearOrder K] {x y : K} {xs ys : List K} {m k : Result Ordering}
    (hm : m ⦃ o => CmpSpec o x y ⦄) (hk : x = y → k ⦃ o => CmpSpec o xs ys ⦄) :
    (do
      let o ← m
      match o with
      | Ordering.lt => ok Ordering.lt
      | Ordering.eq => k
      | Ordering.gt => ok Ordering.gt) ⦃ o => CmpSpec o (x :: xs) (y :: ys) ⦄ := by
  apply WP.spec_bind hm
  intro o ho
  cases o with
  | lt => simpa using cmpSpec_cons (o2 := .eq) ho (fun h => by cases h)
  | gt => simpa using cmpSpec_cons (o2 := .eq) ho (fun h => by cases h)
  | eq =>
    apply WP.spec_mono (hk (ho.2.1.mp rfl))
    intro o2 h2
    simpa using cmpSpec_cons ho (fun _ => h2)

theorem cmpSpec_single {K : Type} [LinearOrder K] {o : Ordering} {x y : K} (h : CmpSpec o x y) :
    CmpSpec o [x] [y] := by
  have := cmpSpec_cons (xs := ([] : List K)) (ys := []) (o2 := .eq) h (fun _ => by simp [CmpSpec])
  cases o <;> simpa using this

@[step]
theorem index.compare_version_spec (a b : index.Version) :
    index.compare_version a b ⦃ o => CmpSpec o (vkey a) (vkey b) ⦄ := by
  unfold index.compare_version vkey
  apply cmp_chain
  · apply WP.spec_mono (order.compare_bytes_spec _ _); intro o ho; simpa using ho
  intro _
  apply cmp_chain
  · apply WP.spec_mono (index.compare_id_spec _ _); intro o ⟨h1, h2, h3⟩
    exact ⟨h1, h2.trans ⟨fun h => h ▸ rfl, idkey_inj _ _⟩, h3⟩
  intro _
  apply cmp_chain (index.compare_parent_spec _ _)
  intro _
  apply cmp_chain
  · apply WP.spec_mono (order.compare_hash_spec _ _); intro o ⟨h1, h2, h3⟩
    exact ⟨h1, h2.trans hkey_inj.symm, h3⟩
  intro _
  apply cmp_chain
  · apply WP.spec_mono (order.compare_u64_spec _ _); intro o ho; exact cmpSpec_of_cmpL ho
  intro _
  apply cmp_chain
  · apply WP.spec_mono (order.compare_u64_spec _ _); intro o ho; exact cmpSpec_of_cmpL ho
  intro _
  step*
  apply cmpSpec_single
  apply cmpSpec_of_cmpL
  simp_all

@[step]
theorem index.Version.clone_spec (v : index.Version) :
    index.Version.Insts.CoreCloneClone.clone v ⦃ v' => v' = v ⦄ := by
  unfold index.Version.Insts.CoreCloneClone.clone
  obtain ⟨vid, path, parent, content, size, time, deleted⟩ := v
  have hp : alloc.vec.CloneVec.clone core.clone.CloneU8 path ⦃ p => p = path ⦄ := by
    unfold alloc.vec.CloneVec.clone
    apply WP.spec_bind (Slice.clone_spec (fun x _ => rfl))
    intro s hs; simp [← hs]
  have hc : core.array.CloneArray.clone core.clone.CloneU8 content ⦃ c => c = content ⦄ := by
    apply WP.spec_mono (core.array.CloneArray.clone_spec _ content (fun x _ => rfl))
    intro c hc; exact hc.symm
  have hq : core.option.Option.Insts.CoreCloneClone.clone index.VersionId.Insts.CoreCloneClone parent
      ⦃ q => q = parent ⦄ := by
    cases parent <;> simp [core.option.Option.Insts.CoreCloneClone.clone,
      index.VersionId.Insts.CoreCloneClone, index.VersionId.Insts.CoreCloneClone.clone]
  simp only [index.VersionId.Insts.CoreCloneClone.clone, Aeneas.Std.bind_tc_ok]
  step with hp as ⟨ p, hp' ⟩
  step with hq as ⟨ q, hq' ⟩
  step with hc as ⟨ c, hc' ⟩
  simp [lift]
  exact ⟨hp', hq', hc'⟩

@[step]
theorem index.merge_versions_loop0_spec (a b : Slice index.Version)
    (out : alloc.vec.Vec index.Version) (i j : Usize)
    (hi : i.val ≤ a.length) (hj : j.val ≤ b.length) (hout : out.length ≤ i.val + j.val)
    (hcap : a.length + b.length ≤ Usize.max) :
    index.merge_versions_loop0 a b out i j ⦃ out' i' j' =>
      out'.val ++ mergeL vkey (a.val.drop i'.val) (b.val.drop j'.val) =
        out.val ++ mergeL vkey (a.val.drop i.val) (b.val.drop j.val) ∧
      i'.val ≤ a.length ∧ j'.val ≤ b.length ∧ out'.length ≤ i'.val + j'.val ∧
      (i'.val = a.length ∨ j'.val = b.length) ⦄ := by
  unfold index.merge_versions_loop0
  simp only []
  split
  · split
    · step as ⟨ x, hx ⟩
      step as ⟨ y, hy ⟩
      have hda := drop_cons_of_lt a.val i.val (by scalar_tac)
      have hdb := drop_cons_of_lt b.val j.val (by scalar_tac)
      rw [← hx] at hda; rw [← hy] at hdb
      step as ⟨ o, hcmp ⟩
      obtain ⟨hlt, heq, hgt⟩ := hcmp
      replace heq : o = .eq ↔ x = y := heq.trans ⟨vkey_inj x y, fun h => h ▸ rfl⟩
      rw [hda, hdb, mergeL_cons_cons]
      split
      · step as ⟨ x', hx' ⟩
        subst x'
        step as ⟨ out1, hout1 ⟩
        step as ⟨ i3, hi3 ⟩
        step as ⟨ o', i', j', h1, h2, h3, h4, h5 ⟩
        · simp [alloc.vec.Vec.length, hout1] at *; scalar_tac
        · refine ⟨?_, h2, h3, h4, h5⟩
          rw [h1, hout1, hi3, if_pos (hlt.mp rfl), hdb]; simp
      · step as ⟨ x', hx' ⟩
        subst x'
        step as ⟨ out1, hout1 ⟩
        step as ⟨ i3, hi3 ⟩
        step as ⟨ j1, hj1 ⟩
        step as ⟨ o', i', j', h1, h2, h3, h4, h5 ⟩
        · simp [alloc.vec.Vec.length, hout1] at *; scalar_tac
        · refine ⟨?_, h2, h3, h4, h5⟩
          have hxy : x = y := heq.mp rfl
          subst hxy
          rw [h1, hout1, hi3, hj1, if_neg (lt_irrefl _), if_neg (lt_irrefl _)]; simp
      · step as ⟨ y', hy' ⟩
        subst y'
        step as ⟨ out1, hout1 ⟩
        step as ⟨ j1, hj1 ⟩
        step as ⟨ o', i', j', h1, h2, h3, h4, h5 ⟩
        · simp [alloc.vec.Vec.length, hout1] at *; scalar_tac
        · refine ⟨?_, h2, h3, h4, h5⟩
          have hyx := hgt.mp rfl
          rw [h1, hout1, hj1, if_neg (not_lt.mpr hyx.le), if_pos hyx, hda]; simp
    · simp; scalar_tac
  · simp; scalar_tac
termination_by (a.length - i.val) + (b.length - j.val)
decreasing_by all_goals scalar_decr_tac

@[step]
theorem index.merge_versions_loop1_spec (a : Slice index.Version)
    (out : alloc.vec.Vec index.Version) (i : Usize)
    (hi : i.val ≤ a.length) (hcap : out.length + (a.length - i.val) ≤ Usize.max) :
    index.merge_versions_loop1 a out i ⦃ r => r.val = out.val ++ a.val.drop i.val ⦄ := by
  unfold index.merge_versions_loop1
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have hda := drop_cons_of_lt a.val i.val (by scalar_tac)
    rw [← hx] at hda
    step as ⟨ x', hx' ⟩
    subst x'
    step as ⟨ out1, hout1 ⟩
    step as ⟨ i2, hi2 ⟩
    step as ⟨ r, hr ⟩
    · simp [alloc.vec.Vec.length, hout1] at *; scalar_tac
    · rw [hr, hout1, hda, hi2]; simp
  · have : a.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by a.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem index.merge_versions_loop2_spec (b : Slice index.Version)
    (out : alloc.vec.Vec index.Version) (j : Usize)
    (hj : j.val ≤ b.length) (hcap : out.length + (b.length - j.val) ≤ Usize.max) :
    index.merge_versions_loop2 b out j ⦃ r => r.val = out.val ++ b.val.drop j.val ⦄ := by
  unfold index.merge_versions_loop2
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have hdb := drop_cons_of_lt b.val j.val (by scalar_tac)
    rw [← hx] at hdb
    step as ⟨ x', hx' ⟩
    subst x'
    step as ⟨ out1, hout1 ⟩
    step as ⟨ j1, hj1 ⟩
    step as ⟨ r, hr ⟩
    · simp [alloc.vec.Vec.length, hout1] at *; scalar_tac
    · rw [hr, hout1, hdb, hj1]; simp
  · have : b.val.drop j.val = [] := by simp; scalar_tac
    simp [this]
termination_by b.length - j.val
decreasing_by all_goals scalar_decr_tac

/-- The extracted `merge_versions` is the sorted union `mergeL` (when the result fits in memory). -/
@[step]
theorem index.merge_versions_spec (a b : Slice index.Version)
    (hcap : a.length + b.length ≤ Usize.max) :
    index.merge_versions a b ⦃ r => r.val = mergeL vkey a.val b.val ⦄ := by
  unfold index.merge_versions
  step as ⟨ out, i, j, h1, h2, h3, h4, h5 ⟩
  step as ⟨ out1, hout1 ⟩
  step as ⟨ r, hr ⟩
  rw [hr, hout1]
  simp only [List.drop_zero, alloc.vec.Vec.new, alloc.vec.Vec.from_val, List.nil_append] at h1
  rw [← h1]
  rcases h5 with h5 | h5
  · have : a.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
  · have : b.val.drop j.val = [] := by simp; scalar_tac
    simp [this]


/-- An index in canonical form: both lists strictly sorted (what `canonical` checks). -/
def Canonical (x : index.Index) : Prop :=
  SortedBy vkey x.versions.val ∧ SortedBy idkey x.forgotten.val

/-- The extracted `merge` is the sorted union of both lists. -/
@[step]
theorem index.merge_spec (a b : index.Index)
    (hv : a.versions.length + b.versions.length ≤ Usize.max)
    (hf : a.forgotten.length + b.forgotten.length ≤ Usize.max) :
    index.merge a b ⦃ r =>
      r.versions.val = mergeL vkey a.versions.val b.versions.val ∧
      r.forgotten.val = mergeL idkey a.forgotten.val b.forgotten.val ⦄ := by
  unfold index.merge
  step as ⟨ v, hv' ⟩
  · simpa using hv
  step as ⟨ f, hf' ⟩
  · simpa using hf
  simp_all

theorem index_ext {x y : index.Index} (hv : x.versions.val = y.versions.val)
    (hf : x.forgotten.val = y.forgotten.val) : x = y := by
  obtain ⟨xv, xf⟩ := x; obtain ⟨yv, yf⟩ := y
  have := alloc.vec.Vec.ext _ _ hv
  have := alloc.vec.Vec.ext _ _ hf
  subst_vars; rfl

/-- Property 7 at the code level: merging two canonical indexes commutes. -/
theorem index.merge_comm (a b : index.Index) (ha : Canonical a) (hb : Canonical b)
    (hv : a.versions.length + b.versions.length ≤ Usize.max)
    (hf : a.forgotten.length + b.forgotten.length ≤ Usize.max) :
    index.merge a b ⦃ r1 => index.merge b a ⦃ r2 => r1 = r2 ⦄ ⦄ := by
  apply WP.spec_mono (index.merge_spec a b hv hf); intro r1 ⟨h1, h2⟩
  apply WP.spec_mono (index.merge_spec b a (by omega) (by omega)); intro r2 ⟨h3, h4⟩
  apply index_ext
  · rw [h1, h3, mergeL_comm vkey_inj _ _ ha.1 hb.1]
  · rw [h2, h4, mergeL_comm idkey_inj _ _ ha.2 hb.2]

/-- Merging a canonical index with itself gives it back. -/
theorem index.merge_idem (a : index.Index) (ha : Canonical a)
    (hv : a.versions.length + a.versions.length ≤ Usize.max)
    (hf : a.forgotten.length + a.forgotten.length ≤ Usize.max) :
    index.merge a a ⦃ r => r = a ⦄ := by
  apply WP.spec_mono (index.merge_spec a a hv hf); intro r ⟨h1, h2⟩
  apply index_ext
  · rw [h1, mergeL_idem vkey_inj _ ha.1]
  · rw [h2, mergeL_idem idkey_inj _ ha.2]

/-- Merging canonical indexes is associative. -/
theorem index.merge_assoc (a b c : index.Index) (ha : Canonical a) (hb : Canonical b)
    (hc : Canonical c)
    (hv : a.versions.length + b.versions.length + c.versions.length ≤ Usize.max)
    (hf : a.forgotten.length + b.forgotten.length + c.forgotten.length ≤ Usize.max) :
    index.merge a b ⦃ ab => index.merge b c ⦃ bc =>
      index.merge ab c ⦃ l => index.merge a bc ⦃ r => l = r ⦄ ⦄ ⦄ ⦄ := by
  apply WP.spec_mono (index.merge_spec a b (by omega) (by omega)); intro ab ⟨hab1, hab2⟩
  apply WP.spec_mono (index.merge_spec b c (by omega) (by omega)); intro bc ⟨hbc1, hbc2⟩
  have l1 := length_mergeL_le vkey a.versions.val b.versions.val
  have l2 := length_mergeL_le idkey a.forgotten.val b.forgotten.val
  have l3 := length_mergeL_le vkey b.versions.val c.versions.val
  have l4 := length_mergeL_le idkey b.forgotten.val c.forgotten.val
  apply WP.spec_mono (index.merge_spec ab c (by simp only [alloc.vec.Vec.length] at *; rw [hab1]; omega)
    (by simp only [alloc.vec.Vec.length] at *; rw [hab2]; omega)); intro l ⟨hl1, hl2⟩
  apply WP.spec_mono (index.merge_spec a bc (by simp only [alloc.vec.Vec.length] at *; rw [hbc1]; omega)
    (by simp only [alloc.vec.Vec.length] at *; rw [hbc2]; omega)); intro r ⟨hr1, hr2⟩
  apply index_ext
  · rw [hl1, hr1, hab1, hbc1, mergeL_assoc vkey_inj _ _ _ ha.1 hb.1 hc.1]
  · rw [hl2, hr2, hab2, hbc2, mergeL_assoc idkey_inj _ _ _ ha.2 hb.2 hc.2]

/-- Merge keeps canonical form, so merged indexes can be merged again. -/
theorem index.merge_canonical (a b : index.Index) (ha : Canonical a) (hb : Canonical b)
    (hv : a.versions.length + b.versions.length ≤ Usize.max)
    (hf : a.forgotten.length + b.forgotten.length ≤ Usize.max) :
    index.merge a b ⦃ r => Canonical r ⦄ := by
  apply WP.spec_mono (index.merge_spec a b hv hf); intro r ⟨h1, h2⟩
  exact ⟨h1 ▸ mergeL_sorted vkey_inj _ _ ha.1 hb.1, h2 ▸ mergeL_sorted idkey_inj _ _ ha.2 hb.2⟩

/-- Refinement to the proof model (`Storage.Index.merge` is `Finset` union): as sets, the
extracted merge is the union, so no version from either side is lost. -/
theorem index.merge_union (a b : index.Index)
    (hv : a.versions.length + b.versions.length ≤ Usize.max)
    (hf : a.forgotten.length + b.forgotten.length ≤ Usize.max) :
    index.merge a b ⦃ r =>
      (∀ v, v ∈ r.versions.val ↔ v ∈ a.versions.val ∨ v ∈ b.versions.val) ∧
      (∀ x, x ∈ r.forgotten.val ↔ x ∈ a.forgotten.val ∨ x ∈ b.forgotten.val) ⦄ := by
  apply WP.spec_mono (index.merge_spec a b hv hf); intro r ⟨h1, h2⟩
  exact ⟨fun v => h1 ▸ mem_mergeL vkey_inj _ _ v, fun x => h2 ▸ mem_mergeL idkey_inj _ _ x⟩

end StorageCore
