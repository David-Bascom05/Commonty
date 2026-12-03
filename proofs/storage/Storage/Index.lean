import Storage.Basic

/-!
Properties 7 and 8: syncing converges, and keeping both never loses a version.

The per-owner index is the set of every version any device has saved. A version names its
path, its device and sequence number, its device clock, a Lamport clock, and its parents: the
versions of that path the device had as current when it saved. Devices exchange versions
(singly, in batches, or whole indexes), late, out of order and repeated; receiving is set
union.

What a device shows for a path is computed from the set:
* heads: versions of the path no other version lists as a parent;
* the main version: the head with the newest (time, device, seq);
* conflicts: the other heads, shown beside the file;
* history: versions of the path that a later version lists as a parent.

* `merge_comm`, `merge_assoc`, `merge_idem`: the index is a join-semilattice under merge (a
  state-based CRDT).
* `converge`: devices that received the same versions, in any order and any number of times,
  have equal indexes, hence equal views (`converge_view`).
* `keep_both`: every version ever saved by any device that a device has received is shown,
  under its path as main, conflict or history.
* `concurrent_saves_both_shown`: two devices that save the same path without seeing each other's
  save: after sync both versions are heads, one main and the other a conflict.
* `main_exists`, `main_unique`: every path with a version has exactly one main version.
* `save_is_main`: a version just saved is its path's only head.
* `converge2`, `keep_both_unless_purged`: the same with deletes for good, as a second grow-only
  set of purged ids.
-/

open Finset

namespace Storage.Index

abbrev DeviceId := ℕ

structure VersionId where
  device : ℕ
  seq : ℕ
deriving DecidableEq, Repr

structure Version where
  id : VersionId
  path : String
  /-- The saving device's clock. Used only to choose the main version. -/
  time : ℕ
  /-- One more than the largest Lamport clock the device had seen. -/
  clock : ℕ
  parents : List VersionId
  deleted : Bool
  chunks : List ℕ
deriving DecidableEq

abbrev Idx := Finset Version

/-! ### Merge is a join-semilattice -/

def merge (a b : Idx) : Idx := a ∪ b

theorem merge_comm (a b : Idx) : merge a b = merge b a := Finset.union_comm a b

theorem merge_assoc (a b c : Idx) : merge (merge a b) c = merge a (merge b c) :=
  Finset.union_assoc a b c

theorem merge_idem (a : Idx) : merge a a = a := Finset.union_self a

theorem merge_eq_sup (a b : Idx) : merge a b = a ⊔ b := rfl

/-- Merge never drops a version. -/
theorem subset_merge_left (a b : Idx) : a ⊆ merge a b := Finset.subset_union_left

theorem subset_merge_right (a b : Idx) : b ⊆ merge a b := Finset.subset_union_right

/-- A device applies the batches it receives, in the order they arrive. A batch can be one new
version, several, or another device's whole index. -/
def applyAll (st : Idx) (batches : List Idx) : Idx := batches.foldl merge st

theorem applyAll_eq (st : Idx) (batches : List Idx) :
    applyAll st batches = st ∪ batches.foldr (· ∪ ·) ∅ := by
  induction batches generalizing st with
  | nil => simp [applyAll]
  | cons b bs ih =>
      simp only [applyAll, List.foldl_cons] at ih ⊢
      rw [ih]; simp [merge, Finset.union_assoc]

theorem mem_foldr_union (batches : List Idx) (v : Version) :
    v ∈ batches.foldr (· ∪ ·) ∅ ↔ ∃ b ∈ batches, v ∈ b := by
  induction batches with
  | nil => simp
  | cons b bs ih => simp [ih]

