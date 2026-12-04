import Storage.Basic

/-!
Property 5: cleanup never removes what is still used, an upload in flight included.

Model: chunks are stored once (dedup). Versions kept in the index (current files and history)
reference chunks. An upload pins each chunk it will reference *before* it checks whether the
chunk is already stored (dedup) or writes it; it commits a version referencing only chunks it
pinned and saw stored; commit or abort drops its pins.

Cleanup is mark-and-sweep. Start: the mark set is every chunk referenced by a kept version or
pinned. While cleanup runs, every new pin also marks its chunk (a write barrier). Sweep deletes
stored chunks that are not marked, one at a time. Every step of every upload, every version
forgotten (thinning, deliberate delete) and every cleanup step interleave arbitrarily.

* `sweep_safe`: in every reachable state, a chunk swept is neither referenced by a kept version
  nor pinned by an in-flight upload.
* `kept_refs_stored`: every chunk referenced by a kept version is stored.
* `naive_gc_loses_chunk`: without the write barrier, a concrete interleaving commits a version
  whose chunk was swept: the race the barrier closes.
-/

namespace Storage.GC

abbrev ChunkId := ℕ
abbrev UploadId := ℕ
abbrev VersionId := ℕ

structure Version where
  id : VersionId
  refs : List ChunkId
deriving DecidableEq

structure State where
  stored : Finset ChunkId
  kept : List Version
  /-- `(u, c)`: in-flight upload `u` has pinned chunk `c`. -/
  pins : Finset (UploadId × ChunkId)
  /-- `(u, c)`: upload `u` has seen `c` stored (it wrote it, or found it there). -/
  seen : Finset (UploadId × ChunkId)
  gcRunning : Bool
  marked : Finset ChunkId

def init : State :=
  { stored := ∅, kept := [], pins := ∅, seen := ∅, gcRunning := false, marked := ∅ }

/-- `c` is referenced by a kept version. -/
def Referenced (s : State) (c : ChunkId) : Prop := ∃ v ∈ s.kept, c ∈ v.refs

/-- `c` is pinned by some in-flight upload. -/
def Pinned (s : State) (c : ChunkId) : Prop := ∃ u, (u, c) ∈ s.pins

/-- The roots cleanup must keep: chunks of kept versions and pinned chunks. -/
def roots (s : State) : Finset ChunkId :=
  (s.kept.flatMap Version.refs).toFinset ∪ s.pins.image Prod.snd

def dropUpload (u : UploadId) (p : Finset (UploadId × ChunkId)) : Finset (UploadId × ChunkId) :=
  p.filter (fun x => x.1 ≠ u)

inductive Step : State → State → Prop
  /-- Pin before the dedup check; while cleanup runs the pin also marks (write barrier). -/
  | pin (s : State) (u : UploadId) (c : ChunkId) :
      Step s { s with pins := insert (u, c) s.pins,
                      marked := if s.gcRunning then insert c s.marked else s.marked }
  /-- Dedup: a pinned chunk found already stored. -/
  | dedup (s : State) (u : UploadId) (c : ChunkId) :
      (u, c) ∈ s.pins → c ∈ s.stored → Step s { s with seen := insert (u, c) s.seen }
  /-- Write a pinned chunk. -/
  | write (s : State) (u : UploadId) (c : ChunkId) :
      (u, c) ∈ s.pins →
      Step s { s with stored := insert c s.stored, seen := insert (u, c) s.seen }
  /-- Commit a version whose chunks the upload pinned and saw stored. -/
  | commit (s : State) (u : UploadId) (v : Version) :
      (∀ c ∈ v.refs, (u, c) ∈ s.seen) →
      Step s { s with kept := v :: s.kept, pins := dropUpload u s.pins,
                      seen := dropUpload u s.seen }
  | abort (s : State) (u : UploadId) :
      Step s { s with pins := dropUpload u s.pins, seen := dropUpload u s.seen }
  /-- Forget a version (history thinning, or a confirmed delete). -/
  | forget (s : State) (v : Version) :
      Step s { s with kept := s.kept.erase v }
  | gcStart (s : State) :
      s.gcRunning = false → Step s { s with gcRunning := true, marked := roots s }
  | sweep (s : State) (c : ChunkId) :
      s.gcRunning = true → c ∈ s.stored → c ∉ s.marked →
      Step s { s with stored := s.stored.erase c }
  | gcEnd (s : State) :
      Step s { s with gcRunning := false, marked := ∅ }

