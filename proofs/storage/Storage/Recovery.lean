import Storage.Basic

/-!
Property 11: the recovery key alone recovers everything.

Every key the owner uses is derived from one master key by a key-derivation function (KDF):
file keys, the key that names chunks, the index key. The recovery key the owner downloads is
the master key written out: here as nibbles (16 symbols, as in hex or a word list) with a
checksum byte.

* `decode_encode`: decoding the recovery key gives the master key back.
* `recover_all`: from the recovery key, every derived key is recovered, equal to the owner's.
* `encode_decode`: a recovery key that decodes is the encoding of what it decodes to, so the
  encoding is a bijection between master keys and valid recovery keys.

The other half, "without any key, nothing can be", is a confidentiality statement; it is
`Storage.BoxView.box_view_independent` (what boxes and the Worker see does not depend on the
keys or plaintext), resting on the encryption assumption.

What recovery also needs, and the proof takes as given: the pieces themselves, still held on
boxes (property 1), and the index, stored encrypted like any file.
-/

namespace Storage.Recovery

abbrev Byte := Fin 256
abbrev Nibble := Fin 16

/-- The master key, 32 bytes. -/
abbrev MasterKey := List Byte

/-- What a key is derived for. -/
inductive Purpose where
  | file (fileId : ℕ)
  | chunkNames
  | index
  | deviceApproval (deviceId : ℕ)
  /-- The key that wraps keys made at random (e.g. by a device approved later). -/
  | keyWrap
deriving DecidableEq

def hi (b : Byte) : Nibble := ⟨b.val / 16, by omega⟩
def lo (b : Byte) : Nibble := ⟨b.val % 16, by omega⟩
def join (h l : Nibble) : Byte := ⟨h.val * 16 + l.val, by omega⟩

theorem join_hi_lo (b : Byte) : join (hi b) (lo b) = b := by
  ext; simp only [join, hi, lo]; omega

theorem hi_join (h l : Nibble) : hi (join h l) = h := by
  ext; simp only [join, hi]; omega

theorem lo_join (h l : Nibble) : lo (join h l) = l := by
  ext; simp only [join, lo]; omega

def checksum (k : MasterKey) : Byte := ⟨(k.map Fin.val).sum % 256, Nat.mod_lt _ (by norm_num)⟩

def nibbles : List Byte → List Nibble
  | [] => []
  | b :: bs => hi b :: lo b :: nibbles bs

def unnibbles : List Nibble → Option (List Byte)
  | [] => some []
  | h :: l :: rest => (unnibbles rest).map (join h l :: ·)
  | [_] => none

theorem unnibbles_nibbles (bs : List Byte) : unnibbles (nibbles bs) = some bs := by
  induction bs with
  | nil => rfl
  | cons b bs ih => simp [nibbles, unnibbles, ih, join_hi_lo]

/-- The recovery key: the key's nibbles, then the checksum's. -/
def encode (k : MasterKey) : List Nibble := nibbles (k ++ [checksum k])

/-- Read a recovery key: split off the checksum and check it. -/
def decode (r : List Nibble) : Option MasterKey :=
  match unnibbles r with
  | none => none
  | some bs =>
      match bs.reverse with
      | [] => none
      | c :: revKey =>
          let k := revKey.reverse
          if checksum k = c then some k else none

theorem decode_encode (k : MasterKey) : decode (encode k) = some k := by
  simp [decode, encode, unnibbles_nibbles]

theorem nibbles_append (a b : List Byte) : nibbles (a ++ b) = nibbles a ++ nibbles b := by
  induction a with
  | nil => rfl
  | cons x xs ih => simp [nibbles, ih]

theorem nibbles_unnibbles (r : List Nibble) (bs : List Byte) (h : unnibbles r = some bs) :
    nibbles bs = r := by
  induction r using unnibbles.induct generalizing bs with
  | case1 => simp [unnibbles] at h; subst h; rfl
  | case2 h' l rest ih =>
      simp only [unnibbles, Option.map_eq_some_iff] at h
      obtain ⟨bs', hbs', rfl⟩ := h
      simp only [nibbles, ih bs' hbs', hi_join, lo_join]
  | case3 => simp [unnibbles] at h

