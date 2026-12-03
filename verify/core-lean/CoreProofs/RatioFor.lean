import CoreProofs.MergeVersions
import CoreProofs.Ratio
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

/-- `folder` covers `path`: empty, or a prefix of it ending at a `/` (or the whole path). -/
def InFolder (f p : List U8) : Prop :=
  f = [] ∨ (f.length ≤ p.length ∧ f = p.take f.length ∧
    (f.length = p.length ∨ f.getLast? = some 47#u8 ∨ p[f.length]? = some 47#u8))

@[step]
theorem ratio.in_folder_loop_spec (folder path : Slice U8) (i : Usize)
    (hfp : folder.length ≤ path.length) (hne : folder.val ≠ []) (hi : i.val ≤ folder.length)
    (hpre : folder.val.take i.val = path.val.take i.val) :
    ratio.in_folder_loop folder path i ⦃ b => b = true ↔ InFolder folder.val path.val ⦄ := by
  unfold ratio.in_folder_loop
  simp only []
  split
  · have hi' : i.val < folder.val.length := by scalar_tac
    have hip : i.val < path.val.length := by scalar_tac
    step as ⟨ x, hx ⟩
    step as ⟨ y, hy ⟩
    split
    · rename_i hxy
      rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
      rintro (h | ⟨_, h2, _⟩)
      · exact hne h
      · have e1 := List.getElem_of_eq h2 hi'
        simp only [List.getElem_take] at e1
        simp at hxy; exact hxy (by rw [hx, hy, e1])
    · rename_i hxy
      have hxy' : x = y := UScalar.eq_of_val_eq (by simpa using hxy)
      have hpre' : folder.val.take (i.val + 1) = path.val.take (i.val + 1) := by
        rw [List.take_succ_eq_append_getElem hi', List.take_succ_eq_append_getElem hip, hpre, ← hx, ← hy, hxy']
      step as ⟨ i4, hi4 ⟩
      step
      all_goals first | exact ‹_› | (rw [hi4]; exact hpre') | scalar_tac
  · have hfl : i.val = folder.val.length := by scalar_tac
    have hf : folder.val = path.val.take folder.val.length := by
      rw [← hfl, ← hpre, hfl, List.take_length]
    have hfp' : folder.val.length ≤ path.val.length := hfp
    split
    · rename_i heq
      rw [WP.spec_ok]; simp only [true_iff]
      right; exact ⟨hfp', hf, Or.inl (by have := congrArg UScalar.val heq; simpa using this)⟩
    · rename_i hne'
      have hne'' : folder.val.length ≠ path.val.length := by simpa using hne'
      have hpos : 0 < folder.val.length := List.length_pos_iff.mpr hne
      step as ⟨ i5, hi5 ⟩
      step as ⟨ c, hc ⟩
      have hlast : folder.val.getLast? = some c := by
        have hi5' : i5.val = folder.val.length - 1 := by clear hf; scalar_tac
        rw [hc]
        have : folder.val.getLast? = folder.val[i5.val]? := by rw [List.getLast?_eq_getElem?, hi5']
        rw [this, List.getElem?_eq_getElem]
      split
      · rename_i h47
        rw [WP.spec_ok]; simp only [true_iff]
        right; exact ⟨hfp', hf, Or.inr (Or.inl (by rw [hlast, h47]))⟩
      · rename_i h47
        have hlt : folder.val.length < path.val.length := by omega
        step as ⟨ d, hd ⟩
        try rw [WP.spec_ok]
        have hpd : path.val[folder.val.length]? = some d := by
          rw [hd]; simp [List.getElem?_eq_getElem hlt]
        constructor
        · intro h; right; exact ⟨hfp', hf, Or.inr (Or.inr (by rw [hpd]; simpa using h))⟩
        · rintro (h | ⟨_, _, h3⟩)
          · exact absurd h hne
          · rcases h3 with h3 | h3 | h3
            · exact absurd h3 hne''
            · rw [hlast] at h3; simp at h3; exact absurd h3 h47
            · rw [hpd] at h3; simpa using h3
termination_by folder.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `in_folder` is `InFolder`: the rule's folder covers the path. -/
@[step]
theorem ratio.in_folder_spec (folder path : Slice U8) :
    ratio.in_folder folder path ⦃ b => b = true ↔ InFolder folder.val path.val ⦄ := by
  unfold ratio.in_folder
  step as ⟨ e, he ⟩
  split
  · rw [WP.spec_ok]; simp only [true_iff]; left
    have : folder.val.length = 0 := by
      have h := he; rw [eq_true ‹e = true›] at h; simpa using h
    exact List.eq_nil_of_length_eq_zero this
  · have hne : folder.val ≠ [] := by
      intro h; apply ‹¬e = true›
      have : folder.length = 0 := by show folder.val.length = 0; rw [h]; rfl
      rw [he]; exact this
    split
    · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
      rintro (h | ⟨h1, -, -⟩)
      · exact hne h
      · scalar_tac
    · clear he
      step*
      all_goals simp

/-- Rule `a` is deeper than `b`: a longer folder, or as long and lower bytes. -/
def Deeper (a b : ratio.Rule) : Prop :=
  b.folder.val.length < a.folder.val.length ∨
    (a.folder.val.length = b.folder.val.length ∧ bkey a.folder.val < bkey b.folder.val)

theorem deeper_irrefl (a : ratio.Rule) : ¬ Deeper a a := by
  rintro (h | ⟨_, h⟩) <;> exact lt_irrefl _ h

theorem deeper_trans {a b c : ratio.Rule} (h1 : Deeper a b) (h2 : Deeper b c) : Deeper a c := by
  unfold Deeper at *
  rcases h1 with h1 | ⟨e1, h1⟩ <;> rcases h2 with h2 | ⟨e2, h2⟩
  · left; omega
  · left; omega
  · left; omega
  · right; exact ⟨by omega, lt_trans h1 h2⟩

@[step]
theorem ratio.deeper_rule_spec (a b : ratio.Rule) :
    ratio.deeper_rule a b ⦃ r => r = true ↔ Deeper a b ⦄ := by
  unfold ratio.deeper_rule Deeper
  simp only []
  split
  · rw [WP.spec_ok]; simp only [true_iff]; left; scalar_tac
  · split
    · rename_i h1 h2
      have hl : a.folder.val.length = b.folder.val.length := by scalar_tac
      step as ⟨ o, hcmp ⟩
      obtain ⟨hlt, heq, hgt⟩ := hcmp
      simp only [Vec.deref_val] at hlt heq hgt
      cases o with
      | lt => rw [WP.spec_ok]; simp only [true_iff]; right; exact ⟨hl, hlt.mp rfl⟩
      | eq =>
        rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
        rintro (h | ⟨_, h⟩)
        · omega
        · rw [heq.mp rfl] at h; exact lt_irrefl _ h
      | gt =>
        rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
        rintro (h | ⟨_, h⟩)
        · omega
        · exact lt_asymm h (hgt.mp rfl)
    · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff]
      rintro (h | ⟨h, _⟩) <;> scalar_tac

/-- A rule applies to a path: a valid ratio, and its folder covers the path. -/
def Covers (r : ratio.Rule) (path : List U8) : Prop :=
  ValidRatio r.k.val r.m.val ∧ InFolder r.folder.val path

/-- After looking at the first `i` rules, `best` is a deepest applying rule, if any applies. -/
def PickInv (rules : List ratio.Rule) (path : List U8) (best : Option Usize) (i : ℕ) : Prop :=
  match best with
  | none => ∀ j (h : j < rules.length), j < i → ¬ Covers rules[j] path
  | some b => ∃ hb : b.val < rules.length, b.val < i ∧ Covers rules[b.val] path ∧
      ∀ j (h : j < rules.length), j < i → Covers rules[j] path → ¬ Deeper rules[j] rules[b.val]

@[step]
theorem ratio.pick_spec (rules : Slice ratio.Rule) (path : Slice U8) (i : Usize)
    (best : Option Usize) (hi : i.val < rules.length)
    (hinv : PickInv rules.val path.val best i.val) :
    ratio.pick rules path i best ⦃ b => PickInv rules.val path.val b (i.val + 1) ⦄ := by
  unfold ratio.pick
  have hil : i.val < rules.val.length := hi
  step as ⟨ r, hr ⟩
  have keep : ¬ Covers rules.val[i.val] path.val → PickInv rules.val path.val best (i.val + 1) := by
    intro hnc
    cases best with
    | none =>
      intro j hj hji
      rcases Nat.lt_or_ge j i.val with h | h
      · exact hinv j hj h
      · have : j = i.val := by omega
        subst this; exact hnc
    | some b =>
      obtain ⟨hb, hbi, hcb, hall⟩ := hinv
      refine ⟨hb, by omega, hcb, fun j hj hji hcj => ?_⟩
      rcases Nat.lt_or_ge j i.val with h | h
      · exact hall j hj h hcj
      · have : j = i.val := by omega
        subst this; exact absurd hcj hnc
  step as ⟨ v, hv ⟩
  split
  · have hvr : ValidRatio r.k.val r.m.val := hv.mp ‹_›
    step as ⟨ f, hf ⟩
    simp only [Vec.deref_val] at hf
    split
    · have hcov : Covers rules.val[i.val] path.val := by rw [← hr]; exact ⟨hvr, hf.mp ‹_›⟩
      cases best with
      | none =>
        rw [WP.spec_ok]
        refine ⟨hil, by omega, hcov, fun j hj hji hcj => ?_⟩
        rcases Nat.lt_or_ge j i.val with h | h
        · exact absurd hcj (hinv j hj h)
        · have : j = i.val := by omega
          subst this; exact deeper_irrefl _
      | some b =>
        obtain ⟨hb, hbi, hcb, hall⟩ := hinv
        simp only []
        step as ⟨ r1, hr1 ⟩
        step as ⟨ d, hd ⟩
        split
        · have hdeep : Deeper rules.val[i.val] rules.val[b.val] := by rw [← hr, ← hr1]; exact hd.mp ‹_›
          rw [WP.spec_ok]
          refine ⟨hil, by omega, hcov, fun j hj hji hcj hdj => ?_⟩
          rcases Nat.lt_or_ge j i.val with h | h
          · exact hall j hj h hcj (deeper_trans hdj hdeep)
          · have : j = i.val := by omega
            subst this; exact deeper_irrefl _ hdj
        · have hnd : ¬ Deeper rules.val[i.val] rules.val[b.val] := by
            rw [← hr, ← hr1]; exact fun h => ‹¬d = true› (hd.mpr h)
          rw [WP.spec_ok]
          refine ⟨hb, by omega, hcb, fun j hj hji hcj => ?_⟩
          rcases Nat.lt_or_ge j i.val with h | h
          · exact hall j hj h hcj
          · have : j = i.val := by omega
            subst this; exact hnd
    · rw [WP.spec_ok]; apply keep
      rw [← hr]; exact fun ⟨_, h⟩ => ‹¬f = true› (hf.mpr h)
  · rw [WP.spec_ok]; apply keep
    rw [← hr]; exact fun ⟨h, _⟩ => ‹¬v = true› (hv.mpr h)

@[step]
theorem ratio.ratio_for_loop_spec (rules : Slice ratio.Rule) (path : Slice U8)
    (best : Option Usize) (i : Usize) (hi : i.val ≤ rules.length)
    (hinv : PickInv rules.val path.val best i.val) :
    ratio.ratio_for_loop rules path best i ⦃ b => PickInv rules.val path.val b rules.length ⦄ := by
  unfold ratio.ratio_for_loop
  simp only []
  split
  · step as ⟨ b1, hb1 ⟩
    step as ⟨ i2, hi2 ⟩
    step
    all_goals first | exact ‹_› | (rw [hi2]; exact hb1) | scalar_tac
  · rw [WP.spec_ok]
    have : i.val = rules.length := by scalar_tac
    rw [← this]; exact hinv
termination_by rules.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `ratio_for` returns the ratio of a deepest applying rule (valid ratio, folder covering the
path; no applying rule is deeper), or the default 2+1 when none applies. -/
theorem ratio.ratio_for_spec (rules : Slice ratio.Rule) (path : Slice U8) :
    ratio.ratio_for rules path ⦃ km =>
      (∃ b, ∃ hb : b < rules.val.length, Covers rules.val[b] path.val ∧
        (∀ j (h : j < rules.val.length), Covers rules.val[j] path.val →
          ¬ Deeper rules.val[j] rules.val[b]) ∧
        km = (rules.val[b].k, rules.val[b].m)) ∨
      ((∀ j (h : j < rules.val.length), ¬ Covers rules.val[j] path.val) ∧
        km.1.val = 2 ∧ km.2.val = 1) ⦄ := by
  unfold ratio.ratio_for
  step as ⟨ best, hb ⟩
  · intro j hj h; simp at h
  cases best with
  | none =>
    simp only [WP.spec_ok]
    right; refine ⟨fun j hj => hb j hj hj, by simp [ratio.DEFAULT_K], by simp [ratio.DEFAULT_M]⟩
  | some b =>
    obtain ⟨hbl, -, hcb, hall⟩ := hb
    simp only []
    step as ⟨ r, hr ⟩
    left
    exact ⟨b.val, hbl, hcb, fun j hj hc => hall j hj hj hc, by rw [hr]; simp⟩

end StorageCore