inductive Reachable : State → Prop
  | init : Reachable init
  | step {s s' : State} : Reachable s → Step s s' → Reachable s'

/-- The invariant. -/
structure Inv (s : State) : Prop where
  keptStored : ∀ v ∈ s.kept, ∀ c ∈ v.refs, c ∈ s.stored
  seenStored : ∀ x ∈ s.seen, x.2 ∈ s.stored
  seenPinned : ∀ x ∈ s.seen, x ∈ s.pins
  keptMarked : s.gcRunning = true → ∀ v ∈ s.kept, ∀ c ∈ v.refs, c ∈ s.marked
  pinsMarked : s.gcRunning = true → ∀ x ∈ s.pins, x.2 ∈ s.marked

theorem inv_init : Inv init := by
  constructor <;> simp [init]

theorem mem_dropUpload {u : UploadId} {p : Finset (UploadId × ChunkId)} {x : UploadId × ChunkId} :
    x ∈ dropUpload u p ↔ x ∈ p ∧ x.1 ≠ u := by
  simp [dropUpload]

theorem roots_spec (s : State) (c : ChunkId) : c ∈ roots s ↔ Referenced s c ∨ Pinned s c := by
  simp only [roots, Finset.mem_union, List.mem_toFinset, List.mem_flatMap, Finset.mem_image,
    Referenced, Pinned]
  constructor
  · rintro (⟨v, hv, hc⟩ | ⟨⟨u, c'⟩, hx, rfl⟩)
    · exact Or.inl ⟨v, hv, hc⟩
    · exact Or.inr ⟨u, hx⟩
  · rintro (⟨v, hv, hc⟩ | ⟨u, hx⟩)
    · exact Or.inl ⟨v, hv, hc⟩
    · exact Or.inr ⟨(u, c), hx, rfl⟩

theorem step_inv {s s' : State} (h : Step s s') (hi : Inv s) : Inv s' := by
  cases h with
  | pin u c =>
      refine ⟨hi.keptStored, hi.seenStored, fun x hx => Finset.mem_insert_of_mem (hi.seenPinned x hx),
        fun hr v hv c' hc' => ?_, fun hr x hx => ?_⟩
      · simp only at hr ⊢; simp only [hr, ↓reduceIte]
        exact Finset.mem_insert_of_mem (hi.keptMarked hr v hv c' hc')
      · simp only at hr hx ⊢; simp only [hr, ↓reduceIte]
        rcases Finset.mem_insert.mp hx with rfl | hx
        · exact Finset.mem_insert_self _ _
        · exact Finset.mem_insert_of_mem (hi.pinsMarked hr x hx)
  | dedup u c hp hs =>
      refine ⟨hi.keptStored, fun x hx => ?_, fun x hx => ?_, hi.keptMarked, hi.pinsMarked⟩
      · rcases Finset.mem_insert.mp hx with rfl | hx
        · exact hs
        · exact hi.seenStored x hx
      · rcases Finset.mem_insert.mp hx with rfl | hx
        · exact hp
        · exact hi.seenPinned x hx
  | write u c hp =>
      refine ⟨fun v hv c' hc' => Finset.mem_insert_of_mem (hi.keptStored v hv c' hc'),
        fun x hx => ?_, fun x hx => ?_, hi.keptMarked, hi.pinsMarked⟩
      · rcases Finset.mem_insert.mp hx with rfl | hx
        · exact Finset.mem_insert_self _ _
        · exact Finset.mem_insert_of_mem (hi.seenStored x hx)
      · rcases Finset.mem_insert.mp hx with rfl | hx
        · exact hp
        · exact hi.seenPinned x hx
  | commit u v hseen =>
      refine ⟨fun w hw c hc => ?_, fun x hx => ?_, fun x hx => ?_, fun hr w hw c hc => ?_,
        fun hr x hx => ?_⟩
      · rcases List.mem_cons.mp hw with rfl | hw
        · exact hi.seenStored _ (hseen c hc)
        · exact hi.keptStored w hw c hc
      · exact hi.seenStored x (mem_dropUpload.mp hx).1
      · exact mem_dropUpload.mpr ⟨hi.seenPinned x (mem_dropUpload.mp hx).1, (mem_dropUpload.mp hx).2⟩
      · rcases List.mem_cons.mp hw with rfl | hw
        · exact hi.pinsMarked hr _ (hi.seenPinned _ (hseen c hc))
        · exact hi.keptMarked hr w hw c hc
      · exact hi.pinsMarked hr x (mem_dropUpload.mp hx).1
  | abort u =>
      refine ⟨hi.keptStored, fun x hx => hi.seenStored x (mem_dropUpload.mp hx).1,
        fun x hx => ?_, hi.keptMarked, fun hr x hx => hi.pinsMarked hr x (mem_dropUpload.mp hx).1⟩
      exact mem_dropUpload.mpr ⟨hi.seenPinned x (mem_dropUpload.mp hx).1, (mem_dropUpload.mp hx).2⟩
  | forget v =>
      refine ⟨fun w hw => hi.keptStored w (List.mem_of_mem_erase hw), hi.seenStored, hi.seenPinned,
        fun hr w hw => hi.keptMarked hr w (List.mem_of_mem_erase hw), hi.pinsMarked⟩
  | gcStart hr =>
      refine ⟨hi.keptStored, hi.seenStored, hi.seenPinned, fun _ v hv c hc => ?_,
        fun _ x hx => ?_⟩
      · exact (roots_spec _ c).mpr (Or.inl ⟨v, hv, hc⟩)
      · exact (roots_spec _ x.2).mpr (Or.inr ⟨x.1, hx⟩)
  | sweep c hr hs hm =>
      refine ⟨fun v hv c' hc' => ?_, fun x hx => ?_, hi.seenPinned, hi.keptMarked,
        hi.pinsMarked⟩
      · refine Finset.mem_erase.mpr ⟨fun h => hm ?_, hi.keptStored v hv c' hc'⟩
        rw [← h]; exact hi.keptMarked hr v hv c' hc'
      · refine Finset.mem_erase.mpr ⟨fun h => hm ?_, hi.seenStored x hx⟩
        rw [← h]; exact hi.pinsMarked hr x (hi.seenPinned x hx)
  | gcEnd =>
      exact ⟨hi.keptStored, hi.seenStored, hi.seenPinned, fun h => by simp at h,
        fun h => by simp at h⟩

theorem reachable_inv {s : State} (h : Reachable s) : Inv s := by
  induction h with
  | init => exact inv_init
  | step _ hs ih => exact step_inv hs ih

/-- Property 5: in any interleaving of uploads, forgets and cleanup, a chunk swept is neither
referenced by a kept version nor pinned by an upload in flight. -/
theorem sweep_safe {s : State} (hr : Reachable s) (c : ChunkId) (hrun : s.gcRunning = true)
    (hm : c ∉ s.marked) : ¬ Referenced s c ∧ ¬ Pinned s c := by
  have hi := reachable_inv hr
  refine ⟨fun ⟨v, hv, hc⟩ => hm (hi.keptMarked hrun v hv c hc),
    fun ⟨u, hu⟩ => hm (hi.pinsMarked hrun (u, c) hu)⟩

/-- The same, stated on the sweep step itself. -/
theorem sweep_step_safe {s : State} (hr : Reachable s) (c : ChunkId) (hrun : s.gcRunning = true)
    (hst : c ∈ s.stored) (hm : c ∉ s.marked) :
    ¬ Referenced s c ∧ ¬ Pinned s c ∧ Reachable { s with stored := s.stored.erase c } :=
  ⟨(sweep_safe hr c hrun hm).1, (sweep_safe hr c hrun hm).2,
    Reachable.step hr (Step.sweep s c hrun hst hm)⟩

/-- Every chunk of every kept version is stored, at every point of every interleaving. -/
theorem kept_refs_stored {s : State} (hr : Reachable s) :
    ∀ v ∈ s.kept, ∀ c ∈ v.refs, c ∈ s.stored :=
  (reachable_inv hr).keptStored

/-- A chunk an in-flight upload pinned and saw stored stays stored until the upload ends. -/
theorem pinned_seen_stored {s : State} (hr : Reachable s) :
    ∀ x ∈ s.seen, x.2 ∈ s.stored :=
  (reachable_inv hr).seenStored

/-! ### The race the write barrier closes -/

/-- The same system, plus a pin that does not mark while cleanup runs (no write barrier). -/
inductive NaiveStep : State → State → Prop
  | step {s s' : State} : Step s s' → NaiveStep s s'
  | pinNoBarrier (s : State) (u : UploadId) (c : ChunkId) :
      NaiveStep s { s with pins := insert (u, c) s.pins }

inductive NaiveReachable : State → State → Prop
  | refl (s : State) : NaiveReachable s s
  | step {s s' s'' : State} : NaiveReachable s s' → NaiveStep s' s'' → NaiveReachable s s''

/-- Chunk 7, left over (stored, referenced by nothing). -/
def leftover : State :=
  { stored := {7}, kept := [], pins := ∅, seen := ∅, gcRunning := false, marked := ∅ }

/-- Without the barrier: cleanup starts (chunk 7 is not a root), an upload pins chunk 7, finds
it stored (dedup), cleanup sweeps it, the upload commits a version referencing it. A kept
version now references a chunk that is gone. -/
theorem naive_gc_loses_chunk :
    ∃ s, NaiveReachable leftover s ∧ ∃ v ∈ s.kept, ∃ c ∈ v.refs, c ∉ s.stored := by
  let a : State := { leftover with gcRunning := true, marked := roots leftover }
  let b : State := { a with pins := insert (5, 7) a.pins }
  let c : State := { b with seen := insert (5, 7) b.seen }
  let d : State := { c with stored := c.stored.erase 7 }
  let v : Version := ⟨1, [7]⟩
  let e : State := { d with kept := v :: d.kept, pins := dropUpload 5 d.pins,
                              seen := dropUpload 5 d.seen }
  have hroots : roots leftover = ∅ := by simp [roots, leftover]
  refine ⟨e, ?_, v, by simp [e], 7, by simp [v], by simp [e, d]⟩
  have r1 : NaiveReachable leftover a := .step (.refl _) (.step (Step.gcStart leftover rfl))
  have r2 : NaiveReachable leftover b := .step r1 (.pinNoBarrier a 5 7)
  have r3 : NaiveReachable leftover c :=
    .step r2 (.step (Step.dedup b 5 7 (by simp [b]) (by simp [b, a, leftover])))
  have r4 : NaiveReachable leftover d :=
    .step r3 (.step (Step.sweep c 7 rfl (by simp [c, b, a, leftover]) (by simp [c, b, a, hroots])))
  exact .step r4 (.step (Step.commit d 5 v (by simp [d, c, v])))

end Storage.GC
