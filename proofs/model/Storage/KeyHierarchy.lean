import Mathlib

/-!
The key hierarchy with lazy revocation (docs/design/storage.md, Key hierarchy;
proofs 16-21 there). A space's keys come one per epoch; each new epoch seals the
key before it (the chain), so a key opens every older one and never a newer
one. Files are sealed under file keys wrapped under the epoch key current when
they were written, or, from before file keys, under that epoch's key directly.
A revoke moves the epoch and touches no stored chunk.

The code is `core/accounts/keys/src/content.rs` (the walk `walk_chain`, the
entries, `Content::reseal`) over the rules of `core/accounts/core/src/content.rs`
(`reaches`, `monotone`, `may_seal`, `granted`), whose extracted forms are proved
in `proofs/code/accounts-lean/AccountsProofs/Epochs.lean`. The cryptography
(that a sealed key opens only under the key that sealed it, that a keyed hash
or a signature cannot be forged) is assumed, as everywhere in these models.

- `epoch_secrecy`: a member removed at epoch `e` and not given any key from
  `e` on knows no key of `e` or after, whatever the chain holds.
- `accepted_after_removal`: no write accepted after the removal is sealed
  under an epoch before `e`.
- `readable_steps`: every file stays readable by every current member (the
  recovery key is one at every epoch) across writes, revokes and a migration
  cut off anywhere.
- `revoke_reseals_nothing`: a revoke leaves every stored chunk as it was and
  keeps everything readable.
- `accepted_entry_authorised`, `accepted_chunk_committed`: what a device takes
  was written by a way with Write at its position, and opens to its committed
  plaintext.
- `album_serves_only_references`, `album_unref_refused`,
  `album_member_removed_refused`, `album_writer_lost_refused`: an album's
  readers get exactly what its entries reference, and nothing once the
  reference or the member goes, or once the space's own account loses
  Write at the album or leaves it.
- `dedup_in_space`, `dedup_never_loses`: dedup never points at another
  space's chunk, and never loses an original.
- `cleanup_keeps_referenced`: freeing (per-space packs, album references
  counted) keeps every chunk an entry, a pack or an album still uses.
- `taken_monotone`: the epochs and heads a device takes never go back.
-/

namespace Storage.KeyHierarchy

set_option linter.unusedSectionVars false

/-! ## Epoch secrecy -/

section Secrecy

variable {Member : Type}

/-- What a member can open: an epoch's key given to them (MLS, while a
member at that epoch), or any older key through the chain from one they
know. Nothing else gives a key: the chain only seals backwards. -/
inductive Knows (gives : Nat → Member → Prop) (m : Member) : Nat → Prop
  | gets {n} : gives n m → Knows gives m n
  | chain {n k} : Knows gives m k → n < k → Knows gives m n

/-- Removed at `e`: given no key of `e` or later. -/
theorem epoch_secrecy {gives : Nat → Member → Prop} {m : Member} {e n : Nat}
    (removed : ∀ k, e ≤ k → ¬ gives k m) (h : Knows gives m n) : n < e := by
  induction h with
  | gets hg =>
    rename_i k
    by_contra hk
    exact removed k (Nat.le_of_not_lt hk) hg
  | chain _ hlt ih => omega

/-- The Worker's rule (`content::advance`, proved on the code as
`advance_head_binding`): a write is accepted only at the key set's current
epoch, and the current epoch never goes back. A write accepted at or after
the removal (when the epoch became `e`) is sealed at `e` or later. -/
theorem accepted_after_removal (current : Nat → Nat) (mono : Monotone current)
    {t0 t e x : Nat} (moved : e ≤ current t0) (later : t0 ≤ t) (accepted : x = current t) :
    e ≤ x := by
  subst accepted; exact Nat.le_trans moved (mono later)

end Secrecy

/-! ## Readability through the chain, and revoking without resealing -/

section Readability

variable {Member Chunk : Type}