/-- Property 7: devices that start from the same index and receive the same batches, in any
order, with any repeats, end with the same index. -/
theorem converge (st : Idx) (l₁ l₂ : List Idx) (hsame : ∀ b, b ∈ l₁ ↔ b ∈ l₂) :
    applyAll st l₁ = applyAll st l₂ := by
  rw [applyAll_eq, applyAll_eq]
  ext v
  simp only [Finset.mem_union, mem_foldr_union]
  constructor
  · rintro (h | ⟨b, hb, hv⟩)
    · exact Or.inl h
    · exact Or.inr ⟨b, (hsame b).mp hb, hv⟩
  · rintro (h | ⟨b, hb, hv⟩)
    · exact Or.inl h
    · exact Or.inr ⟨b, (hsame b).mpr hb, hv⟩

/-- Stronger: the index depends only on the set of versions received, however batched. -/
theorem converge_versions (st : Idx) (l₁ l₂ : List Idx)
    (hsame : ∀ v, (∃ b ∈ l₁, v ∈ b) ↔ (∃ b ∈ l₂, v ∈ b)) :
    applyAll st l₁ = applyAll st l₂ := by
  rw [applyAll_eq, applyAll_eq]
  ext v
  simp only [Finset.mem_union, mem_foldr_union, hsame]

/-- Nothing received is ever dropped. -/
theorem applyAll_keeps (st : Idx) (batches : List Idx) (b : Idx) (hb : b ∈ batches) :
    st ⊆ applyAll st batches ∧ b ⊆ applyAll st batches := by
  rw [applyAll_eq]
  refine ⟨Finset.subset_union_left, fun v hv => Finset.mem_union_right _ ?_⟩
  exact (mem_foldr_union batches v).mpr ⟨b, hb, hv⟩

/-! ### The view of a path -/

/-- `v` is superseded in `s`: a later version lists it as a parent. -/
def Superseded (s : Idx) (v : Version) : Prop := ∃ w ∈ s, v.id ∈ w.parents

instance (s : Idx) (v : Version) : Decidable (Superseded s v) := by
  unfold Superseded; infer_instance

def heads (s : Idx) (p : String) : Idx := s.filter fun v => v.path = p ∧ ¬ Superseded s v

def history (s : Idx) (p : String) : Idx := s.filter fun v => v.path = p ∧ Superseded s v

/-- `w` sorts no later than `v` when choosing the main version: by time, then device, then
sequence number. -/
def keyLE (w v : Version) : Prop :=
  w.time < v.time ∨ (w.time = v.time ∧ (w.id.device < v.id.device ∨
    (w.id.device = v.id.device ∧ w.id.seq ≤ v.id.seq)))

instance (w v : Version) : Decidable (keyLE w v) := by unfold keyLE; infer_instance

/-- The main version of its path: a head no other head sorts after. -/
def IsMain (s : Idx) (v : Version) : Prop :=
  v ∈ heads s v.path ∧ ∀ w ∈ heads s v.path, keyLE w v

/-- Shown beside the file as a conflict: a head that is not the main version. -/
def IsConflict (s : Idx) (v : Version) : Prop := v ∈ heads s v.path ∧ ¬ IsMain s v

def InHistory (s : Idx) (v : Version) : Prop := v ∈ history s v.path

/-- How a device shows a version. -/
def Shown (s : Idx) (v : Version) : Prop := IsMain s v ∨ IsConflict s v ∨ InHistory s v

theorem shown_of_mem (s : Idx) (v : Version) (hv : v ∈ s) : Shown s v := by
  by_cases hsup : Superseded s v
  · exact Or.inr (Or.inr (by simp [InHistory, history, hv, hsup]))
  · have hh : v ∈ heads s v.path := by simp [heads, hv, hsup]
    by_cases hm : IsMain s v
    · exact Or.inl hm
    · exact Or.inr (Or.inl ⟨hh, hm⟩)

