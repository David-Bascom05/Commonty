import Storage.Basic

/-!
Property 5, extended to device backups (docs/design/device-backups.md, Retention and
deleting; core/storage/store/src/backup.rs).

Model: as `Storage.GC`, plus committed backups, each with its chunk list and, once deleted,
the time of the deletion. A backup stays in `backups` while it is listed and while it waits in
"Recently deleted"; it leaves only by expiring, `window` after its deletion. Uploads pin into a
session kept on the device's disk, so a crash keeps the pins and loses only what the upload had
in memory (`seen`): a resumed upload must find each chunk stored again before it commits it.
`held` is a ghost: what the upload has seen stored since it began, crashes included.

Cleanup is mark-and-sweep with the write barrier. Its roots are the chunks of kept versions,
every chunk of every backup in `backups` (deleted ones within the window included), and every
pinned chunk. Every step of every upload, crash, deletion, undeletion, expiry, forget, clock
tick and cleanup step interleave arbitrarily.

`now` is true time. The code never compares a clock with a deletion's time: what `expire`
asks for, `window` gone by, is what the rule on the code proves of true time from the
device's own looks (`waiting.over_thirty_days`, proofs/code). `roots` is `gc::live_set` of
what versions and backups name and of what is pinned (`gc.live_set_union`).

* `sweep_safe`: a chunk swept is named by no kept version, no backup (listed or recently
  deleted) and no upload in flight, crashed ones included.
* `backups_stored`: every chunk of every backup in `backups` is stored, always.
* `recently_deleted_restorable`: a backup deleted less than `window` ago has every chunk stored
  and can be brought back.
* `crashed_upload_resumes`: every chunk an upload saw stored stays stored and pinned until the
  upload commits or is given up, whatever crashed in between; so the resumed upload finds it.
-/

namespace Storage.BackupGC

abbrev ChunkId := ℕ
abbrev UploadId := ℕ
abbrev VersionId := ℕ
abbrev BackupId := ℕ

structure Version where
  id : VersionId
  refs : List ChunkId
deriving DecidableEq

structure Backup where
  id : BackupId
  chunks : List ChunkId
  deletedAt : Option ℕ
deriving DecidableEq

/-- How long a deleted backup waits in "Recently deleted": 30 days. -/
def window : ℕ := 30 * 86400

structure State where
  now : ℕ
  stored : Finset ChunkId
  kept : List Version
  backups : List Backup
  /-- `(u, c)`: upload session `u` has pinned chunk `c` (on disk: survives a crash). -/
  pins : Finset (UploadId × ChunkId)
  /-- `(u, c)`: upload `u` has seen `c` stored since it last started (in memory). -/
  seen : Finset (UploadId × ChunkId)
  /-- Ghost: `u` has seen `c` stored at some point since it began. -/
  held : Finset (UploadId × ChunkId)
  gcRunning : Bool
  marked : Finset ChunkId

def init : State :=
  { now := 0, stored := ∅, kept := [], backups := [], pins := ∅, seen := ∅, held := ∅,
    gcRunning := false, marked := ∅ }

def Referenced (s : State) (c : ChunkId) : Prop := ∃ v ∈ s.kept, c ∈ v.refs

/-- `c` is in the chunk list of a backup that is listed or recently deleted. -/
def InBackup (s : State) (c : ChunkId) : Prop := ∃ b ∈ s.backups, c ∈ b.chunks

def Pinned (s : State) (c : ChunkId) : Prop := ∃ u, (u, c) ∈ s.pins

def roots (s : State) : Finset ChunkId :=
  (s.kept.flatMap Version.refs).toFinset ∪ (s.backups.flatMap Backup.chunks).toFinset ∪
    s.pins.image Prod.snd

def dropUpload (u : UploadId) (p : Finset (UploadId × ChunkId)) : Finset (UploadId × ChunkId) :=
  p.filter (fun x => x.1 ≠ u)

