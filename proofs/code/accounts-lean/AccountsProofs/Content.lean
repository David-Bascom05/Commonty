import AccountsProofs.Access
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace AccountsCore

/-! Security gates of the actual extracted `content::advance`. This proves
ordered-head admission, not ciphertext availability or correct encryption by
an authorized writer. Hash collision resistance and signature verification
remain explicit cryptographic assumptions of the runtime protocol. -/

def content.required : content.Operation → access.Rung
  | .Edit | .Reseal => .Write
  | .Delete => .Owner

/-- Every accepted mutation, including resealing, passes the current ACL at
its required rung. Possession of old decryption keys cannot bypass this gate. -/
theorem content.advance_permission {a : access.Access} {account thing previous : Key}
    {service : access.Service} {before : Option content.Head} {next : content.Head}
    {op : content.Operation}
    (h : content.advance a account service thing before previous next op = ok (.Ok ())) :
    access.allows a account (.Thing service thing) (content.required op) = ok true := by
  unfold content.advance at h
  cases op <;> simp only [content.required, bind_ok] at h ⊢
  all_goals
    obtain ⟨b, hb, h⟩ := bind_eq_ok_inv h
    cases b
    · simp at h
    · exact hb

/-- A reader can never turn a maintenance request into write authority. -/
theorem content.reseal_refused_without_write {a : access.Access} {account thing previous : Key}
    {service : access.Service} {before : Option content.Head} {next : content.Head}
    (denied : access.allows a account (.Thing service thing) .Write ≠ ok true) :
    content.advance a account service thing before previous next .Reseal ≠ ok (.Ok ()) := by
  intro h
  exact denied (content.advance_permission h)

/-- Destructive deletion is reserved to an owner at this exact thing scope. -/
theorem content.delete_requires_owner {a : access.Access} {account thing previous : Key}
    {service : access.Service} {before : Option content.Head} {next : content.Head}
    (h : content.advance a account service thing before previous next .Delete = ok (.Ok ())) :
    access.allows a account (.Thing service thing) .Owner = ok true :=
  content.advance_permission h

/-- Accepted heads bind the current ACL keyset/epoch and a nonempty opaque
blob admission. A hash-only or zero-count placeholder never commits. -/
theorem content.advance_head_binding {a : access.Access} {account thing previous : Key}
    {service : access.Service} {before : Option content.Head} {next : content.Head}
    {op : content.Operation}
    (h : content.advance a account service thing before previous next op = ok (.Ok ())) :
    ∃ keys, access.keyset_of a service thing = ok keys ∧
      access.same_where keys.at next.keyset = ok true ∧ keys.epoch = next.epoch ∧
      log.same_key next.ciphertext (Array.repeat 32#usize 0#u8) = ok false ∧
      log.same_key next.blob_root (Array.repeat 32#usize 0#u8) = ok false ∧
      next.blob_count ≠ 0#u64 := by
  unfold content.advance at h
  cases op <;> simp only [bind_ok] at h
  all_goals
    obtain ⟨b, _, h⟩ := bind_eq_ok_inv h
    cases b with
    | false => simp at h
    | true =>
      simp only [↓reduceIte] at h
      obtain ⟨keys, hk, h⟩ := bind_eq_ok_inv h
      obtain ⟨same, hs, h⟩ := bind_eq_ok_inv h
      cases same with
      | false => simp at h
      | true =>
        simp only [↓reduceIte] at h
        by_cases epoch : keys.epoch != next.epoch
        · rw [if_pos epoch] at h
          simp at h
        · rw [if_neg epoch] at h
          obtain ⟨zero, hz, h⟩ := bind_eq_ok_inv h
          cases zero with
          | true => simp at h
          | false =>
            simp only [Bool.false_eq_true, ↓reduceIte] at h
            obtain ⟨rootZero, hr, h⟩ := bind_eq_ok_inv h
            cases rootZero with
            | true => simp at h
            | false =>
              simp only [Bool.false_eq_true, ↓reduceIte] at h
              by_cases count : next.blob_count = 0#u64
              · rw [if_pos count] at h
                simp at h
              · rw [if_neg count] at h
                exact ⟨keys, hk, hs, by scalar_tac, hz, hr, count⟩

/-- An accepted tombstone cannot be resurrected, including by an owner. -/
theorem content.tombstone_permanent {a : access.Access} {account thing previous : Key}
    {service : access.Service} {old next : content.Head} {op : content.Operation}
    (deleted : old.deleted = true) :
    content.advance a account service thing (some old) previous next op ≠ ok (.Ok ()) := by
  intro h
  unfold content.advance at h
  cases op <;> simp only [bind_ok, deleted, ↓reduceIte] at h
  all_goals
    repeat' first
      | obtain ⟨b, hb, h⟩ := bind_eq_ok_inv h
      | (split at h <;> try simp at h)

/-- Exhaustion refuses the mutation rather than wrapping the sequence. -/
theorem content.sequence_never_wraps {a : access.Access} {account thing previous : Key}
    {service : access.Service} {old next : content.Head} {op : content.Operation}
    (full : old.sequence = core.num.U64.MAX) :
    content.advance a account service thing (some old) previous next op ≠ ok (.Ok ()) := by
  intro h
  unfold content.advance at h
  cases op <;> simp only [bind_ok, full, ↓reduceIte] at h
  all_goals
    repeat' first
      | obtain ⟨b, hb, h⟩ := bind_eq_ok_inv h
      | (split at h <;> try simp at h)

/-- CAS compares the exact predecessor ciphertext before any accepted edit. -/
theorem content.stale_predecessor_refused {a : access.Access} {account thing previous : Key}
    {service : access.Service} {old next : content.Head} {op : content.Operation}
    (stale : log.same_key previous old.ciphertext = ok false) :
    content.advance a account service thing (some old) previous next op ≠ ok (.Ok ()) := by
  intro h
  unfold content.advance at h
  cases op <;> simp only [bind_ok, stale, Bool.false_eq_true, ↓reduceIte] at h
  all_goals
    repeat' first
      | obtain ⟨b, hb, h⟩ := bind_eq_ok_inv h
      | (split at h <;> try simp at h)

/- Not proved here: that a head never rolls back its names or access positions,
and that resealing keeps the logical commitment. `content::advance` refuses
both (`stale_and_overflow_and_key_rollback_fail_closed`,
`writer_reseal_preserves_logical_content_and_cannot_resurrect` in
core/accounts/core/src/content.rs); the proofs time out on the extraction's
nested conditionals and are left for later. -/

end AccountsCore