/-- Property 8: every version any device saved, once received, is shown under its path (main,
conflict or history) at every later point, whatever else is received. -/
theorem keep_both (st : Idx) (batches : List Idx) (v : Version)
    (hv : v ∈ st ∨ ∃ b ∈ batches, v ∈ b) : Shown (applyAll st batches) v := by
  apply shown_of_mem
  rw [applyAll_eq, Finset.mem_union, mem_foldr_union]
  exact hv

/-- Devices with equal indexes show the same thing. -/
theorem converge_view (st : Idx) (l₁ l₂ : List Idx) (hsame : ∀ b, b ∈ l₁ ↔ b ∈ l₂) (v : Version) :
    (IsMain (applyAll st l₁) v ↔ IsMain (applyAll st l₂) v) ∧
    (IsConflict (applyAll st l₁) v ↔ IsConflict (applyAll st l₂) v) := by
  rw [converge st l₁ l₂ hsame]; exact ⟨Iff.rfl, Iff.rfl⟩

/-! ### Well-formed indexes: exactly one main version per path -/

/-- Version ids are never reused. -/
def IdsUnique (s : Idx) : Prop := ∀ v ∈ s, ∀ w ∈ s, v.id = w.id → v = w

/-- A parent is a version of the same path with a smaller Lamport clock. -/
def ParentsOK (s : Idx) : Prop :=
  ∀ v ∈ s, ∀ w ∈ s, v.id ∈ w.parents → v.clock < w.clock ∧ v.path = w.path

/-- Every device's index is a subset of the set of all versions ever saved; both conditions are
pairwise, so they hold of every device's index if they hold of that set. -/
theorem idsUnique_mono {s t : Idx} (h : s ⊆ t) (ht : IdsUnique t) : IdsUnique s :=
  fun v hv w hw => ht v (h hv) w (h hw)

theorem parentsOK_mono {s t : Idx} (h : s ⊆ t) (ht : ParentsOK t) : ParentsOK s :=
  fun v hv w hw => ht v (h hv) w (h hw)

theorem keyLE_total (v w : Version) : keyLE v w ∨ keyLE w v := by
  unfold keyLE; omega

theorem keyLE_trans {u v w : Version} (h₁ : keyLE u v) (h₂ : keyLE v w) : keyLE u w := by
  unfold keyLE at *; omega

theorem keyLE_antisymm {v w : Version} (h₁ : keyLE v w) (h₂ : keyLE w v) : v.id = w.id := by
  unfold keyLE at *
  have : v.id.device = w.id.device ∧ v.id.seq = w.id.seq := by omega
  cases hv : v.id; cases hw : w.id; simp_all

/-- A path with a version has a head. -/
theorem heads_nonempty (s : Idx) (hok : ParentsOK s) (p : String) (v₀ : Version) (hv₀ : v₀ ∈ s)
    (hp : v₀.path = p) : (heads s p).Nonempty := by
  classical
  let P := s.filter fun v => v.path = p
  have hP : P.Nonempty := ⟨v₀, by simp [P, hv₀, hp]⟩
  obtain ⟨v, hvP, hmax⟩ := P.exists_max_image Version.clock hP
  simp only [P, mem_filter] at hvP
  refine ⟨v, ?_⟩
  simp only [heads, mem_filter, hvP, true_and, Superseded, not_exists, not_and]
  intro w hw hpar
  have ⟨hlt, hpath⟩ := hok v hvP.1 w hw hpar
  have := hmax w (by simp [P, hw, ← hpath, hvP.2])
  omega

theorem keyLE_refl (v : Version) : keyLE v v := by unfold keyLE; omega

