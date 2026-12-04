import Storage.ReedSolomon

/-!
Property 10: a changed piece is found before it is used.

A stripe's sibling list carries one fingerprint (hash) per piece and is signed by the owner.
A reader checks the signature, then checks each piece it receives against its fingerprint, and
decodes only from pieces that passed.

Assumptions, as hypotheses (not axioms):
* `SigSound`: a signature check passes only on a sibling list the owner signed (the signature
  scheme is unforgeable), and the owner signs only lists whose fingerprints are the hashes of
  the stripe's real pieces.
* `NoCollisionFound`: no piece delivered to the reader collides with the real piece it claims to
  be (collision resistance, stated for the pieces of this read).

* `tampered_rejected`: a piece that differs from the real one is not accepted.
* `read_correct`: whatever the boxes send, if the read returns data, it is the stripe's data.
* `read_available`: if at least `k` real pieces arrive, the read returns the data.
-/

open Finset

namespace Storage.Integrity

variable {F : Type*} [Field F] {Digest : Type*} [DecidableEq Digest]

/-- Indices whose received piece matches its fingerprint. -/
def accepted {n : ℕ} (hash : F → Digest) (digests : Fin n → Digest)
    (received : Fin n → Option F) : Finset (Fin n) :=
  univ.filter fun i => ∃ x, received i = some x ∧ hash x = digests i

/-- Read a stripe: decode from the accepted pieces if there are at least `k`. -/
noncomputable def readStripe {n : ℕ} (k : ℕ) (pts : Fin n → F) (hash : F → Digest)
    (digests : Fin n → Digest) (received : Fin n → Option F) : Option (Fin k → F) :=
  if k ≤ (accepted hash digests received).card then
    some (RS.decode k pts (accepted hash digests received) (fun i => (received i).getD 0))
  else none

/-- The fingerprints are the hashes of the real pieces. -/
def HonestDigests {n k : ℕ} (hash : F → Digest) (pts : Fin n → F) (data : Fin k → F)
    (digests : Fin n → Digest) : Prop :=
  ∀ i, digests i = hash (RS.encode pts data i)

/-- Collision resistance for this read: a delivered piece with the real piece's hash is the
real piece. -/
def NoCollisionFound {n k : ℕ} (hash : F → Digest) (pts : Fin n → F) (data : Fin k → F)
    (received : Fin n → Option F) : Prop :=
  ∀ i x, received i = some x → hash x = hash (RS.encode pts data i) → x = RS.encode pts data i

theorem tampered_rejected {n k : ℕ} (hash : F → Digest) (pts : Fin n → F) (data : Fin k → F)
    (digests : Fin n → Digest) (received : Fin n → Option F)
    (hdig : HonestDigests hash pts data digests) (hcr : NoCollisionFound hash pts data received)
    (i : Fin n) (x : F) (hx : received i = some x) (htamp : x ≠ RS.encode pts data i) :
    i ∉ accepted hash digests received := by
  simp only [accepted, mem_filter, mem_univ, true_and, not_exists, not_and]
  intro y hy hh
  rw [hx] at hy; cases hy
  exact htamp (hcr i x hx (hh.trans (hdig i)))

/-- Every accepted piece is the real piece. -/
theorem accepted_real {n k : ℕ} (hash : F → Digest) (pts : Fin n → F) (data : Fin k → F)
    (digests : Fin n → Digest) (received : Fin n → Option F)
    (hdig : HonestDigests hash pts data digests) (hcr : NoCollisionFound hash pts data received)
    (i : Fin n) (hi : i ∈ accepted hash digests received) :
    (received i).getD 0 = RS.encode pts data i := by
  simp only [accepted, mem_filter, mem_univ, true_and] at hi
  obtain ⟨x, hx, hh⟩ := hi
  rw [hx, Option.getD_some]
  exact hcr i x hx (hh.trans (hdig i))

/-- Whatever the boxes send, a read that returns data returns the stripe's data. -/
theorem read_correct {n k : ℕ} (pts : Fin n → F) (hpts : Function.Injective pts)
    (hash : F → Digest) (data : Fin k → F) (digests : Fin n → Digest)
    (received : Fin n → Option F) (hdig : HonestDigests hash pts data digests)
    (hcr : NoCollisionFound hash pts data received) (out : Fin k → F)
    (hout : readStripe k pts hash digests received = some out) : out = data := by
  unfold readStripe at hout
  split_ifs at hout with hk
  cases hout
  exact RS.decode_of_agree pts hpts data _ hk _
    (fun i hi => accepted_real hash pts data digests received hdig hcr i hi)

/-- If at least `k` real pieces arrive, the read succeeds (with the data, by `read_correct`). -/
theorem read_available {n k : ℕ} (pts : Fin n → F) (hpts : Function.Injective pts)
    (hash : F → Digest) (data : Fin k → F) (digests : Fin n → Digest)
    (received : Fin n → Option F) (hdig : HonestDigests hash pts data digests)
    (hcr : NoCollisionFound hash pts data received) (T : Finset (Fin n)) (hT : k ≤ T.card)
    (hreal : ∀ i ∈ T, received i = some (RS.encode pts data i)) :
    readStripe k pts hash digests received = some data := by
  have hsub : T ⊆ accepted hash digests received := by
    intro i hi
    simp only [accepted, mem_filter, mem_univ, true_and]
    exact ⟨_, hreal i hi, (hdig i).symm⟩
  have hk : k ≤ (accepted hash digests received).card := hT.trans (card_le_card hsub)
  unfold readStripe
  simp only [hk, ↓reduceIte]
  exact congrArg some (RS.decode_of_agree pts hpts data _ hk _
    (fun i hi => accepted_real hash pts data digests received hdig hcr i hi))

/-! ### The signed sibling list -/

/-- The signature assumption: a list that verifies under the owner's public key was signed by
the owner, and the owner signs only lists with the real fingerprints of the stripe. -/
structure SigSound {n k : ℕ} {Sig PK : Type*} (verify : PK → (Fin n → Digest) → Sig → Bool)
    (pk : PK) (hash : F → Digest) (pts : Fin n → F) (data : Fin k → F) : Prop where
  sound : ∀ digests σ, verify pk digests σ = true → HonestDigests hash pts data digests

/-- The full read: check the sibling list's signature, then the pieces, then decode. -/
noncomputable def read {n : ℕ} (k : ℕ) {Sig PK : Type*} (verify : PK → (Fin n → Digest) → Sig → Bool)
    (pk : PK) (pts : Fin n → F) (hash : F → Digest) (digests : Fin n → Digest) (σ : Sig)
    (received : Fin n → Option F) : Option (Fin k → F) :=
  if verify pk digests σ then readStripe k pts hash digests received else none

/-- Property 10, whole: with a sound signature scheme and no collision found, a read returns
either nothing or the stripe's real data, whatever the boxes and the network send (forged
sibling lists, changed pieces, pieces swapped between indices). -/
theorem read_sound {n k : ℕ} {Sig PK : Type*} (verify : PK → (Fin n → Digest) → Sig → Bool)
    (pk : PK) (pts : Fin n → F) (hpts : Function.Injective pts) (hash : F → Digest)
    (data : Fin k → F) (hsig : SigSound verify pk hash pts data) (digests : Fin n → Digest)
    (σ : Sig) (received : Fin n → Option F) (hcr : NoCollisionFound hash pts data received)
    (out : Fin k → F) (hout : read k verify pk pts hash digests σ received = some out) :
    out = data := by
  unfold read at hout
  split_ifs at hout with hv
  exact read_correct pts hpts hash data digests received (hsig.sound digests σ hv) hcr out hout

end Storage.Integrity
