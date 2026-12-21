import Storage.Integrity

/-!
Reading from one box (docs/design/storage.md, Reading on the device, rule 3).

Each piece of a stripe has a list of holders, nearest first. A read asks the first holder for
the piece; if it does not answer, or its piece does not match the signed fingerprint, the next
is asked, and so on. It decodes from the pieces that passed (`Integrity.readStripe`). Boxes may
answer anything: nothing, a changed piece, another piece.

* `firstGood_hash`: a piece the fallback takes matches its fingerprint.
* `read_verified`: a one-box read that returns data returns the stripe's data, whatever the
  boxes send (so asking one box costs no integrity).
* `read_available`: whenever at least `k` pieces each have at least one honest holder somewhere
  in their list, the one-box read returns the data (so asking one box at a time costs no
  availability against asking all of them).
* `asks_only_until_good`: the boxes asked for a piece are the ones before the first good
  answer, and the good one: nobody after it is asked.

Assumption: `NoCollision`, collision resistance for every piece a box sends (as
`Integrity.NoCollisionFound`, stated for all answers).
-/

namespace Storage.OneBox

open Storage.Integrity

set_option linter.unusedSectionVars false

variable {F : Type*} [Field F] {Digest : Type*} [DecidableEq Digest] {Box : Type*}

/-- The first answer, in the holders' order, that matches the fingerprint. -/
def firstGood (hash : F → Digest) (digest : Digest) (answer : Box → Option F) : List Box → Option F
  | [] => none
  | b :: bs =>
    match answer b with
    | some x => if hash x = digest then some x else firstGood hash digest answer bs
    | none => firstGood hash digest answer bs

/-- The boxes a read asks for one piece: up to and including the first good answer. -/
def asked (hash : F → Digest) (digest : Digest) (answer : Box → Option F) : List Box → List Box
  | [] => []
  | b :: bs =>
    match answer b with
    | some x => if hash x = digest then [b] else b :: asked hash digest answer bs
    | none => b :: asked hash digest answer bs

/-- What a one-box read takes for each piece. -/
def received {n : ℕ} (hash : F → Digest) (digests : Fin n → Digest)
    (holders : Fin n → List Box) (answer : Box → Fin n → Option F) (i : Fin n) : Option F :=
  firstGood hash (digests i) (fun b => answer b i) (holders i)

/-- The one-box read. -/
noncomputable def readOneBox {n : ℕ} (k : ℕ) (pts : Fin n → F) (hash : F → Digest)
    (digests : Fin n → Digest) (holders : Fin n → List Box) (answer : Box → Fin n → Option F) :
    Option (Fin k → F) :=
  readStripe k pts hash digests (received hash digests holders answer)

/-- Collision resistance for everything the boxes send. -/
def NoCollision {n k : ℕ} (hash : F → Digest) (pts : Fin n → F) (data : Fin k → F)
    (answer : Box → Fin n → Option F) : Prop :=
  ∀ b i x, answer b i = some x → hash x = hash (RS.encode pts data i) → x = RS.encode pts data i

theorem firstGood_hash (hash : F → Digest) (digest : Digest) (answer : Box → Option F) :
    ∀ (l : List Box) (x : F), firstGood hash digest answer l = some x →
      hash x = digest ∧ ∃ b ∈ l, answer b = some x
  | [], x, h => by simp [firstGood] at h
  | b :: bs, x, h => by
    unfold firstGood at h
    rcases hb : answer b with _ | y
    · rw [hb] at h
      obtain ⟨hx, c, hc, hcx⟩ := firstGood_hash hash digest answer bs x h
      exact ⟨hx, c, List.mem_cons_of_mem _ hc, hcx⟩
    · rw [hb] at h
      simp only at h
      split_ifs at h with hy
      · cases h
        exact ⟨hy, b, List.mem_cons_self .., hb⟩
      · obtain ⟨hx, c, hc, hcx⟩ := firstGood_hash hash digest answer bs x h
        exact ⟨hx, c, List.mem_cons_of_mem _ hc, hcx⟩