/-- A stored file: the epoch whose key reaches it (its file key's wrap, or
for a file from before file keys its chunks' own epoch), whether it has a
file key yet (a migration moves files over at cleanup), and its chunks. -/
structure File (Chunk : Type) where
  epoch : Nat
  wrapped : Bool
  chunks : List Chunk

structure State (Member Chunk : Type) where
  epoch : Nat
  -- who is given each epoch's key
  gives : Nat → Member → Prop
  files : List (File Chunk)

/-- A current member: given the current epoch's key. -/
def Current (s : State Member Chunk) (m : Member) : Prop := s.gives s.epoch m

/-- Every file opens for `m`: either form opens once its epoch's key is known. -/
def Readable (s : State Member Chunk) (m : Member) : Prop :=
  ∀ f ∈ s.files, Knows s.gives m f.epoch

/-- No file is sealed under an epoch after the current one. -/
def Sane (s : State Member Chunk) : Prop := ∀ f ∈ s.files, f.epoch ≤ s.epoch

inductive Step : State Member Chunk → State Member Chunk → Prop
  /-- a write: a new file, wrapped under the current epoch (`may_seal`) -/
  | write (s : State Member Chunk) (cs : List Chunk) :
      Step s { s with files := ⟨s.epoch, true, cs⟩ :: s.files }
  /-- a revoke (or any membership change): a new epoch, given to whom the
  group now holds; no file is touched -/
  | revoke (s : State Member Chunk) (gives' : Nat → Member → Prop)
      (keeps : ∀ n, n ≤ s.epoch → gives' n = s.gives n) :
      Step s { s with epoch := s.epoch + 1, gives := gives' }
  /-- one step of the migration: cleanup repacking a file from before file
  keys into a wrapped one, under the current epoch, same chunks -/
  | migrate (s : State Member Chunk) (pre post : List (File Chunk)) (f : File Chunk)
      (split : s.files = pre ++ f :: post) :
      Step s { s with files := pre ++ ⟨s.epoch, true, f.chunks⟩ :: post }

theorem step_sane {s t : State Member Chunk} (h : Step s t) (hs : Sane s) : Sane t := by
  cases h with
  | write cs =>
    intro f hf
    rcases List.mem_cons.1 hf with rfl | hf
    · exact Nat.le_refl _
    · exact hs f hf
  | revoke gives' keeps =>
    intro f hf; exact Nat.le_succ_of_le (hs f hf)
  | migrate pre post f split =>
    intro g hg
    rcases List.mem_append.1 hg with hg | hg
    · exact hs g (by rw [split]; exact List.mem_append_left _ hg)
    · rcases List.mem_cons.1 hg with rfl | hg
      · exact Nat.le_refl _
      · exact hs g (by rw [split]; exact List.mem_append_right _ (List.mem_cons_of_mem _ hg))

/-- A current member reads every file of a sane state: the current key
reaches each older epoch through the chain. -/
theorem current_reads {s : State Member Chunk} {m : Member} (hs : Sane s) (hm : Current s m) :
    Readable s m := by
  intro f hf
  rcases Nat.lt_or_ge f.epoch s.epoch with h | h
  · exact Knows.chain (Knows.gets hm) h
  · have : f.epoch = s.epoch := Nat.le_antisymm (hs f hf) h
    rw [this]; exact Knows.gets hm

/-- Readability across any run of writes, revokes and migration steps, a
migration cut off after any of them included: whoever is current at the end
(the recovery key, given every epoch, always is) reads every file. -/
theorem readable_steps {s t : State Member Chunk} (h : Relation.ReflTransGen Step s t) (hs : Sane s)
    {m : Member} (hm : Current t m) : Readable t m := by
  have sane : Sane t := by
    clear hm
    induction h with
    | refl => exact hs
    | tail _ hst ih => exact step_sane hst ih
  exact current_reads sane hm

/-- The revised revoke: no chunk is re-encrypted, every stored chunk stays as
it was, and every member still current reads everything, old files
included. -/
theorem revoke_reseals_nothing {s : State Member Chunk} (gives' : Nat → Member → Prop)
    (keeps : ∀ n, n ≤ s.epoch → gives' n = s.gives n) (hs : Sane s) {m : Member}
    (hm : gives' (s.epoch + 1) m) :
    ({ s with epoch := s.epoch + 1, gives := gives' } : State Member Chunk).files = s.files ∧
      Readable ({ s with epoch := s.epoch + 1, gives := gives' } : State Member Chunk) m :=
  ⟨rfl, current_reads (step_sane (Step.revoke s gives' keeps) hs) hm⟩

end Readability

/-! ## Authenticity -/

section Authenticity

variable {Way Pos Entry Bytes Hash : Type}

/-- A device takes an entry only when its signature verifies under the way
that signed it and that way had Write at the position the entry names
(`entry_policy`, the Worker's own check of a head, at that position). -/
def TakesEntry (verifies : Entry → Way → Prop) (write : Way → Pos → Prop) (by_ : Entry → Way)
    (pos : Entry → Pos) (x : Entry) : Prop :=
  verifies x (by_ x) ∧ write (by_ x) (pos x)

/-- With signatures unforgeable (`verifies x w` only when `w` signed `x`):
every entry taken was signed by a way with Write at its position. A Read
member, holding the space key, can seal; it cannot sign as a writer. -/
theorem accepted_entry_authorised {verifies signed : Entry → Way → Prop} {write : Way → Pos → Prop}
    {by_ : Entry → Way} {pos : Entry → Pos} (unforgeable : ∀ x w, verifies x w → signed x w)
    {x : Entry} (h : TakesEntry verifies write by_ pos x) : signed x (by_ x) ∧ write (by_ x) (pos x) :=
  ⟨unforgeable _ _ h.1, h.2⟩

/-- A chunk is taken only when what opened hashes, keyed, to the hash its
signed entry commits to (`open_chunk`); with the keyed hash collision-free,
it is the committed plaintext, whichever key opened it (no key switch). -/
theorem accepted_chunk_committed {hash : Bytes → Hash} (inj : Function.Injective hash)
    {opened committed : Bytes} (h : hash opened = hash committed) : opened = committed :=
  inj h

/-- An album at a box: an object of its owner's space is served to the
album's reader key only while that key is current (its member still is one)
and the album's current references name the object (`granted`). -/
def Serves {Obj Key : Type} (refs : List Obj) (reader current : Key) (o : Obj) : Prop :=
  reader = current ∧ o ∈ refs

theorem album_serves_only_references {Obj Key : Type} {refs : List Obj} {r c : Key} {o : Obj}
    (h : Serves refs r c o) : o ∈ refs := h.2

/-- Taking the photo out of the album ends its grant. -/
theorem album_unref_refused {Obj Key : Type} [DecidableEq Obj] {refs : List Obj} {r c : Key} {o : Obj} :
    ¬ Serves (refs.filter (· ≠ o)) r c o := by
  intro h
  have := (List.mem_filter.1 h.2).2
  simp at this

/-- Taking the member out moves the epoch and the reader key with it: the
old reader key is refused, whatever it asks for. -/
theorem album_member_removed_refused {Obj Key : Type} {refs : List Obj} {old new : Key} {o : Obj}
    (moved : old ≠ new) : ¬ Serves refs old new o :=
  fun h => moved h.1

/-- The grant as the Worker gives it: besides the reader key and the
reference, the account whose space is referenced must be able to write the
album now (a member, Write at the album, content writes allowed). -/
def ServesRef {Obj Key : Type} (refs : List Obj) (reader current : Key) (writes : Prop) (o : Obj) : Prop :=
  reader = current ∧ writes ∧ o ∈ refs

/-- Losing Write at the album, or leaving it, revokes every object one
referenced, at once, whatever references are still stored. -/
theorem album_writer_lost_refused {Obj Key : Type} {refs : List Obj} {r c : Key} {o : Obj} {writes : Prop}
    (lost : ¬ writes) : ¬ ServesRef refs r c writes o :=
  fun h => lost h.2.1

/-- What is served is referenced, by a writer of now, to the current reader. -/
theorem album_ref_served_only_by_current_writer {Obj Key : Type} {refs : List Obj} {r c : Key} {o : Obj}
    {writes : Prop} (h : ServesRef refs r c writes o) : r = c ∧ writes ∧ o ∈ refs := h

end Authenticity

/-! ## Dedup inside a space -/

section Dedup

variable {Space Id Key Bytes : Type} [DecidableEq Space] [DecidableEq Id] [DecidableEq Key]

structure Entry (Space Id Key : Type) where
  space : Space
  id : Id
  -- where its bytes are: always in some space's store
  at_ : Space × Key

def upd {α β : Type} [DecidableEq α] (f : α → β) (a : α) (b : β) : α → β :=
  fun x => if x = a then b else f x

/-- Every entry's bytes are its original, and in its own space. -/
def Good (es : List (Entry Space Id Key)) (store : Space × Key → Option Bytes) (orig : Id → Bytes) : Prop :=
  ∀ e ∈ es, store e.at_ = some (orig e.id) ∧ e.at_.1 = e.space

/-- Dedup in space `sp`: the lookup is the space's own sealed index, so the
shared bytes are that space's (`k.1 = sp`), read back equal. -/
theorem dedup_in_space {es : List (Entry Space Id Key)} {store : Space × Key → Option Bytes}
    {orig : Id → Bytes} {sp : Space} {i : Id} {k : Space × Key} {b : Bytes}
    (good : Good es store orig) (fresh : ∀ e ∈ es, e.id ≠ i) (own : k.1 = sp) (read_back : store k = some b) :
    Good (⟨sp, i, k⟩ :: es) store (upd orig i b) := by
  intro e he
  rcases List.mem_cons.1 he with rfl | he
  · exact ⟨by simp [upd, read_back], own⟩
  · obtain ⟨h1, h2⟩ := good e he
    exact ⟨by simp [upd, fresh e he, h1], h2⟩

/-- A new copy in the space's own store, at a place nothing uses. -/
theorem upload_new_in_space {es : List (Entry Space Id Key)} {store : Space × Key → Option Bytes}
    {orig : Id → Bytes} {sp : Space} {i : Id} {k : Key} {b : Bytes}
    (good : Good es store orig) (fresh : ∀ e ∈ es, e.id ≠ i) (unused : store (sp, k) = none) :
    Good (⟨sp, i, (sp, k)⟩ :: es) (upd store (sp, k) (some b)) (upd orig i b) := by
  intro e he
  rcases List.mem_cons.1 he with rfl | he
  · exact ⟨by simp [upd], rfl⟩
  · obtain ⟨h1, h2⟩ := good e he
    have hk : e.at_ ≠ (sp, k) := by
      intro hc; rw [hc, unused] at h1; cases h1
    exact ⟨by simp [upd, hk, fresh e he, h1], h2⟩

/-- So no entry ever points at another space's bytes, and none loses its
original: the two together are `Good`, kept by every upload. -/
theorem dedup_never_loses {es : List (Entry Space Id Key)} {store : Space × Key → Option Bytes}
    {orig : Id → Bytes} (good : Good es store orig) :
    ∀ e ∈ es, store e.at_ = some (orig e.id) ∧ e.at_.1 = e.space := good

end Dedup

/-! ## Cleanup with per-space packs and album references (proof 5) -/

section Cleanup

variable {Space Obj Bytes : Type} [DecidableEq Obj]

/-- What keeps an object: an entry of its space, a pack of its space (one per
space and month), or an album that references it. Counted afresh from all
three just before freeing. -/
structure Uses (Obj : Type) where
  entries : List Obj
  packs : List Obj
  albums : List Obj

def Used (u : Uses Obj) (o : Obj) : Prop := o ∈ u.entries ∨ o ∈ u.packs ∨ o ∈ u.albums

def free (store : Obj → Option Bytes) (o : Obj) : Obj → Option Bytes :=
  fun x => if x = o then none else store x

/-- Freeing only what nothing uses keeps every used object stored: an album
pointing at the owner's copy keeps it, as the owner's own entries do. -/
theorem cleanup_keeps_referenced {u : Uses Obj} {store : Obj → Option Bytes} {o : Obj}
    (unused : ¬ Used u o) {x : Obj} (hx : Used u x) : free store o x = store x := by
  unfold free
  have : x ≠ o := by intro e; subst e; exact unused hx
  simp [this]

/-- The same over any number of frees, stopped anywhere. -/
theorem cleanup_many_keeps_referenced {u : Uses Obj} :
    ∀ (os : List Obj) (store : Obj → Option Bytes), (∀ o ∈ os, ¬ Used u o) →
      ∀ x, Used u x → os.foldl free store x = store x
  | [], _, _, _, _ => rfl
  | o :: os, store, h, x, hx => by
    simp only [List.foldl]
    rw [cleanup_many_keeps_referenced os (free store o) (fun o' ho' => h o' (by simp [ho'])) x hx]
    exact cleanup_keeps_referenced (h o (by simp)) hx

end Cleanup

/-! ## Anti-rollback -/

section Rollback

/-- A device's seen head of a space, per key set: epoch, generation and
sequence, compared in that order. It takes a head only when no older
(`content::monotone`, proved on the code). -/
def Takes (seen next : Nat × Nat × Nat) : Prop := seen ≤ next

/-- What a device ends up holding through any run of heads it took never
went back: each is at least every one before it. -/
theorem taken_monotone : ∀ (hs : List (Nat × Nat × Nat)) (seen : Nat × Nat × Nat),
    List.IsChain Takes (seen :: hs) → ∀ h ∈ hs, seen ≤ h
  | [], _, _, _, hh => by simp at hh
  | x :: xs, seen, hc, h, hh => by
    rcases List.isChain_cons_cons.1 hc with ⟨hx, hrest⟩
    rcases List.mem_cons.1 hh with rfl | hh
    · exact hx
    · exact le_trans hx (taken_monotone xs x hrest h hh)

end Rollback

end Storage.KeyHierarchy
