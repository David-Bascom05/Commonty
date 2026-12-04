import Mathlib

/-!
Repair receipts name the owner (storage/store/src/repair.rs, Receipt v2; workers/storage).

A box keeps many owners' stripes, and two owners' stripes may share a bundle id, ratio and
piece number. The arbiter (the storage Worker) signs a receipt when a rebuild of a piece in one
owner's space is committed. A receipt counts for a piece of owner `B` only when its signed
message names `B` and that piece; signatures are idealised as unforgeable (a receipt is taken
only if the arbiter signed exactly its message).

* `receipt_counts_only_for_its_owner`: a receipt the arbiter signed for owner `A`'s lease never
  counts for owner `B ≠ A`, whatever piece of `B`'s it is offered for.
* `counts_needs_a_lease_of_that_owner`: anything that counts for `B` was signed for a lease of
  `B`'s.
* `unbound_receipts_confuse_owners`: without the owner in the message (receipt v1), a receipt
  for `A`'s piece is the same message as one for `B`'s piece with the same bundle, ratio and
  piece, so it would count for both: why v1 receipts are no longer taken.
-/

namespace Storage.Receipts

/-- One piece in one owner's space. -/
structure Lease where
  owner : ℕ
  bundle : ℕ
  k : ℕ
  m : ℕ
  piece : ℕ
deriving DecidableEq

structure Receipt where
  lease : Lease
  place : ℕ
  gen : ℕ
deriving DecidableEq

/-- What is signed: v2 names the owner; v1 did not. -/
def message (r : Receipt) : ℕ × ℕ × ℕ × ℕ × ℕ × ℕ × ℕ :=
  (r.lease.owner, r.lease.bundle, r.lease.k, r.lease.m, r.lease.piece, r.place, r.gen)

def messageV1 (r : Receipt) : ℕ × ℕ × ℕ × ℕ × ℕ × ℕ :=
  (r.lease.bundle, r.lease.k, r.lease.m, r.lease.piece, r.place, r.gen)

/-- A receipt as offered: a lease it claims to be for, and the message whose signature it
carries. It is taken only when the arbiter signed that message (`signed`, unforgeable) and the
message is the claimed receipt's. -/
def Counts (signed : Set (ℕ × ℕ × ℕ × ℕ × ℕ × ℕ × ℕ)) (r : Receipt) : Prop :=
  message r ∈ signed

theorem message_injective : Function.Injective message := by
  intro a b h
  obtain ⟨⟨o, bu, k, m, p⟩, pl, g⟩ := a
  obtain ⟨⟨o', bu', k', m', p'⟩, pl', g'⟩ := b
  simp only [message, Prod.mk.injEq] at h
  obtain ⟨rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩ := h
  rfl

/-- Anything that counts for owner `B` was signed by the arbiter for a lease of `B`'s. -/
theorem counts_needs_a_lease_of_that_owner {signed : Set (ℕ × ℕ × ℕ × ℕ × ℕ × ℕ × ℕ)}
    {issued : Set Receipt} (hsigned : ∀ x ∈ signed, ∃ r ∈ issued, message r = x)
    {r : Receipt} (hc : Counts signed r) : ∃ r' ∈ issued, r'.lease.owner = r.lease.owner := by
  obtain ⟨r', hr', he⟩ := hsigned _ hc
  exact ⟨r', hr', by rw [message_injective he]⟩

/-- The headline: if the arbiter signed only receipts for owner `A`'s leases, no receipt counts
for a piece of any other owner `B`, whatever bundle, ratio and piece they share. -/
theorem receipt_counts_only_for_its_owner {signed : Set (ℕ × ℕ × ℕ × ℕ × ℕ × ℕ × ℕ)}
    {issued : Set Receipt} (hsigned : ∀ x ∈ signed, ∃ r ∈ issued, message r = x)
    {A : ℕ} (onlyA : ∀ r ∈ issued, r.lease.owner = A) {B : ℕ} (hB : B ≠ A)
    (r : Receipt) (hr : r.lease.owner = B) : ¬ Counts signed r := by
  intro hc
  obtain ⟨r', hr', he⟩ := counts_needs_a_lease_of_that_owner hsigned hc
  exact hB (hr ▸ he ▸ onlyA r' hr')

/-- Without the owner in what is signed, owners' receipts are confused. -/
theorem unbound_receipts_confuse_owners (r : Receipt) (B : ℕ) :
    messageV1 r = messageV1 { r with lease := { r.lease with owner := B } } := rfl

end Storage.Receipts
