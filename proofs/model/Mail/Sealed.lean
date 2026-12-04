import Mathlib

/-!
email.md "What is proved", item 2: nothing unsealed is ever stored: the hold, the boxes and
storage only ever hold sealed pieces.

The places mail passes, as a state machine: the hold's memory while a message streams in (the
only place a message is ever plain on the way), the hold's storage, each box's store, and the
member's storage. Blobs are terms: a sealed piece, a head (an encapsulation and a sealed
summary), or plain bytes. The steps are every write the code makes (`workers/mail/worker.js`
`Hold.receive`, `deliverSealed`, `ack`, `drop`; `core/mail/box` `round`; the app's taking mail
in as its own files), with any interleaving, crashes (memory lost) and repeats:

* a chunk arrives in memory;
* the hold seals a piece of what is in memory, or the summary, and stores the result;
* a member's app delivers a message it sealed itself;
* a box keeps a copy of something in the hold (`round` keeps only what decodes as sealed);
* the hold drops a message (acknowledged, swept, or cut off);
* the member's app takes a kept message in as a file of its own, sealed under its data key, and
  the box's copy goes;
* a crash empties memory.

* `stored_sealed`: in every reachable state, every blob in the hold, on the boxes and in
  storage is sealed; plain bytes exist only in the hold's memory.
-/

namespace Mail.Sealed

variable {P : Type}

inductive Blob (P : Type)
  | piece (key : ℕ) (nonce : ℕ × Bool) (aad : ℕ) (p : P)
  | head (enc : ℕ) (summary : Blob P)
  | plain (p : P)

/-- Sealed: a piece, or a head whose summary is sealed; never plain bytes. -/
def IsSealed : Blob P → Prop
  | .piece .. => True
  | .head _ s => IsSealed s
  | .plain _ => False

structure St (P : Type) where
  memory : List P
  hold : List (Blob P)
  boxes : List (Blob P)
  files : List (Blob P)

inductive Step : St P → St P → Prop
  | arrive (s : St P) (p : P) : Step s { s with memory := p :: s.memory }
  | sealPiece (s : St P) (k : ℕ) (n : ℕ × Bool) (a : ℕ) (p : P) (h : p ∈ s.memory) :
      Step s { s with hold := .piece k n a p :: s.hold }
  | sealHead (s : St P) (e k : ℕ) (a : ℕ) (p : P) (h : p ∈ s.memory) :
      Step s { s with hold := .head e (.piece k (0, false) a p) :: s.hold }
  | deliver (s : St P) (k : ℕ) (n : ℕ × Bool) (a : ℕ) (p : P) :
      Step s { s with hold := .piece k n a p :: s.hold }
  | keep (s : St P) (b : Blob P) (h : b ∈ s.hold) : Step s { s with boxes := b :: s.boxes }
  | drop (s : St P) (keep : Blob P → Bool) : Step s { s with hold := s.hold.filter keep }
  | takeIn (s : St P) (k : ℕ) (n : ℕ × Bool) (a : ℕ) (p : P) (keep : Blob P → Bool) :
      Step s { s with boxes := s.boxes.filter keep, files := .piece k n a p :: s.files }
  | crash (s : St P) : Step s { s with memory := [] }

def start : St P := ⟨[], [], [], []⟩

inductive Reach : St P → Prop
  | start : Reach start
  | step {s s'} : Reach s → Step s s' → Reach s'

def AllSealed (s : St P) : Prop :=
  (∀ b ∈ s.hold, IsSealed b) ∧ (∀ b ∈ s.boxes, IsSealed b) ∧ (∀ b ∈ s.files, IsSealed b)

theorem step_sealed {s s' : St P} (h : AllSealed s) (st : Step s s') : AllSealed s' := by
  obtain ⟨hh, hb, hf⟩ := h
  cases st with
  | arrive => exact ⟨hh, hb, hf⟩
  | sealPiece k n a p _ =>
    refine ⟨fun b hb' => ?_, hb, hf⟩
    rcases List.mem_cons.1 hb' with rfl | hb'
    · trivial
    · exact hh b hb'
  | sealHead e k a p _ =>
    refine ⟨fun b hb' => ?_, hb, hf⟩
    rcases List.mem_cons.1 hb' with rfl | hb'
    · trivial
    · exact hh b hb'
  | deliver k n a p =>
    refine ⟨fun b hb' => ?_, hb, hf⟩
    rcases List.mem_cons.1 hb' with rfl | hb'
    · trivial
    · exact hh b hb'
  | keep b hin =>
    refine ⟨hh, fun b' hb' => ?_, hf⟩
    rcases List.mem_cons.1 hb' with rfl | hb'
    · exact hh _ hin
    · exact hb b' hb'
  | drop keep => exact ⟨fun b hb' => hh b (List.mem_filter.1 hb').1, hb, hf⟩
  | takeIn k n a p keep =>
    refine ⟨hh, fun b' hb' => hb b' (List.mem_filter.1 hb').1, fun b' hb' => ?_⟩
    rcases List.mem_cons.1 hb' with rfl | hb'
    · trivial
    · exact hf b' hb'
  | crash => exact ⟨hh, hb, hf⟩

/-- Headline: nothing unsealed is ever stored, in any reachable state. -/
theorem stored_sealed {s : St P} (h : Reach s) : AllSealed s := by
  induction h with
  | start => exact ⟨by simp [start], by simp [start], by simp [start]⟩
  | step _ st ih => exact step_sealed ih st

/-- So plain bytes are never in the hold, on a box or in storage. -/
theorem never_plain {s : St P} (h : Reach s) (p : P) :
    Blob.plain p ∉ s.hold ∧ Blob.plain p ∉ s.boxes ∧ Blob.plain p ∉ s.files := by
  obtain ⟨hh, hb, hf⟩ := stored_sealed h
  exact ⟨fun hm => hh _ hm, fun hm => hb _ hm, fun hm => hf _ hm⟩

end Mail.Sealed