/-- A nonempty set of versions has a newest one under `keyLE`. -/
theorem exists_keyMax (t : Idx) (h : t.Nonempty) : ∃ v ∈ t, ∀ w ∈ t, keyLE w v := by
  classical
  induction t using Finset.induction_on with
  | empty => exact absurd h (by simp)
  | insert a t _ ih =>
      by_cases ht : t.Nonempty
      · obtain ⟨v, hv, hmax⟩ := ih ht
        rcases keyLE_total a v with hav | hva
        · refine ⟨v, mem_insert_of_mem hv, fun w hw => ?_⟩
          rcases mem_insert.mp hw with rfl | hw
          · exact hav
          · exact hmax w hw
        · refine ⟨a, mem_insert_self _ _, fun w hw => ?_⟩
          rcases mem_insert.mp hw with rfl | hw
          · exact keyLE_refl _
          · exact keyLE_trans (hmax w hw) hva
      · rw [Finset.not_nonempty_iff_eq_empty] at ht
        subst ht
        exact ⟨a, by simp, fun w hw => by simp at hw; subst hw; exact keyLE_refl _⟩

/-- Every path with a version has a main version. -/
theorem main_exists (s : Idx) (hok : ParentsOK s) (p : String) (v₀ : Version) (hv₀ : v₀ ∈ s)
    (hp : v₀.path = p) : ∃ v, v.path = p ∧ IsMain s v := by
  obtain ⟨v, hv, hmax⟩ := exists_keyMax (heads s p) (heads_nonempty s hok p v₀ hv₀ hp)
  have hvp : v.path = p := by simp only [heads, mem_filter] at hv; exact hv.2.1
  exact ⟨v, hvp, by rw [hvp]; exact hv, by rw [hvp]; exact hmax⟩

/-- And only one. -/
theorem main_unique (s : Idx) (hids : IdsUnique s) (v w : Version) (hv : IsMain s v)
    (hw : IsMain s w) (hp : v.path = w.path) : v = w := by
  have hvh := hv.1; have hwh := hw.1
  have hv2 := hv.2
  rw [hp] at hvh hv2
  have h1 := hv2 w hwh
  have h2 := hw.2 v hvh
  have hvs : v ∈ s := (mem_filter.mp hvh).1
  have hws : w ∈ s := (mem_filter.mp hwh).1
  exact hids v hvs w hws (keyLE_antisymm h2 h1)

/-- A head is shown as the main version or as a conflict, never only in history. -/
theorem head_main_or_conflict (s : Idx) (a : Version) (ha : a ∈ heads s a.path) :
    IsMain s a ∨ IsConflict s a := by
  by_cases h : IsMain s a
  · exact Or.inl h
  · exact Or.inr ⟨ha, h⟩

/-- Two different heads of one path: each is shown as main or as a conflict, and at most one of
them is main. -/
theorem two_heads_shown (s : Idx) (hids : IdsUnique s) (a b : Version)
    (ha : a ∈ heads s a.path) (hb : b ∈ heads s a.path) (hab : a ≠ b) :
    (IsMain s a ∨ IsConflict s a) ∧ (IsMain s b ∨ IsConflict s b) ∧
      ¬ (IsMain s a ∧ IsMain s b) := by
  have hbp : b.path = a.path := (mem_filter.mp hb).2.1
  have hb' : b ∈ heads s b.path := by rw [hbp]; exact hb
  exact ⟨head_main_or_conflict s a ha, head_main_or_conflict s b hb',
    fun ⟨hma, hmb⟩ => hab (main_unique s hids a b hma hmb hbp.symm)⟩

