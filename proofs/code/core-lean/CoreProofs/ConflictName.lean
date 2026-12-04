import CoreProofs.Order
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

@[step]
theorem index.conflict_name_loop0_spec (path : Slice U8) (ns i : Usize)
    (hi : i.val ≤ path.length) (hns : ns.val ≤ i.val)
    (hns1 : ns.val = 0 ∨ path.val[ns.val - 1]? = some 47#u8)
    (hno : ∀ k, ns.val ≤ k → k < i.val → path.val[k]? ≠ some 47#u8) :
    index.conflict_name_loop0 path ns i ⦃ r => r.val ≤ path.length ∧
      (r.val = 0 ∨ path.val[r.val - 1]? = some 47#u8) ∧
      ∀ k, r.val ≤ k → k < path.length → path.val[k]? ≠ some 47#u8 ⦄ := by
  unfold index.conflict_name_loop0
  simp only []
  split
  · have hil : i.val < path.val.length := by scalar_tac
    step as ⟨ c, hc ⟩
    have hc' : path.val[i.val]? = some c := by rw [hc]; simp [hil]
    split
    · rename_i h47
      step as ⟨ n1, hn1 ⟩
      step as ⟨ i3, hi3 ⟩
      step
      all_goals first | exact ‹_› | scalar_tac |
        (right; rw [hn1]; simp only [Nat.add_sub_cancel]; rw [hc', h47]) |
        (intro k h1 h2; rw [hn1] at h1; rw [hi3] at h2; omega)
    · rename_i h47
      step as ⟨ i3, hi3 ⟩
      step
      all_goals first | exact ‹_› | scalar_tac |
        (intro k h1 h2; rw [hi3] at h2
         rcases Nat.lt_or_ge k i.val with h | h
         · exact hno k h1 h
         · have : k = i.val := by omega
           subst this; rw [hc']; simpa using h47)
  · rw [WP.spec_ok]
    refine ⟨by scalar_tac, hns1, fun k h1 h2 => hno k h1 (by scalar_tac)⟩
termination_by path.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- The extension dot: the last `.` at or after `from`, or the length when there is none. -/
def DotOK (p : List U8) (from_ d : ℕ) : Prop :=
  (d = p.length ∧ ∀ k, from_ ≤ k → k < p.length → p[k]? ≠ some 46#u8) ∨
  (from_ ≤ d ∧ d < p.length ∧ p[d]? = some 46#u8 ∧ ∀ k, d < k → k < p.length → p[k]? ≠ some 46#u8)

@[step]
theorem index.conflict_name_loop1_spec (path : Slice U8) (from_ : ℕ) (dot j : Usize)
    (hfj : from_ ≤ j.val) (hj : j.val ≤ path.length + from_ + 1)
    (hinv : (dot.val = path.length ∧ ∀ k, from_ ≤ k → k < j.val → k < path.length → path.val[k]? ≠ some 46#u8) ∨
      (from_ ≤ dot.val ∧ dot.val < j.val ∧ dot.val < path.length ∧ path.val[dot.val]? = some 46#u8 ∧
        ∀ k, dot.val < k → k < j.val → k < path.length → path.val[k]? ≠ some 46#u8)) :
    index.conflict_name_loop1 path dot j ⦃ d => DotOK path.val from_ d.val ⦄ := by
  unfold index.conflict_name_loop1
  simp only []
  split
  · have hjl : j.val < path.val.length := by scalar_tac
    step as ⟨ c, hc ⟩
    have hc' : path.val[j.val]? = some c := by rw [hc]; simp [hjl]
    split
    · rename_i h46
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      step as ⟨ j1, hj1 ⟩
      apply WP.spec_mono (index.conflict_name_loop1_spec path from_ j j1 (by omega) (by scalar_tac)
        (Or.inr ⟨hfj, by omega, hjl, by rw [hc', h46], fun k h1 h2 h3 => by omega⟩))
      exact fun _ h => h
    · rename_i h46
      simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
      step as ⟨ j1, hj1 ⟩
      have hinv' : (dot.val = path.length ∧ ∀ k, from_ ≤ k → k < j1.val → k < path.length → path.val[k]? ≠ some 46#u8) ∨
          (from_ ≤ dot.val ∧ dot.val < j1.val ∧ dot.val < path.length ∧ path.val[dot.val]? = some 46#u8 ∧
            ∀ k, dot.val < k → k < j1.val → k < path.length → path.val[k]? ≠ some 46#u8) := by
        rw [hj1]
        rcases hinv with ⟨hd, hk⟩ | ⟨h1, h2, h3, h4, h5⟩
        · left; refine ⟨hd, fun k hk1 hk2 hk3 => ?_⟩
          rcases Nat.lt_or_ge k j.val with h | h
          · exact hk k hk1 h hk3
          · have : k = j.val := by omega
            subst this; rw [hc']; simpa using h46
        · right; refine ⟨h1, by omega, h3, h4, fun k hk1 hk2 hk3 => ?_⟩
          rcases Nat.lt_or_ge k j.val with h | h
          · exact h5 k hk1 h hk3
          · have : k = j.val := by omega
            subst this; rw [hc']; simpa using h46
      apply WP.spec_mono (index.conflict_name_loop1_spec path from_ dot j1 (by omega) (by scalar_tac) hinv')
      exact fun _ h => h
  · rw [WP.spec_ok]
    rcases hinv with ⟨hd, hk⟩ | ⟨h1, h2, h3, h4, h5⟩
    · left; exact ⟨hd, fun k h1 h2 => hk k h1 (by scalar_tac) h2⟩
    · right; exact ⟨h1, h3, h4, fun k hk1 hk2 => h5 k hk1 (by scalar_tac) hk2⟩
termination_by path.length - j.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem index.conflict_name_loop2_spec (path : Slice U8) (dot : Usize) (out : alloc.vec.Vec U8)
    (a : Usize) (hd : dot.val ≤ path.length) (ha : a.val ≤ dot.val)
    (hcap : out.length + (dot.val - a.val) ≤ Usize.max) :
    index.conflict_name_loop2 path dot out a ⦃ r =>
      r.val = out.val ++ (path.val.take dot.val).drop a.val ⦄ := by
  unfold index.conflict_name_loop2
  split
  · have hal : a.val < path.val.length := by scalar_tac
    step as ⟨ c, hc ⟩
    step as ⟨ o1, ho1 ⟩
    step as ⟨ a1, ha1 ⟩
    have hd' : (path.val.take dot.val).drop a.val = c :: (path.val.take dot.val).drop (a.val + 1) := by
      rw [List.drop_eq_getElem_cons (by simp; scalar_tac)]; simp [hc]
    step
    all_goals first | scalar_tac | (simp [alloc.vec.Vec.length, ho1] at *; scalar_tac) |
      (rename_i r hr; rw [hr, ho1, ha1, hd']; simp)
  · rw [WP.spec_ok]
    have : (path.val.take dot.val).drop a.val = [] := by simp; scalar_tac
    simp [this]
termination_by dot.val - a.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem index.conflict_name_loop3_spec (out : alloc.vec.Vec U8) (tag : Std.Array U8 16#usize)
    (b : Usize) (hb : b.val ≤ 16) (hcap : out.length + (16 - b.val) ≤ Usize.max) :
    index.conflict_name_loop3 out tag b ⦃ r => r.val = out.val ++ tag.val.drop b.val ⦄ := by
  unfold index.conflict_name_loop3
  have htl : tag.val.length = 16 := by simp
  simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
  split
  · rename_i hlt
    have hbl : b.val < 16 := by simp [Array.to_slice] at hlt; scalar_tac
    step as ⟨ c, hc ⟩
    step as ⟨ o1, ho1 ⟩
    step as ⟨ b1, hb1 ⟩
    have hd' : tag.val.drop b.val = c :: tag.val.drop (b.val + 1) := by
      rw [List.drop_eq_getElem_cons (by omega)]; simp [hc]
    step
    all_goals first | scalar_tac | (simp [alloc.vec.Vec.length, ho1] at *; scalar_tac) |
      (rename_i r hr; rw [hr, ho1, hb1, hd']; simp)
  · rename_i hlt
    rw [WP.spec_ok]
    have : tag.val.drop b.val = [] := by simp [Array.to_slice] at hlt; simp; scalar_tac
    simp [this]
termination_by 16 - b.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem index.conflict_name_loop4_spec (device : Slice U8) (out : alloc.vec.Vec U8) (c : Usize)
    (hc : c.val ≤ device.length) (hcap : out.length + (device.length - c.val) ≤ Usize.max) :
    index.conflict_name_loop4 device out c ⦃ r => r.val = out.val ++ device.val.drop c.val ⦄ := by
  unfold index.conflict_name_loop4
  simp only []
  split
  · step as ⟨ x, hx ⟩
    step as ⟨ o1, ho1 ⟩
    step as ⟨ c1, hc1 ⟩
    have hd' : device.val.drop c.val = x :: device.val.drop (c.val + 1) := by
      rw [List.drop_eq_getElem_cons (by scalar_tac)]; simp [hx]
    step
    all_goals first | scalar_tac | (simp [alloc.vec.Vec.length, ho1] at *; scalar_tac) |
      (rename_i r hr; rw [hr, ho1, hc1, hd']; simp)
  · rw [WP.spec_ok]
    have : device.val.drop c.val = [] := by simp; scalar_tac
    simp [this]
termination_by device.length - c.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem index.conflict_name_loop5_spec (path : Slice U8) (out : alloc.vec.Vec U8) (d : Usize)
    (hd : d.val ≤ path.length) (hcap : out.length + (path.length - d.val) ≤ Usize.max) :
    index.conflict_name_loop5 path out d ⦃ r => r.val = out.val ++ path.val.drop d.val ⦄ := by
  unfold index.conflict_name_loop5
  simp only []
  split
  · step as ⟨ x, hx ⟩
    step as ⟨ o1, ho1 ⟩
    step as ⟨ d1, hd1 ⟩
    have hd' : path.val.drop d.val = x :: path.val.drop (d.val + 1) := by
      rw [List.drop_eq_getElem_cons (by scalar_tac)]; simp [hx]
    step
    all_goals first | scalar_tac | (simp [alloc.vec.Vec.length, ho1] at *; scalar_tac) |
      (rename_i r hr; rw [hr, ho1, hd1, hd']; simp)
  · rw [WP.spec_ok]
    have : path.val.drop d.val = [] := by simp; scalar_tac
    simp [this]
termination_by path.length - d.val
decreasing_by all_goals scalar_decr_tac

/-- " (conflict from " -/
def conflictTag : List U8 :=
  [32#u8, 40#u8, 99#u8, 111#u8, 110#u8, 102#u8, 108#u8, 105#u8, 99#u8,
   116#u8, 32#u8, 102#u8, 114#u8, 111#u8, 109#u8, 32#u8]

/-- `conflict_name`: the path with " (conflict from DEVICE)" put before the extension of its
file name (or at the end when it has none): `dir/report.pdf` becomes
`dir/report (conflict from laptop).pdf`. The dot `d` is the last `.` of the file name past its
first character (so `.bashrc` has no extension), and the file name starts after the last `/`. -/
theorem index.conflict_name_spec (path device : Slice U8)
    (hcap : path.length + device.length + 17 ≤ Usize.max) :
    index.conflict_name path device ⦃ r => ∃ ns d : ℕ,
      (ns = 0 ∨ path.val[ns - 1]? = some 47#u8) ∧
      (∀ k, ns ≤ k → k < path.length → path.val[k]? ≠ some 47#u8) ∧
      DotOK path.val (ns + 1) d ∧
      r.val = path.val.take d ++ conflictTag ++ device.val ++ [41#u8] ++ path.val.drop d ⦄ := by
  unfold index.conflict_name
  apply WP.spec_bind (index.conflict_name_loop0_spec path 0#usize 0#usize (by simp) (by simp)
    (by simp) (by intro k hk1 hk2; simp at hk2))
  intro ns ⟨h1, h2, h3⟩
  step as ⟨ j, hj ⟩
  apply WP.spec_bind (index.conflict_name_loop1_spec path (ns.val + 1) path.len j (by omega)
    (by scalar_tac) (Or.inl ⟨by simp [Slice.length], fun k h1 h2 h3 => by omega⟩))
  intro d hd
  have hdl : d.val ≤ path.length := by
    rcases hd with ⟨h, _⟩ | ⟨_, h, _⟩ <;> scalar_tac
  step as ⟨ o, ho ⟩
  have hol : o.val.length = d.val := by rw [ho]; simp; scalar_tac
  step as ⟨ o1, ho1 ⟩
  all_goals try (simp only [alloc.vec.Vec.length, hol]; scalar_tac; done)
  have ho1l : o1.val.length = d.val + 16 := by rw [ho1, List.length_append, hol]; simp
  step as ⟨ o2, ho2 ⟩
  all_goals try (simp only [alloc.vec.Vec.length, ho1l]; scalar_tac; done)
  have ho2l : o2.val.length = d.val + 16 + device.length := by rw [ho2, List.length_append, ho1l]; simp
  step as ⟨ o3, ho3 ⟩
  all_goals try (simp only [alloc.vec.Vec.length, ho2l]; scalar_tac; done)
  have ho3l : o3.val.length = d.val + 16 + device.length + 1 := by rw [ho3, List.length_append, ho2l]; simp
  step as ⟨ o4, ho4 ⟩
  all_goals try (simp only [alloc.vec.Vec.length, ho3l]; scalar_tac; done)
  refine ⟨ns.val, d.val, h2, h3, hd, ?_⟩
  rw [ho4, ho3, ho2, ho1, ho]
  simp [conflictTag]

end StorageCore