inductive Step : State → State → Prop
  | tick (s : State) (d : ℕ) : Step s { s with now := s.now + d }
  /-- Pin before the dedup check, into the session on disk; the write barrier marks it. -/
  | pin (s : State) (u : UploadId) (c : ChunkId) :
      Step s { s with pins := insert (u, c) s.pins,
                      marked := if s.gcRunning then insert c s.marked else s.marked }
  | dedup (s : State) (u : UploadId) (c : ChunkId) :
      (u, c) ∈ s.pins → c ∈ s.stored →
      Step s { s with seen := insert (u, c) s.seen, held := insert (u, c) s.held }
  | write (s : State) (u : UploadId) (c : ChunkId) :
      (u, c) ∈ s.pins →
      Step s { s with stored := insert c s.stored, seen := insert (u, c) s.seen,
                      held := insert (u, c) s.held }
  /-- The device crashes: the upload's memory goes, its pins on disk stay. -/
  | crash (s : State) (u : UploadId) :
      Step s { s with seen := dropUpload u s.seen }
  | commitFile (s : State) (u : UploadId) (v : Version) :
      (∀ c ∈ v.refs, (u, c) ∈ s.seen) →
      Step s { s with kept := v :: s.kept, pins := dropUpload u s.pins,
                      seen := dropUpload u s.seen, held := dropUpload u s.held }
  /-- A backup is committed only once every chunk its list names was seen stored. -/
  | commitBackup (s : State) (u : UploadId) (b : Backup) :
      b.deletedAt = none → (∀ c ∈ b.chunks, (u, c) ∈ s.seen) →
      Step s { s with backups := b :: s.backups, pins := dropUpload u s.pins,
                      seen := dropUpload u s.seen, held := dropUpload u s.held }
  /-- An upload given up, or lapsed. -/
  | abort (s : State) (u : UploadId) :
      Step s { s with pins := dropUpload u s.pins, seen := dropUpload u s.seen,
                      held := dropUpload u s.held }
  | forget (s : State) (v : Version) :
      Step s { s with kept := s.kept.erase v }
  | delete (s : State) (b : Backup) :
      b ∈ s.backups → b.deletedAt = none →
      Step s { s with backups := { b with deletedAt := some s.now } :: s.backups.erase b }
  | undelete (s : State) (b : Backup) (t : ℕ) :
      b ∈ s.backups → b.deletedAt = some t → s.now < t + window →
      Step s { s with backups := { b with deletedAt := none } :: s.backups.erase b }
  | expire (s : State) (b : Backup) (t : ℕ) :
      b ∈ s.backups → b.deletedAt = some t → t + window ≤ s.now →
      Step s { s with backups := s.backups.erase b }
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

structure Inv (s : State) : Prop where
  keptStored : ∀ v ∈ s.kept, ∀ c ∈ v.refs, c ∈ s.stored
  backupsStored : ∀ b ∈ s.backups, ∀ c ∈ b.chunks, c ∈ s.stored
  heldStored : ∀ x ∈ s.held, x.2 ∈ s.stored
  heldPinned : ∀ x ∈ s.held, x ∈ s.pins
  seenHeld : ∀ x ∈ s.seen, x ∈ s.held
  keptMarked : s.gcRunning = true → ∀ v ∈ s.kept, ∀ c ∈ v.refs, c ∈ s.marked
  backupsMarked : s.gcRunning = true → ∀ b ∈ s.backups, ∀ c ∈ b.chunks, c ∈ s.marked
  pinsMarked : s.gcRunning = true → ∀ x ∈ s.pins, x.2 ∈ s.marked

theorem inv_init : Inv init := by
  constructor <;> simp [init]

theorem mem_dropUpload {u : UploadId} {p : Finset (UploadId × ChunkId)} {x : UploadId × ChunkId} :
    x ∈ dropUpload u p ↔ x ∈ p ∧ x.1 ≠ u := by
  simp [dropUpload]