/-- Property 8, the conflict case: devices A and B save the same path without seeing each
other's save. After they sync, both versions are heads: one is the main version and the other
is shown beside it as a conflict (or, if a third device also saved concurrently, both are
conflicts beside its version). Neither is lost and at most one is main. -/
theorem concurrent_saves_both_shown (sA sB : Idx) (hids : IdsUnique (merge sA sB))
    (vA vB : Version) (hA : vA ∈ sA) (hB : vB ∈ sB) (hp : vA.path = vB.path) (hne : vA ≠ vB)
    (hAA : ¬ Superseded sA vA) (hBA : ¬ Superseded sB vA)
    (hAB : ¬ Superseded sA vB) (hBB : ¬ Superseded sB vB) :
    (IsMain (merge sA sB) vA ∨ IsConflict (merge sA sB) vA) ∧
    (IsMain (merge sA sB) vB ∨ IsConflict (merge sA sB) vB) ∧
    ¬ (IsMain (merge sA sB) vA ∧ IsMain (merge sA sB) vB) := by
  have hnot : ∀ v, ¬ Superseded sA v → ¬ Superseded sB v → ¬ Superseded (merge sA sB) v := by
    rintro v h1 h2 ⟨w, hw, hpar⟩
    rcases mem_union.mp hw with hw | hw
    · exact h1 ⟨w, hw, hpar⟩
    · exact h2 ⟨w, hw, hpar⟩
  have ha : vA ∈ heads (merge sA sB) vA.path := by
    simp only [heads, mem_filter]; exact ⟨mem_union_left _ hA, trivial, hnot vA hAA hBA⟩
  have hb : vB ∈ heads (merge sA sB) vA.path := by
    simp only [heads, mem_filter]; exact ⟨mem_union_right _ hB, hp.symm, hnot vB hAB hBB⟩
  exact two_heads_shown _ hids vA vB ha hb hne

/-! ### Saving -/

def maxClock (s : Idx) : ℕ := s.sup Version.clock

/-- A device saves path `p`: the new version's parents are the path's current heads, so saving
over a file shown with conflicts resolves them (they stay in history). -/
noncomputable def mkVersion (s : Idx) (dev seq : ℕ) (p : String) (time : ℕ) (deleted : Bool)
    (chunks : List ℕ) : Version :=
  { id := ⟨dev, seq⟩, path := p, time := time, clock := maxClock s + 1,
    parents := (heads s p).toList.map Version.id, deleted := deleted, chunks := chunks }

noncomputable def save (s : Idx) (dev seq : ℕ) (p : String) (time : ℕ) (deleted : Bool) (chunks : List ℕ) :
    Idx :=
  insert (mkVersion s dev seq p time deleted chunks) s

/-- The new id is fresh: no version in the index has it or lists it as a parent. -/
def Fresh (s : Idx) (id : VersionId) : Prop := ∀ w ∈ s, w.id ≠ id ∧ id ∉ w.parents

theorem mem_parents_mkVersion (s : Idx) (dev seq : ℕ) (p : String) (time : ℕ) (deleted : Bool)
    (chunks : List ℕ) (w : Version) (hw : w ∈ heads s p) :
    w.id ∈ (mkVersion s dev seq p time deleted chunks).parents := by
  simp only [mkVersion, List.mem_map, Finset.mem_toList]
  exact ⟨w, hw, rfl⟩

/-- After a save, the saved version is the only head of its path, hence the main version. -/
theorem save_heads (s : Idx) (dev seq : ℕ) (p : String) (time : ℕ) (deleted : Bool)
    (chunks : List ℕ) (hfresh : Fresh s ⟨dev, seq⟩) :
    heads (save s dev seq p time deleted chunks) p = {mkVersion s dev seq p time deleted chunks} := by
  ext w
  rw [Finset.mem_singleton, heads, Finset.mem_filter, save, Finset.mem_insert]
  simp only [Superseded, Finset.mem_insert]
  constructor
  · rintro ⟨rfl | hw, hp, hns⟩
    · rfl
    · exfalso
      by_cases hhead : w ∈ heads s p
      · exact hns ⟨_, Or.inl rfl, mem_parents_mkVersion s dev seq p time deleted chunks w hhead⟩
      · rw [heads, Finset.mem_filter] at hhead
        simp only [Superseded, not_and, not_not] at hhead
        obtain ⟨u, hu, hpar⟩ := hhead hw hp
        exact hns ⟨u, Or.inr hu, hpar⟩
  · rintro rfl
    refine ⟨Or.inl rfl, rfl, ?_⟩
    rintro ⟨u, hu, hpar⟩
    rcases hu with rfl | hu
    · simp only [mkVersion, List.mem_map, Finset.mem_toList] at hpar
      obtain ⟨x, hx, hxid⟩ := hpar
      exact (hfresh x (Finset.mem_filter.mp hx).1).1 hxid
    · exact (hfresh u hu).2 hpar

