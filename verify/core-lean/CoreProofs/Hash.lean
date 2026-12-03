import CoreProofs.Order
open Aeneas Aeneas.Std Result

namespace StorageCore

abbrev Hash := Array U8 32#usize

/-- A hash as a list of naturals: the order on hashes is the lexicographic order of these. -/
def hkey (a : Hash) : List ℕ := a.val.map (·.val)

theorem hkey_inj {a b : Hash} : hkey a = hkey b ↔ a = b := by
  constructor
  · intro h
    apply Aeneas.Std.Array.ext
    apply List.map_injective_iff.mpr _ h
    intro x y hxy; exact UScalar.eq_of_val_eq hxy
  · rintro rfl; rfl

/-- Three-way lexicographic comparison of lists of naturals. -/
def cmpL : List ℕ → List ℕ → Ordering
  | [], [] => .eq
  | [], _ :: _ => .lt
  | _ :: _, [] => .gt
  | x :: xs, y :: ys => if x < y then .lt else if y < x then .gt else cmpL xs ys

theorem cmpL_spec : ∀ (x y : List ℕ),
    (cmpL x y = .lt ↔ x < y) ∧ (cmpL x y = .eq ↔ x = y) ∧ (cmpL x y = .gt ↔ y < x)
  | [], [] => by simp [cmpL]
  | [], _ :: _ => by simp [cmpL]
  | _ :: _, [] => by simp [cmpL]
  | x :: xs, y :: ys => by
    have ih := cmpL_spec xs ys
    simp only [cmpL, List.cons_lt_cons_iff, List.cons.injEq]
    by_cases h1 : x < y
    · simp [h1, Nat.ne_of_lt h1, Nat.not_lt.mpr (Nat.le_of_lt h1)]
      intros; omega
    · by_cases h2 : y < x
      · simp [h1, h2, Nat.ne_of_gt h2]
      · have : x = y := by omega
        subst this
        simp [ih]

@[step]
theorem order.compare_hash_loop_spec (a b : Hash) (i : Usize) (hi : i.val ≤ 32) :
    order.compare_hash_loop a b i ⦃ o => o = cmpL ((hkey a).drop i.val) ((hkey b).drop i.val) ⦄ := by
  unfold order.compare_hash_loop
  have ha := a.property
  have hb := b.property
  split
  · step as ⟨ x, hx ⟩
    step as ⟨ y, hy ⟩
    have hda : (hkey a).drop i.val = x.val :: (hkey a).drop (i.val + 1) := by
      rw [List.drop_eq_getElem_cons (by simp [hkey]; scalar_tac)]; simp [hkey, hx]
    have hdb : (hkey b).drop i.val = y.val :: (hkey b).drop (i.val + 1) := by
      rw [List.drop_eq_getElem_cons (by simp [hkey]; scalar_tac)]; simp [hkey, hy]
    rw [hda, hdb]
    split
    · have h1 : x.val < y.val := by scalar_tac
      simp only [cmpL, h1, ↓reduceIte]; simp
    · split
      · have h1 : ¬ x.val < y.val := by scalar_tac
        have h2 : y.val < x.val := by scalar_tac
        simp only [cmpL, h1, h2, ↓reduceIte]; simp
      · step as ⟨ i3, hi3 ⟩
        step as ⟨ o, ho ⟩
        have h1 : ¬ x.val < y.val := by scalar_tac
        have h2 : ¬ y.val < x.val := by scalar_tac
        simp only [cmpL, h1, h2, ↓reduceIte, ho, hi3]
  · have h32 : i.val = 32 := by scalar_tac
    simp [hkey, h32, cmpL]
termination_by 32 - i.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- `compare_hash` is the lexicographic order of the bytes. -/
@[step]
theorem order.compare_hash_spec (a b : Hash) :
    order.compare_hash a b ⦃ o =>
      (o = .lt ↔ hkey a < hkey b) ∧ (o = .eq ↔ a = b) ∧ (o = .gt ↔ hkey b < hkey a) ⦄ := by
  unfold order.compare_hash
  step*
  have := cmpL_spec (hkey a) (hkey b)
  simp_all [hkey_inj]

