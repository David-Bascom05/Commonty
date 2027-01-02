/-!
Dedup never loses an original (docs/design/photos.md, Duplicates: David's rule). The code is
`core/photos/core/src/library.rs` (`Library::place`, `add`), which shares bytes, and
`core/photos/store/src/facts.rs` (`originals`), which says what no photo needs any more.

A library is its entries, each pointing at a stored original (`content`); `orig e` is what the
member uploaded for entry `e`. It is good when every entry's stored bytes are its original.

- `upload_same_good`: an upload that shares bytes does so only with bytes read back identical.
- `upload_new_good`: an upload stored as a new copy goes to a key nothing uses, so a collision
  of fingerprints keeps both.
- `purge_good`: entries leaving Trash take no other entry's bytes with them.
- `free_good`: bytes are freed only when no entry refers to them, so freeing keeps it good.
- `frees_good`: freeing several, stopped after any of them (a crash), keeps it good.
- `never_loses`: any run of these keeps every remaining entry's original.
-/

namespace Photos.Dedup

set_option linter.unusedSectionVars false

variable {Id Key Bytes : Type} [DecidableEq Id] [DecidableEq Key] [DecidableEq Bytes]

structure Entry (Id Key : Type) where
  id : Id
  content : Key

def upd {α β : Type} [DecidableEq α] (f : α → β) (a : α) (b : β) : α → β :=
  fun x => if x = a then b else f x

/-- Every entry's stored bytes are its original. -/
def Good (es : List (Entry Id Key)) (store : Key → Option Bytes) (orig : Id → Bytes) : Prop :=
  ∀ e ∈ es, store e.content = some (orig e.id)

/-- An upload sharing stored bytes `k`: only once they were read back equal to the new bytes. -/
theorem upload_same_good {es : List (Entry Id Key)} {store : Key → Option Bytes}
    {orig : Id → Bytes} {i : Id} {k : Key} {b : Bytes}
    (good : Good es store orig) (fresh : ∀ e ∈ es, e.id ≠ i) (read_back : store k = some b) :
    Good (⟨i, k⟩ :: es) store (upd orig i b) := by
  intro e he
  rcases List.mem_cons.1 he with rfl | he
  · simp [upd, read_back]
  · have := good e he
    simp [upd, fresh e he, this]

/-- An upload stored as a new copy, at a key no stored bytes are at. -/
theorem upload_new_good {es : List (Entry Id Key)} {store : Key → Option Bytes}
    {orig : Id → Bytes} {i : Id} {k : Key} {b : Bytes}
    (good : Good es store orig) (fresh : ∀ e ∈ es, e.id ≠ i) (unused : store k = none) :
    Good (⟨i, k⟩ :: es) (upd store k (some b)) (upd orig i b) := by
  intro e he
  rcases List.mem_cons.1 he with rfl | he
  · simp [upd]
  · have h := good e he
    have hk : e.content ≠ k := by
      intro hc
      rw [hc, unused] at h
      cases h
    simp [upd, hk, fresh e he, h]

/-- Entries leaving (Trash) take nothing of the rest. -/
theorem purge_good {es : List (Entry Id Key)} {store : Key → Option Bytes} {orig : Id → Bytes}
    (p : Entry Id Key → Bool) (good : Good es store orig) :
    Good (es.filter p) store orig :=
  fun e he => good e (List.mem_filter.1 he).1

/-- Freeing bytes no entry refers to (counted from the entries themselves). -/
theorem free_good {es : List (Entry Id Key)} {store : Key → Option Bytes} {orig : Id → Bytes}
    {k : Key} (good : Good es store orig) (unreferenced : ∀ e ∈ es, e.content ≠ k) :
    Good es (upd store k none) orig := by
  intro e he
  simp [upd, unreferenced e he, good e he]

/-- Freeing a list of unreferenced keys, stopped after any number of them. -/
def freeAll (store : Key → Option Bytes) : List Key → Key → Option Bytes
  | [] => store
  | k :: ks => freeAll (upd store k none) ks

theorem frees_good {es : List (Entry Id Key)} {orig : Id → Bytes} :
    ∀ (ks : List Key) (store : Key → Option Bytes), Good es store orig →
      (∀ k ∈ ks, ∀ e ∈ es, e.content ≠ k) → ∀ n, Good es (freeAll store (ks.take n)) orig
  | [], store, good, _, n => by simpa [freeAll] using good
  | k :: ks, store, good, un, n => by
    cases n with
    | zero => simpa [freeAll] using good
    | succ n =>
      simp only [List.take_succ_cons, freeAll]
      exact frees_good ks _ (free_good good (un k (by simp)))
        (fun k' hk => un k' (List.mem_cons_of_mem _ hk)) n

/-- The library's operations, as the app runs them. -/
inductive Op (Id Key Bytes : Type)
  | same (i : Id) (k : Key) (b : Bytes)
  | new (i : Id) (k : Key) (b : Bytes)
  | purge (p : Entry Id Key → Bool)
  | free (k : Key)

structure St (Id Key Bytes : Type) where
  es : List (Entry Id Key)
  store : Key → Option Bytes
  orig : Id → Bytes

/-- One step, taken only when its check passes (`place`, `add`, `originals`); a step whose
check fails changes nothing. -/
def step (s : St Id Key Bytes) : Op Id Key Bytes → St Id Key Bytes
  | .same i k b => if (∀ e ∈ s.es, e.id ≠ i) ∧ s.store k = some b
      then ⟨⟨i, k⟩ :: s.es, s.store, upd s.orig i b⟩ else s
  | .new i k b => if (∀ e ∈ s.es, e.id ≠ i) ∧ s.store k = none
      then ⟨⟨i, k⟩ :: s.es, upd s.store k (some b), upd s.orig i b⟩ else s
  | .purge p => ⟨s.es.filter p, s.store, s.orig⟩
  | .free k => if ∀ e ∈ s.es, e.content ≠ k then ⟨s.es, upd s.store k none, s.orig⟩ else s

theorem step_good (s : St Id Key Bytes) (op : Op Id Key Bytes) (good : Good s.es s.store s.orig) :
    Good (step s op).es (step s op).store (step s op).orig := by
  cases op with
  | same i k b =>
    by_cases h : (∀ e ∈ s.es, e.id ≠ i) ∧ s.store k = some b
    · simp only [step, if_pos h]
      exact upload_same_good good h.1 h.2
    · simp only [step, if_neg h]
      exact good
  | new i k b =>
    by_cases h : (∀ e ∈ s.es, e.id ≠ i) ∧ s.store k = none
    · simp only [step, if_pos h]
      exact upload_new_good good h.1 h.2
    · simp only [step, if_neg h]
      exact good
  | purge p => exact purge_good p good
  | free k =>
    by_cases h : ∀ e ∈ s.es, e.content ≠ k
    · simp only [step, if_pos h]
      exact free_good good h
    · simp only [step, if_neg h]
      exact good

/-- Dedup never loses an original: after any run of uploads, purges and frees, every entry
still there has its own original stored. -/
theorem never_loses (s : St Id Key Bytes) (good : Good s.es s.store s.orig) :
    ∀ ops : List (Op Id Key Bytes),
      let t := ops.foldl step s
      Good t.es t.store t.orig
  | [] => good
  | op :: ops => never_loses (step s op) (step_good s op good) ops

end Photos.Dedup