theorem save_is_main (s : Idx) (dev seq : ℕ) (p : String) (time : ℕ) (deleted : Bool)
    (chunks : List ℕ) (hfresh : Fresh s ⟨dev, seq⟩) :
    IsMain (save s dev seq p time deleted chunks) (mkVersion s dev seq p time deleted chunks) := by
  have h := save_heads s dev seq p time deleted chunks hfresh
  have hp : (mkVersion s dev seq p time deleted chunks).path = p := rfl
  refine ⟨by rw [hp, h]; exact mem_singleton_self _, fun w hw => ?_⟩
  rw [hp, h, mem_singleton] at hw
  subst hw; exact keyLE_refl _

/-- Saving keeps every version that was there. -/
theorem save_keeps (s : Idx) (dev seq : ℕ) (p : String) (time : ℕ) (deleted : Bool)
    (chunks : List ℕ) : s ⊆ save s dev seq p time deleted chunks :=
  Finset.subset_insert _ _

/-- Saving keeps parents of the same path with a smaller Lamport clock. -/
theorem save_parentsOK (s : Idx) (dev seq : ℕ) (p : String) (time : ℕ) (deleted : Bool)
    (chunks : List ℕ) (hok : ParentsOK s) (hids : IdsUnique s) (hfresh : Fresh s ⟨dev, seq⟩) :
    ParentsOK (save s dev seq p time deleted chunks) := by
  intro a ha b hb hpar
  rcases mem_insert.mp ha with rfl | ha <;> rcases mem_insert.mp hb with rfl | hb
  · exfalso
    simp only [mkVersion, List.mem_map, Finset.mem_toList] at hpar
    obtain ⟨x, hx, hxid⟩ := hpar
    exact (hfresh x (Finset.mem_filter.mp hx).1).1 hxid
  · exact absurd hpar (hfresh b hb).2
  · simp only [mkVersion, List.mem_map, Finset.mem_toList] at hpar
    obtain ⟨x, hx, hxid⟩ := hpar
    have hxs := Finset.mem_filter.mp hx
    have hxa : x = a := hids x hxs.1 a ha hxid
    subst hxa
    refine ⟨?_, hxs.2.1⟩
    simp only [mkVersion]
    have : x.clock ≤ maxClock s := Finset.le_sup (f := Version.clock) hxs.1
    omega
  · exact hok a ha b hb hpar

/-! ### Deleting for good

A deliberate, confirmed delete cannot be "remove the version from my index": the next merge
with a device that still has it brings it back (`local_removal_resurrected`). It is a second
grow-only set, of purged version ids, merged by union like the first; a device shows only
versions not purged. The pair is still a join-semilattice, devices still converge, and every
version not deliberately purged is still shown.
-/

/-- Removing a version from one device's index is undone by the next merge with a device that
still has it. -/
theorem local_removal_resurrected (s : Idx) (v : Version) (hv : v ∈ s) :
    v ∈ merge (s.erase v) s := mem_union_right _ hv

structure Idx2 where
  versions : Idx
  purged : Finset VersionId

def merge2 (a b : Idx2) : Idx2 := ⟨a.versions ∪ b.versions, a.purged ∪ b.purged⟩

theorem merge2_comm (a b : Idx2) : merge2 a b = merge2 b a := by
  simp [merge2, Finset.union_comm]

theorem merge2_assoc (a b c : Idx2) : merge2 (merge2 a b) c = merge2 a (merge2 b c) := by
  simp [merge2, Finset.union_assoc]

theorem merge2_idem (a : Idx2) : merge2 a a = a := by
  simp [merge2]