/-- A recovery key that decodes is the encoding of the key it decodes to. -/
theorem encode_decode (r : List Nibble) (k : MasterKey) (h : decode r = some k) :
    encode k = r := by
  unfold decode at h
  cases hu : unnibbles r with
  | none => rw [hu] at h; cases h
  | some bs =>
      rw [hu] at h
      simp only at h
      cases hrev : bs.reverse with
      | nil => rw [hrev] at h; cases h
      | cons c revKey =>
          rw [hrev] at h
          simp only at h
          split_ifs at h with hc
          cases h
          have hbs : bs = revKey.reverse ++ [c] := by
            rw [← List.reverse_reverse bs, hrev]; simp
          rw [encode, hc, ← hbs]
          exact nibbles_unnibbles r bs hu

/-- The key-derivation function: any function of the master key and the purpose. -/
abbrev KDF (Key : Type*) := MasterKey → Purpose → Key

/-- Every key the owner's devices use, as a function of the master key. -/
def ownerKeys {Key : Type*} (kdf : KDF Key) (master : MasterKey) : Purpose → Key := kdf master

/-- Everything a recovery key recovers. -/
def recoverKeys {Key : Type*} (kdf : KDF Key) (r : List Nibble) : Option (Purpose → Key) :=
  (decode r).map (ownerKeys kdf)

/-- Property 11: the recovery key alone gives back every key the owner had. -/
theorem recover_all {Key : Type*} (kdf : KDF Key) (master : MasterKey) :
    recoverKeys kdf (encode master) = some (ownerKeys kdf master) := by
  simp [recoverKeys, decode_encode]

/-- Authenticated encryption, assumed correct: decrypting with the key it was encrypted under
gives the plaintext back. -/
structure AEAD (Key K Blob : Type*) where
  enc : Key → K → Blob
  dec : Key → Blob → Option K
  correct : ∀ k x, dec k (enc k x) = some x

/-- A key not derived from the master key (made at random, e.g. by a device approved later) is
stored in the index wrapped under the master-derived wrapping key. -/
def wrapKey {Key K Blob : Type*} (A : AEAD Key K Blob) (kdf : KDF Key) (master : MasterKey)
    (x : K) : Blob :=
  A.enc (kdf master .keyWrap) x

def recoverWrapped {Key K Blob : Type*} (A : AEAD Key K Blob) (kdf : KDF Key) (r : List Nibble)
    (blob : Blob) : Option K :=
  (decode r).bind fun m => A.dec (kdf m .keyWrap) blob

/-- The recovery key alone recovers every wrapped key, given the stored blobs. -/
theorem recover_wrapped_key {Key K Blob : Type*} (A : AEAD Key K Blob) (kdf : KDF Key)
    (master : MasterKey) (x : K) :
    recoverWrapped A kdf (encode master) (wrapKey A kdf master x) = some x := by
  simp [recoverWrapped, wrapKey, decode_encode, A.correct]

/-- Devices approved at any time: their derived keys and any random keys they made (stored
wrapped) are all recovered from the recovery key. -/
theorem recover_device_keys {Key K Blob : Type*} (A : AEAD Key K Blob) (kdf : KDF Key)
    (master : MasterKey) (devices : List ℕ) (randomKeys : ℕ → K) :
    ∀ d ∈ devices,
      (recoverKeys kdf (encode master)).map (fun ks => ks (.deviceApproval d)) =
          some (kdf master (.deviceApproval d)) ∧
        recoverWrapped A kdf (encode master) (wrapKey A kdf master (randomKeys d)) =
          some (randomKeys d) := by
  intro d _
  exact ⟨by simp [recover_all, ownerKeys], recover_wrapped_key A kdf master _⟩

end Storage.Recovery