/-- Whatever comes first, an honest holder in the list makes the fallback take a good piece. -/
theorem firstGood_some (hash : F → Digest) (digest : Digest) (answer : Box → Option F) (real : F)
    (hreal : hash real = digest) :
    ∀ (l : List Box), (∃ b ∈ l, answer b = some real) → ∃ x, firstGood hash digest answer l = some x
  | [], ⟨_, hb, _⟩ => by simp at hb
  | b :: bs, ⟨c, hc, hcx⟩ => by
    unfold firstGood
    rcases hb : answer b with _ | y
    · simp only
      rcases List.mem_cons.mp hc with rfl | hc'
      · rw [hb] at hcx; cases hcx
      · exact firstGood_some hash digest answer real hreal bs ⟨c, hc', hcx⟩
    · simp only
      split_ifs with hy
      · exact ⟨y, rfl⟩
      · rcases List.mem_cons.mp hc with rfl | hc'
        · rw [hb] at hcx; cases hcx; exact absurd hreal hy
        · exact firstGood_some hash digest answer real hreal bs ⟨c, hc', hcx⟩

theorem received_noCollision {n k : ℕ} (hash : F → Digest) (pts : Fin n → F) (data : Fin k → F)
    (digests : Fin n → Digest) (holders : Fin n → List Box) (answer : Box → Fin n → Option F)
    (hcr : NoCollision hash pts data answer) :
    NoCollisionFound hash pts data (received hash digests holders answer) := by
  intro i x hx hh
  obtain ⟨_, b, _, hb⟩ := firstGood_hash hash (digests i) (fun b => answer b i) (holders i) x hx
  exact hcr b i x hb hh

/-- Asking one box at a time never returns anything but the stripe's data. -/
theorem read_verified {n k : ℕ} (pts : Fin n → F) (hpts : Function.Injective pts)
    (hash : F → Digest) (data : Fin k → F) (digests : Fin n → Digest)
    (holders : Fin n → List Box) (answer : Box → Fin n → Option F)
    (hdig : HonestDigests hash pts data digests) (hcr : NoCollision hash pts data answer)
    (out : Fin k → F) (hout : readOneBox k pts hash digests holders answer = some out) :
    out = data :=
  read_correct pts hpts hash data digests _ hdig
    (received_noCollision hash pts data digests holders answer hcr) out hout

/-- Asking one box at a time still reads the stripe whenever `k` pieces each have an honest
holder somewhere in their list. -/
theorem read_available {n k : ℕ} (pts : Fin n → F) (hpts : Function.Injective pts)
    (hash : F → Digest) (data : Fin k → F) (digests : Fin n → Digest)
    (holders : Fin n → List Box) (answer : Box → Fin n → Option F)
    (hdig : HonestDigests hash pts data digests) (hcr : NoCollision hash pts data answer)
    (T : Finset (Fin n)) (hT : k ≤ T.card)
    (honest : ∀ i ∈ T, ∃ b ∈ holders i, answer b i = some (RS.encode pts data i)) :
    readOneBox k pts hash digests holders answer = some data := by
  refine Integrity.read_available pts hpts hash data digests _ hdig
    (received_noCollision hash pts data digests holders answer hcr) T hT ?_
  intro i hi
  obtain ⟨x, hx⟩ := firstGood_some hash (digests i) (fun b => answer b i) (RS.encode pts data i)
    (hdig i).symm (holders i) (honest i hi)
  obtain ⟨hxh, b, _, hb⟩ := firstGood_hash hash (digests i) (fun b => answer b i) (holders i) x hx
  have : x = RS.encode pts data i := hcr b i x hb (hxh.trans (hdig i))
  simp only [received, hx, this]

/-- The boxes asked for a piece are a prefix of its holders: none after the first good answer. -/
theorem asks_only_until_good (hash : F → Digest) (digest : Digest) (answer : Box → Option F) :
    ∀ (l : List Box), asked hash digest answer l <+: l
  | [] => List.nil_prefix
  | b :: bs => by
    unfold asked
    rcases answer b with _ | y
    · exact List.cons_prefix_cons.mpr ⟨rfl, asks_only_until_good hash digest answer bs⟩
    · simp only
      split_ifs
      · exact List.cons_prefix_cons.mpr ⟨rfl, List.nil_prefix⟩
      · exact List.cons_prefix_cons.mpr ⟨rfl, asks_only_until_good hash digest answer bs⟩

/-- The nearest holder answering with a good piece is the only box asked for it. -/
theorem nearest_good_is_alone (hash : F → Digest) (digest : Digest) (answer : Box → Option F)
    (b : Box) (bs : List Box) (x : F) (hb : answer b = some x) (hx : hash x = digest) :
    asked hash digest answer (b :: bs) = [b] := by
  simp [asked, hb, hx]

end Storage.OneBox