/-- What a device shows: the versions not purged. -/
def visible (a : Idx2) : Idx := a.versions.filter fun v => v.id ∉ a.purged

def applyAll2 (st : Idx2) (batches : List Idx2) : Idx2 := batches.foldl merge2 st

theorem applyAll2_mem (st : Idx2) (batches : List Idx2) :
    (∀ v, v ∈ (applyAll2 st batches).versions ↔ v ∈ st.versions ∨ ∃ b ∈ batches, v ∈ b.versions) ∧
    (∀ i, i ∈ (applyAll2 st batches).purged ↔ i ∈ st.purged ∨ ∃ b ∈ batches, i ∈ b.purged) := by
  induction batches generalizing st with
  | nil => simp [applyAll2]
  | cons b bs ih =>
      simp only [applyAll2, List.foldl_cons] at ih ⊢
      obtain ⟨h1, h2⟩ := ih (merge2 st b)
      refine ⟨fun v => ?_, fun i => ?_⟩
      · rw [h1]; simp only [merge2, mem_union, List.mem_cons, exists_eq_or_imp]; tauto
      · rw [h2]; simp only [merge2, mem_union, List.mem_cons, exists_eq_or_imp]; tauto

/-- Devices that received the same batches, in any order and with repeats, agree. -/
theorem converge2 (st : Idx2) (l₁ l₂ : List Idx2) (hsame : ∀ b, b ∈ l₁ ↔ b ∈ l₂) :
    applyAll2 st l₁ = applyAll2 st l₂ := by
  obtain ⟨a1, a2⟩ := applyAll2_mem st l₁
  obtain ⟨b1, b2⟩ := applyAll2_mem st l₂
  cases h₁ : applyAll2 st l₁ with
  | mk v₁ p₁ =>
  cases h₂ : applyAll2 st l₂ with
  | mk v₂ p₂ =>
    rw [h₁] at a1 a2; rw [h₂] at b1 b2
    simp only [Idx2.mk.injEq]
    constructor
    · ext v; rw [a1, b1]; simp only [hsame]
    · ext i; rw [a2, b2]; simp only [hsame]

/-- Every version received and not deliberately purged is visible, so shown as main, conflict
or history in the view of the visible set. -/
theorem keep_both_unless_purged (st : Idx2) (batches : List Idx2) (v : Version)
    (hv : v ∈ st.versions ∨ ∃ b ∈ batches, v ∈ b.versions)
    (hp : v.id ∉ st.purged ∧ ∀ b ∈ batches, v.id ∉ b.purged) :
    v ∈ visible (applyAll2 st batches) ∧ Shown (visible (applyAll2 st batches)) v := by
  obtain ⟨h1, h2⟩ := applyAll2_mem st batches
  have hmem : v ∈ visible (applyAll2 st batches) := by
    simp only [visible, mem_filter]
    refine ⟨(h1 v).mpr hv, fun hpur => ?_⟩
    rcases (h2 v.id).mp hpur with h | ⟨b, hb, h⟩
    · exact hp.1 h
    · exact hp.2 b hb h
  exact ⟨hmem, shown_of_mem _ v hmem⟩

/-- A tombstoned (purged) version never reappears: once its id is in a device's purged set, no
merge, in any order, with any device, makes it visible again. -/
theorem tombstone_never_reappears (st : Idx2) (batches : List Idx2) (v : Version)
    (h : v.id ∈ st.purged ∨ ∃ b ∈ batches, v.id ∈ b.purged) :
    v ∉ visible (applyAll2 st batches) := by
  intro hv
  simp only [visible, mem_filter] at hv
  exact hv.2 (((applyAll2_mem st batches).2 v.id).mpr h)

/-- Purged sets only grow under merge. -/
theorem purged_mono (a b : Idx2) : a.purged ⊆ (merge2 a b).purged := subset_union_left

end Storage.Index
