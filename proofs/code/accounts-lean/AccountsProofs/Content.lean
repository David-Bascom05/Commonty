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

set_option maxHeartbeats 2000000 in
/-- A signed head cannot roll back the names-log position it commits to. -/
theorem content.names_position_monotonic {a : access.Access} {account thing previous : Key}
    {service : access.Service} {old next : content.Head} {op : content.Operation}
    (h : content.advance a account service thing (some old) previous next op = ok (.Ok ())) :
    old.names.val ≤ next.names.val := by
  by_contra low
  have backwards : next.names < old.names := by scalar_tac
  unfold content.advance at h
  cases op <;> simp only [bind_ok, backwards, ↓reduceIte] at h
  all_goals
    repeat' first
      | obtain ⟨b, hb, h⟩ := bind_eq_ok_inv h
      | (split at h <;> try simp at h)

set_option maxHeartbeats 2000000 in
/-- The ACL-log position cannot roll back either. -/
theorem content.access_position_monotonic {a : access.Access} {account thing previous : Key}
    {service : access.Service} {old next : content.Head} {op : content.Operation}
    (h : content.advance a account service thing (some old) previous next op = ok (.Ok ())) :
    old.access.val ≤ next.access.val := by
  by_contra low
  have backwards : next.access < old.access := by scalar_tac
  unfold content.advance at h
  cases op <;> simp only [bind_ok, backwards, ↓reduceIte] at h
  all_goals
    repeat' first
      | obtain ⟨b, hb, h⟩ := bind_eq_ok_inv h
      | (split at h <;> try simp at h)

private theorem same_key_false_of_ne {a b : Key} (different : a ≠ b) :
    log.same_key a b = ok false := by
  obtain ⟨r, hr, heq⟩ := ok_of_spec (log.same_key_spec a b)
  cases r
  · exact hr
  · exact False.elim (different (heq.mp rfl))

/-- Resealing preserves the salted logical manifest commitment. This is not
an assumption that two arbitrary ciphertexts encrypt identical plaintext. -/
theorem content.reseal_preserves_logical {a : access.Access} {account thing previous : Key}
    {service : access.Service} {old next : content.Head}
    (h : content.advance a account service thing (some old) previous next .Reseal = ok (.Ok ())) :
    old.logical = next.logical := by
  by_contra different
  have changed := same_key_false_of_ne different
  have reseal : content.Operation.Insts.CoreCmpPartialEqOperation.eq .Reseal .Reseal = ok true := by
    simp [content.Operation.Insts.CoreCmpPartialEqOperation.eq, read_discriminant, content.Operation.read_discriminant]
  have deletion : content.Operation.Insts.CoreCmpPartialEqOperation.eq .Reseal .Delete = ok false := by
    simp [content.Operation.Insts.CoreCmpPartialEqOperation.eq, read_discriminant, content.Operation.read_discriminant]
  unfold content.advance at h
  simp only [bind_ok, reseal, deletion, changed, Bool.false_eq_true, ↓reduceIte] at h
  repeat' first
    | obtain ⟨b, hb, h⟩ := bind_eq_ok_inv h
    | (split at h <;> try simp at h)
  all_goals (try simp_all)

end AccountsCore
