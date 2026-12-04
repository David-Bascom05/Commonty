import Mathlib

/-! Sorted union of strictly sorted lists, the model the extracted merges are proved equal to. -/

namespace StorageCore

variable {α K : Type} [LinearOrder K] (key : α → K)

def mergeL : List α → List α → List α
  | [], ys => ys
  | x :: xs, [] => x :: xs
  | x :: xs, y :: ys =>
    if key x < key y then x :: mergeL (xs) (y :: ys)
    else if key y < key x then y :: mergeL (x :: xs) ys
    else x :: mergeL xs ys
termination_by xs ys => xs.length + ys.length

@[simp] theorem mergeL_nil_left (ys : List α) : mergeL key [] ys = ys := by
  unfold mergeL; rfl

@[simp] theorem mergeL_nil_right (xs : List α) : mergeL key xs [] = xs := by
  cases xs <;> unfold mergeL <;> rfl

theorem mergeL_cons_cons (x y : α) (xs ys : List α) :
    mergeL key (x :: xs) (y :: ys) =
      if key x < key y then x :: mergeL key xs (y :: ys)
      else if key y < key x then y :: mergeL key (x :: xs) ys
      else x :: mergeL key xs ys := by
  rw [mergeL]

/-- Strictly ascending by key. -/
def SortedBy (l : List α) : Prop := l.Pairwise (fun x y => key x < key y)

theorem length_mergeL_le : ∀ (xs ys : List α), (mergeL key xs ys).length ≤ xs.length + ys.length
  | [], ys => by simp
  | x :: xs, [] => by simp
  | x :: xs, y :: ys => by
    rw [mergeL_cons_cons]
    split
    · have := length_mergeL_le xs (y :: ys); simp at *; omega
    · split
      · have := length_mergeL_le (x :: xs) ys; simp at *; omega
      · have := length_mergeL_le xs ys; simp at *; omega
termination_by xs ys => xs.length + ys.length

variable {key}

theorem mem_mergeL (hinj : ∀ a b, key a = key b → a = b) :
    ∀ (xs ys : List α) (z : α), z ∈ mergeL key xs ys ↔ z ∈ xs ∨ z ∈ ys
  | [], ys, z => by simp
  | x :: xs, [], z => by simp
  | x :: xs, y :: ys, z => by
    rw [mergeL_cons_cons]
    split
    · have := mem_mergeL hinj xs (y :: ys) z
      simp only [List.mem_cons] at this ⊢; tauto
    · split
      · have := mem_mergeL hinj (x :: xs) ys z
        simp only [List.mem_cons] at this ⊢; tauto
      · have hxy : x = y := hinj _ _ (le_antisymm (not_lt.mp ‹_›) (not_lt.mp ‹_›))
        subst hxy
        have := mem_mergeL hinj xs ys z
        simp only [List.mem_cons] at this ⊢; tauto
termination_by xs ys => xs.length + ys.length

theorem sortedBy_cons {x : α} {xs : List α} :
    SortedBy key (x :: xs) ↔ (∀ y ∈ xs, key x < key y) ∧ SortedBy key xs := by
  simp [SortedBy, List.pairwise_cons]

theorem mergeL_sorted (hinj : ∀ a b, key a = key b → a = b) :
    ∀ (xs ys : List α), SortedBy key xs → SortedBy key ys → SortedBy key (mergeL key xs ys)
  | [], ys, _, hy => by simpa using hy
  | x :: xs, [], hx, _ => by simpa using hx
  | x :: xs, y :: ys, hx, hy => by
    rw [sortedBy_cons] at hx hy
    rw [mergeL_cons_cons]
    split
    · rename_i hlt
      refine sortedBy_cons.mpr ⟨fun z hz => ?_, mergeL_sorted hinj xs (y :: ys) hx.2 (sortedBy_cons.mpr hy)⟩
      rcases (mem_mergeL hinj _ _ z).mp hz with h | h
      · exact hx.1 z h
      · rcases List.mem_cons.mp h with rfl | h
        · exact hlt
        · exact lt_trans hlt (hy.1 z h)
    · split
      · rename_i _ hlt
        refine sortedBy_cons.mpr ⟨fun z hz => ?_, mergeL_sorted hinj (x :: xs) ys (sortedBy_cons.mpr hx) hy.2⟩
        rcases (mem_mergeL hinj _ _ z).mp hz with h | h
        · rcases List.mem_cons.mp h with rfl | h
          · exact hlt
          · exact lt_trans hlt (hx.1 z h)
        · exact hy.1 z h
      · rename_i h1 h2
        have hxy : key x = key y := le_antisymm (not_lt.mp h2) (not_lt.mp h1)
        refine sortedBy_cons.mpr ⟨fun z hz => ?_, mergeL_sorted hinj xs ys hx.2 hy.2⟩
        rcases (mem_mergeL hinj _ _ z).mp hz with h | h
        · exact hx.1 z h
        · rw [hxy]; exact hy.1 z h