/-- Strictly ascending, as the Rust callers promise (`hashes_strictly_sorted`). -/
def HSorted (l : List Hash) : Prop := l.Pairwise (fun x y => hkey x < hkey y)

theorem mem_take_lt {l : List Hash} (hs : HSorted l) {mid : ℕ} (hmid : mid < l.length)
    {h : Hash} (hlt : hkey l[mid] < hkey h) :
    ∀ x ∈ l.take (mid + 1), hkey x < hkey h := by
  intro x hx
  obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hx
  simp only [List.length_take] at hj
  simp only [List.getElem_take]
  rcases Nat.lt_or_ge j mid with hjm | hjm
  · exact lt_trans ((List.pairwise_iff_getElem.mp hs) j mid (by omega) hmid hjm) hlt
  · have : j = mid := by omega
    subst this; exact hlt

theorem mem_drop_gt {l : List Hash} (hs : HSorted l) {mid : ℕ} (hmid : mid < l.length)
    {h : Hash} (hgt : hkey h < hkey l[mid]) :
    ∀ x ∈ l.drop mid, hkey h < hkey x := by
  intro x hx
  obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hx
  simp only [List.length_drop] at hj
  simp only [List.getElem_drop]
  rcases Nat.eq_zero_or_pos j with h0 | h0
  · subst h0; simpa using hgt
  · exact lt_trans hgt ((List.pairwise_iff_getElem.mp hs) mid (mid + j) hmid (by omega) (by omega))

@[step]
theorem order.contains_hash_loop_spec (sorted : Slice Hash) (h : Hash) (lo hi : Usize)
    (hs : HSorted sorted.val) (hlo : lo.val ≤ hi.val) (hhi : hi.val ≤ sorted.length)
    (hbelow : ∀ x ∈ sorted.val.take lo.val, hkey x < hkey h)
    (habove : ∀ x ∈ sorted.val.drop hi.val, hkey h < hkey x) :
    order.contains_hash_loop sorted h lo hi ⦃ b => b = true ↔ h ∈ sorted.val ⦄ := by
  unfold order.contains_hash_loop
  split
  · step as ⟨ d, hd ⟩
    step as ⟨ half, hhalf ⟩
    step as ⟨ mid, hmid ⟩
    have hmid' : mid.val < sorted.length := by scalar_tac
    step as ⟨ a, ha ⟩
    step as ⟨ o, hlt, heq, hgt ⟩
    split
    · step as ⟨ lo1, hlo1 ⟩
      step
      · rw [hlo1]
        exact mem_take_lt hs hmid' (by rw [← ha]; exact hlt.mp rfl)
      · assumption
    · have : h ∈ sorted.val := by rw [← heq.mp rfl, ha]; exact List.getElem_mem _
      simp [this]
    · step
      · exact mem_drop_gt hs hmid' (by rw [← ha]; exact hgt.mp rfl)
      · assumption
  · have heqlh : lo.val = hi.val := by scalar_tac
    simp
    intro hm
    rw [← List.take_append_drop lo.val sorted.val, List.mem_append] at hm
    rcases hm with hm | hm
    · exact lt_irrefl _ (hbelow h hm)
    · rw [heqlh] at hm; exact lt_irrefl _ (habove h hm)
termination_by hi.val - lo.val
decreasing_by all_goals (simp_all; scalar_tac)

/-- Binary search over a strictly sorted list is membership. -/
@[step]
theorem order.contains_hash_spec (sorted : Slice Hash) (h : Hash) (hs : HSorted sorted.val) :
    order.contains_hash sorted h ⦃ b => b = true ↔ h ∈ sorted.val ⦄ := by
  unfold order.contains_hash
  step*
  · simp
  · simp
end StorageCore