theorem roots_spec (s : State) (c : ChunkId) :
    c ∈ roots s ↔ Referenced s c ∨ InBackup s c ∨ Pinned s c := by
  simp only [roots, Finset.mem_union, List.mem_toFinset, List.mem_flatMap, Finset.mem_image,
    Referenced, InBackup, Pinned]
  constructor
  · rintro ((⟨v, hv, hc⟩ | ⟨b, hb, hc⟩) | ⟨⟨u, c'⟩, hx, rfl⟩)
    · exact Or.inl ⟨v, hv, hc⟩
    · exact Or.inr (Or.inl ⟨b, hb, hc⟩)
    · exact Or.inr (Or.inr ⟨u, hx⟩)
  · rintro (⟨v, hv, hc⟩ | ⟨b, hb, hc⟩ | ⟨u, hx⟩)
    · exact Or.inl (Or.inl ⟨v, hv, hc⟩)
    · exact Or.inl (Or.inr ⟨b, hb, hc⟩)
    · exact Or.inr ⟨(u, c), hx, rfl⟩

/-- Deleting or undeleting relabels one backup: every chunk list after is one from before. -/
theorem mem_relabel {bs : List Backup} {b x : Backup} (o : Option ℕ) (hb : b ∈ bs)
    (hx : x ∈ { b with deletedAt := o } :: bs.erase b) : ∃ y ∈ bs, x.chunks = y.chunks := by
  rcases List.mem_cons.mp hx with rfl | hx
  · exact ⟨b, hb, rfl⟩
  · exact ⟨x, List.mem_of_mem_erase hx, rfl⟩

theorem step_inv {s s' : State} (h : Step s s') (hi : Inv s) : Inv s' := by
  cases h with
  | tick d =>
      exact ⟨hi.keptStored, hi.backupsStored, hi.heldStored, hi.heldPinned, hi.seenHeld,
        hi.keptMarked, hi.backupsMarked, hi.pinsMarked⟩
  | pin u c =>
      refine ⟨hi.keptStored, hi.backupsStored, hi.heldStored,
        fun x hx => Finset.mem_insert_of_mem (hi.heldPinned x hx), hi.seenHeld,
        fun hr v hv c' hc' => ?_, fun hr b hb c' hc' => ?_, fun hr x hx => ?_⟩
      · simp only at hr ⊢; simp only [hr, ↓reduceIte]
        exact Finset.mem_insert_of_mem (hi.keptMarked hr v hv c' hc')
      · simp only at hr ⊢; simp only [hr, ↓reduceIte]
        exact Finset.mem_insert_of_mem (hi.backupsMarked hr b hb c' hc')
      · simp only at hr hx ⊢; simp only [hr, ↓reduceIte]
        rcases Finset.mem_insert.mp hx with rfl | hx
        · exact Finset.mem_insert_self _ _
        · exact Finset.mem_insert_of_mem (hi.pinsMarked hr x hx)
  | dedup u c hp hs =>
      refine ⟨hi.keptStored, hi.backupsStored, fun x hx => ?_, fun x hx => ?_, fun x hx => ?_,
        hi.keptMarked, hi.backupsMarked, hi.pinsMarked⟩
      · rcases Finset.mem_insert.mp hx with rfl | hx
        · exact hs
        · exact hi.heldStored x hx
      · rcases Finset.mem_insert.mp hx with rfl | hx
        · exact hp
        · exact hi.heldPinned x hx
      · rcases Finset.mem_insert.mp hx with rfl | hx
        · exact Finset.mem_insert_self _ _
        · exact Finset.mem_insert_of_mem (hi.seenHeld x hx)
  | write u c hp =>
      refine ⟨fun v hv c' hc' => Finset.mem_insert_of_mem (hi.keptStored v hv c' hc'),
        fun b hb c' hc' => Finset.mem_insert_of_mem (hi.backupsStored b hb c' hc'),
        fun x hx => ?_, fun x hx => ?_, fun x hx => ?_,
        hi.keptMarked, hi.backupsMarked, hi.pinsMarked⟩
      · rcases Finset.mem_insert.mp hx with rfl | hx
        · exact Finset.mem_insert_self _ _
        · exact Finset.mem_insert_of_mem (hi.heldStored x hx)
      · rcases Finset.mem_insert.mp hx with rfl | hx
        · exact hp
        · exact hi.heldPinned x hx
      · rcases Finset.mem_insert.mp hx with rfl | hx
        · exact Finset.mem_insert_self _ _
        · exact Finset.mem_insert_of_mem (hi.seenHeld x hx)
  | crash u =>
      exact ⟨hi.keptStored, hi.backupsStored, hi.heldStored, hi.heldPinned,
        fun x hx => hi.seenHeld x (mem_dropUpload.mp hx).1,
        hi.keptMarked, hi.backupsMarked, hi.pinsMarked⟩
  | commitFile u v hseen =>
      refine ⟨fun w hw c hc => ?_, hi.backupsStored,
        fun x hx => hi.heldStored x (mem_dropUpload.mp hx).1,
        fun x hx => mem_dropUpload.mpr ⟨hi.heldPinned x (mem_dropUpload.mp hx).1,
          (mem_dropUpload.mp hx).2⟩,
        fun x hx => mem_dropUpload.mpr ⟨hi.seenHeld x (mem_dropUpload.mp hx).1,
          (mem_dropUpload.mp hx).2⟩,
        fun hr w hw c hc => ?_, hi.backupsMarked,
        fun hr x hx => hi.pinsMarked hr x (mem_dropUpload.mp hx).1⟩
      · rcases List.mem_cons.mp hw with rfl | hw
        · exact hi.heldStored _ (hi.seenHeld _ (hseen c hc))
        · exact hi.keptStored w hw c hc
      · rcases List.mem_cons.mp hw with rfl | hw
        · exact hi.pinsMarked hr _ (hi.heldPinned _ (hi.seenHeld _ (hseen c hc)))
        · exact hi.keptMarked hr w hw c hc
  | commitBackup u b _ hseen =>
      refine ⟨hi.keptStored, fun w hw c hc => ?_,
        fun x hx => hi.heldStored x (mem_dropUpload.mp hx).1,
        fun x hx => mem_dropUpload.mpr ⟨hi.heldPinned x (mem_dropUpload.mp hx).1,
          (mem_dropUpload.mp hx).2⟩,
        fun x hx => mem_dropUpload.mpr ⟨hi.seenHeld x (mem_dropUpload.mp hx).1,
          (mem_dropUpload.mp hx).2⟩,
        hi.keptMarked, fun hr w hw c hc => ?_,
        fun hr x hx => hi.pinsMarked hr x (mem_dropUpload.mp hx).1⟩
      · rcases List.mem_cons.mp hw with rfl | hw
        · exact hi.heldStored _ (hi.seenHeld _ (hseen c hc))
        · exact hi.backupsStored w hw c hc
      · rcases List.mem_cons.mp hw with rfl | hw
        · exact hi.pinsMarked hr _ (hi.heldPinned _ (hi.seenHeld _ (hseen c hc)))
        · exact hi.backupsMarked hr w hw c hc
  | abort u =>
      exact ⟨hi.keptStored, hi.backupsStored,
        fun x hx => hi.heldStored x (mem_dropUpload.mp hx).1,
        fun x hx => mem_dropUpload.mpr ⟨hi.heldPinned x (mem_dropUpload.mp hx).1,
          (mem_dropUpload.mp hx).2⟩,
        fun x hx => mem_dropUpload.mpr ⟨hi.seenHeld x (mem_dropUpload.mp hx).1,
          (mem_dropUpload.mp hx).2⟩,
        hi.keptMarked, hi.backupsMarked,
        fun hr x hx => hi.pinsMarked hr x (mem_dropUpload.mp hx).1⟩
  | forget v =>
      exact ⟨fun w hw => hi.keptStored w (List.mem_of_mem_erase hw), hi.backupsStored,
        hi.heldStored, hi.heldPinned, hi.seenHeld,
        fun hr w hw => hi.keptMarked hr w (List.mem_of_mem_erase hw), hi.backupsMarked,
        hi.pinsMarked⟩
  | delete b hb _ =>
      refine ⟨hi.keptStored, fun x hx c hc => ?_, hi.heldStored, hi.heldPinned, hi.seenHeld,
        hi.keptMarked, fun hr x hx c hc => ?_, hi.pinsMarked⟩
      · obtain ⟨y, hy, he⟩ := mem_relabel _ hb hx
        exact hi.backupsStored y hy c (he ▸ hc)
      · obtain ⟨y, hy, he⟩ := mem_relabel _ hb hx
        exact hi.backupsMarked hr y hy c (he ▸ hc)
  | undelete b t hb _ _ =>
      refine ⟨hi.keptStored, fun x hx c hc => ?_, hi.heldStored, hi.heldPinned, hi.seenHeld,
        hi.keptMarked, fun hr x hx c hc => ?_, hi.pinsMarked⟩
      · obtain ⟨y, hy, he⟩ := mem_relabel _ hb hx
        exact hi.backupsStored y hy c (he ▸ hc)
      · obtain ⟨y, hy, he⟩ := mem_relabel _ hb hx
        exact hi.backupsMarked hr y hy c (he ▸ hc)
  | expire b t _ _ _ =>
      exact ⟨hi.keptStored, fun w hw => hi.backupsStored w (List.mem_of_mem_erase hw),
        hi.heldStored, hi.heldPinned, hi.seenHeld, hi.keptMarked,
        fun hr w hw => hi.backupsMarked hr w (List.mem_of_mem_erase hw), hi.pinsMarked⟩
  | gcStart hr =>
      refine ⟨hi.keptStored, hi.backupsStored, hi.heldStored, hi.heldPinned, hi.seenHeld,
        fun _ v hv c hc => ?_, fun _ b hb c hc => ?_, fun _ x hx => ?_⟩
      · exact (roots_spec _ c).mpr (Or.inl ⟨v, hv, hc⟩)
      · exact (roots_spec _ c).mpr (Or.inr (Or.inl ⟨b, hb, hc⟩))
      · exact (roots_spec _ x.2).mpr (Or.inr (Or.inr ⟨x.1, hx⟩))
  | sweep c hr hs hm =>
      have gone : ∀ d, d ∈ s.marked → d ∈ s.stored → d ∈ s.stored.erase c := fun d hd hst =>
        Finset.mem_erase.mpr ⟨fun h => hm (h ▸ hd), hst⟩
      refine ⟨fun v hv c' hc' => gone _ (hi.keptMarked hr v hv c' hc') (hi.keptStored v hv c' hc'),
        fun b hb c' hc' => gone _ (hi.backupsMarked hr b hb c' hc') (hi.backupsStored b hb c' hc'),
        fun x hx => gone _ (hi.pinsMarked hr x (hi.heldPinned x hx)) (hi.heldStored x hx),
        hi.heldPinned, hi.seenHeld, hi.keptMarked, hi.backupsMarked, hi.pinsMarked⟩
  | gcEnd =>
      exact ⟨hi.keptStored, hi.backupsStored, hi.heldStored, hi.heldPinned, hi.seenHeld,
        fun h => by simp at h, fun h => by simp at h, fun h => by simp at h⟩

theorem reachable_inv {s : State} (h : Reachable s) : Inv s := by
  induction h with
  | init => exact inv_init
  | step _ hs ih => exact step_inv hs ih

/-- Property 5 with backups: in any interleaving, a chunk swept is named by no kept version, by
no backup listed or in "Recently deleted", and by no upload in flight, crashed or not. -/
theorem sweep_safe {s : State} (hr : Reachable s) (c : ChunkId) (hrun : s.gcRunning = true)
    (hm : c ∉ s.marked) : ¬ Referenced s c ∧ ¬ InBackup s c ∧ ¬ Pinned s c := by
  have hi := reachable_inv hr
  exact ⟨fun ⟨v, hv, hc⟩ => hm (hi.keptMarked hrun v hv c hc),
    fun ⟨b, hb, hc⟩ => hm (hi.backupsMarked hrun b hb c hc),
    fun ⟨u, hu⟩ => hm (hi.pinsMarked hrun (u, c) hu)⟩

/-- Every chunk of every backup, listed or recently deleted, is stored at every point. -/
theorem backups_stored {s : State} (hr : Reachable s) :
    ∀ b ∈ s.backups, ∀ c ∈ b.chunks, c ∈ s.stored :=
  (reachable_inv hr).backupsStored

/-- A backup deleted less than 30 days ago still has every chunk, and can be brought back. -/
theorem recently_deleted_restorable {s : State} (hr : Reachable s) (b : Backup) (t : ℕ)
    (hb : b ∈ s.backups) (hd : b.deletedAt = some t) (hw : s.now < t + window) :
    (∀ c ∈ b.chunks, c ∈ s.stored) ∧
      ∃ s', Reachable s' ∧ { b with deletedAt := none } ∈ s'.backups ∧
        ∀ c ∈ b.chunks, c ∈ s'.stored :=
  ⟨backups_stored hr b hb,
    ⟨_, Reachable.step hr (Step.undelete s b t hb hd hw), List.mem_cons_self,
      fun c hc => backups_stored hr b hb c hc⟩⟩

/-- Whatever crashed meanwhile, every chunk an upload saw stored is still stored and still
pinned by it until it commits or is given up: a resumed upload finds each one again. -/
theorem crashed_upload_resumes {s : State} (hr : Reachable s) (u : UploadId) (c : ChunkId)
    (hx : (u, c) ∈ s.held) :
    c ∈ s.stored ∧ (u, c) ∈ s.pins ∧
      Reachable { s with seen := insert (u, c) s.seen, held := insert (u, c) s.held } :=
  have hi := reachable_inv hr
  ⟨hi.heldStored _ hx, hi.heldPinned _ hx,
    Reachable.step hr (Step.dedup s u c (hi.heldPinned _ hx) (hi.heldStored _ hx))⟩

end Storage.BackupGC