termination_by xs ys => xs.length + ys.length

/-- Two strictly sorted lists with the same members are equal. -/
theorem sortedBy_ext : ∀ (xs ys : List α), SortedBy key xs → SortedBy key ys →
    (∀ z, z ∈ xs ↔ z ∈ ys) → xs = ys
  | [], [], _, _, _ => rfl
  | [], y :: ys, _, _, h => by simpa using (h y).mpr (by simp)
  | x :: xs, [], _, _, h => by simpa using (h x).mp (by simp)
  | x :: xs, y :: ys, hx, hy, h => by
    rw [sortedBy_cons] at hx hy
    have hxy : x = y := by
      have hx' := (h x).mp (by simp)
      have hy' := (h y).mpr (by simp)
      rcases List.mem_cons.mp hx' with e | hx'
      · exact e
      rcases List.mem_cons.mp hy' with e | hy'
      · exact e.symm
      exact absurd (lt_trans (hy.1 x hx') (hx.1 y hy')) (lt_irrefl _)
    subst hxy
    congr 1
    apply sortedBy_ext xs ys hx.2 hy.2
    intro z
    constructor
    · intro hz
      have := (h z).mp (List.mem_cons_of_mem _ hz)
      rcases List.mem_cons.mp this with rfl | h'
      · exact absurd (hx.1 z hz) (lt_irrefl _)
      · exact h'
    · intro hz
      have := (h z).mpr (List.mem_cons_of_mem _ hz)
      rcases List.mem_cons.mp this with rfl | h'
      · exact absurd (hy.1 z hz) (lt_irrefl _)
      · exact h'

/-- Read as sets, the sorted merge is the union: the proof model's `merge` on `Finset`s. -/
theorem mergeL_toFinset [DecidableEq α] (hinj : ∀ a b, key a = key b → a = b) (xs ys : List α) :
    (mergeL key xs ys).toFinset = xs.toFinset ∪ ys.toFinset := by
  ext z; simp [mem_mergeL hinj]

variable (hinj : ∀ a b, key a = key b → a = b)
include hinj

theorem mergeL_comm (xs ys : List α) (hx : SortedBy key xs) (hy : SortedBy key ys) :
    mergeL key xs ys = mergeL key ys xs :=
  sortedBy_ext _ _ (mergeL_sorted hinj _ _ hx hy) (mergeL_sorted hinj _ _ hy hx)
    (fun z => by rw [mem_mergeL hinj, mem_mergeL hinj]; tauto)

theorem mergeL_assoc (xs ys zs : List α) (hx : SortedBy key xs) (hy : SortedBy key ys)
    (hz : SortedBy key zs) :
    mergeL key (mergeL key xs ys) zs = mergeL key xs (mergeL key ys zs) :=
  sortedBy_ext _ _ (mergeL_sorted hinj _ _ (mergeL_sorted hinj _ _ hx hy) hz)
    (mergeL_sorted hinj _ _ hx (mergeL_sorted hinj _ _ hy hz))
    (fun z => by simp only [mem_mergeL hinj]; tauto)

theorem mergeL_idem (xs : List α) (hx : SortedBy key xs) : mergeL key xs xs = xs :=
  sortedBy_ext _ _ (mergeL_sorted hinj _ _ hx hx) hx
    (fun z => by rw [mem_mergeL hinj]; tauto)

end StorageCore
