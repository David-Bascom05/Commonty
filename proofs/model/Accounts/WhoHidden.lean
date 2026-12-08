/-!
Boxes do not learn who reads or writes a shared namespace (shared-content.md, Who reads and
writes; photos.md, Prerequisite). The code: the users Worker's `content/gate`, `content/reader`
and `content/ticket` (`worker/src/content.rs`), the box's `SharedGate`
(`storage/net/src/shared.rs`) and the device's `Content::prepare` (`keys/src/content.rs`).

What a box sees of a request is its wire part: the key that signed it, the namespace, the
operation and, for writes, a ticket the Worker signed. It never sees an account or a way.

- `blind`: a box's answer is a function of the wire part and the Worker's word, so two
  requests that differ only in who sent them are answered alike.
- `read_needs_current_reader`: a box serves a read only when it is signed with the reader key
  the Worker names for the current key set epoch.
- `removed_reads_nothing`: once the epoch moved past every key a removed member holds, and the
  reader key was named by a current writer from a current key, nothing that member can sign
  reads.
- `reader_named_by_current_writer`: the Worker names a reader key only from a current writer
  that proved it holds the key's private half, at the current epoch, never going back a
  generation.
- `write_needs_bound_ticket`: a box takes a write only from the very key, at the very box, a
  current-epoch ticket names; `ticket_from_writer`: such a ticket was asked by a current writer;
  `removed_writes_nothing`: a ticket from before the epoch moved takes nothing afterwards.
- `registers_once`: a ticket's nonce registers once at a box until the ticket expires.
-/

namespace Accounts.WhoHidden

-- an account, a signing key's public half, its seed, a content key, a namespace
variable {Acct Pub Seed CKey Ns : Type}

/-- What a box sees of a request. -/
structure Wire (Pub Ns : Type) where
  signer : Pub
  ns : Ns
  write : Bool
  deleting : Bool

/-- A request as sent: who sent it, and what the box sees. -/
structure Sent (Acct Pub Ns : Type) where
  who : Acct
  wire : Wire Pub Ns

/-- The Worker's word to a box (`Gate`): the reader key named for the current epoch, if any,
and the current epoch. -/
structure Gate (Pub : Type) where
  reader : Option Pub
  epoch : Nat
  deleted : Bool

/-- A write ticket as the box registered it (`Ticket`). -/
structure Ticket (Pub Ns : Type) where
  ns : Ns
  key : Pub
  box : Pub
  epoch : Nat
  delete : Bool
  expires : Nat

/-- The box's decision (`SharedGate::authorize`): `me` is the box, `now` its clock, `reg` the
ticket registered by the request's signer, if any. -/
def boxAccepts (me : Pub) (now : Nat) (g : Gate Pub) (reg : Option (Ticket Pub Ns))
    (w : Wire Pub Ns) : Prop :=
  if w.write then
    ∃ t, reg = some t ∧ t.ns = w.ns ∧ t.key = w.signer ∧ t.box = me ∧ now < t.expires ∧
      g.deleted = false ∧ t.epoch = g.epoch ∧ (w.deleting = true → t.delete = true)
  else g.reader = some w.signer

/-- Two requests differing only in who sent them get the same answer. -/
theorem blind (me : Pub) (now : Nat) (g : Gate Pub) (reg : Option (Ticket Pub Ns))
    (a b : Sent Acct Pub Ns) (h : a.wire = b.wire) :
    boxAccepts me now g reg a.wire ↔ boxAccepts me now g reg b.wire := by
  rw [h]

theorem read_needs_current_reader {me : Pub} {now : Nat} {g : Gate Pub}
    {reg : Option (Ticket Pub Ns)} {w : Wire Pub Ns} (hr : w.write = false)
    (h : boxAccepts me now g reg w) : g.reader = some w.signer := by
  unfold boxAccepts at h
  simp only [hr, Bool.false_eq_true, ite_false] at h
  exact h

/-! The Worker's side. `epochOf k` is the key set epoch a content key belongs to;
`pub`, `derive` make a reader key from a content key. A party can sign for a public key only
holding a seed whose public half it is (signatures are not forged). -/

/-- What a party can sign for: the public half of a seed it holds. -/
def CanSign (pub : Seed → Pub) (holds : Seed → Prop) (p : Pub) : Prop :=
  ∃ s, holds s ∧ pub s = p

/-- A reader post the Worker took (`content/reader`): from a current writer, at the current
epoch, with the reader key's own signature, at no earlier generation than the one held. -/
structure Post (Acct Pub : Type) where
  by_ : Acct
  reader : Pub
  epoch : Nat
  generation : Nat

def WorkerTakes (writer : Acct → Prop) (current : Nat) (proves : Acct → Pub → Prop)
    (held : Option (Post Acct Pub)) (p : Post Acct Pub) : Prop :=
  writer p.by_ ∧ p.epoch = current ∧ proves p.by_ p.reader ∧
    ∀ old, held = some old → old.epoch = current → old.generation ≤ p.generation

theorem reader_named_by_current_writer {writer : Acct → Prop} {current : Nat}
    {proves : Acct → Pub → Prop} {held : Option (Post Acct Pub)} {p : Post Acct Pub}
    (h : WorkerTakes writer current proves held p) :
    writer p.by_ ∧ p.epoch = current ∧ proves p.by_ p.reader := ⟨h.1, h.2.1, h.2.2.1⟩

theorem never_back_a_generation {writer : Acct → Prop} {current : Nat}
    {proves : Acct → Pub → Prop} {old p : Post Acct Pub}
    (h : WorkerTakes writer current proves (some old) p) (he : old.epoch = current) :
    old.generation ≤ p.generation := h.2.2.2 old rfl he

/-- The gate names a reader only from a post at the current epoch. -/
def GateFrom (current : Nat) (posted : Option (Post Acct Pub)) (g : Gate Pub) : Prop :=
  g.epoch = current ∧ ∀ p, g.reader = some p →
    ∃ q, posted = some q ∧ q.reader = p ∧ q.epoch = current

/-- A removed member: every content key it holds is from before the current epoch, and every
reader seed it holds was derived from one of them. The current reader key was derived from a
current content key (an honest writer named it), and different content keys never give one
reader key (no collisions). Then no read it signs is served. -/
theorem removed_reads_nothing
    (pub : Seed → Pub) (derive : CKey → Seed) (epochOf : CKey → Nat)
    (holdsKey : CKey → Prop) (holdsSeed : Seed → Prop)
    (current : Nat) (posted : Option (Post Acct Pub)) (g : Gate Pub)
    (me : Pub) (now : Nat) (reg : Option (Ticket Pub Ns)) (w : Wire Pub Ns)
    (hold_old : ∀ k, holdsKey k → epochOf k < current)
    (seeds_from_keys : ∀ s, holdsSeed s → ∃ k, holdsKey k ∧ derive k = s)
    (honest : ∀ q, posted = some q → ∃ k, epochOf k = q.epoch ∧ pub (derive k) = q.reader)
    (no_collision : ∀ k k', pub (derive k) = pub (derive k') → epochOf k = epochOf k')
    (hg : GateFrom current posted g) (hr : w.write = false)
    (signs : CanSign pub holdsSeed w.signer) :
    ¬ boxAccepts me now g reg w := by
  intro hacc
  have hreader := read_needs_current_reader hr hacc
  obtain ⟨q, hq, hqr, hqe⟩ := hg.2 w.signer hreader
  obtain ⟨k, hk, hkpub⟩ := honest q hq
  obtain ⟨s, hs, hspub⟩ := signs
  obtain ⟨k', hk', rfl⟩ := seeds_from_keys s hs
  have hsame : epochOf k' = epochOf k := no_collision k' k (by rw [hspub, hkpub, hqr])
  have hlt := hold_old k' hk'
  omega

/-! Writes. -/

/-- A ticket the Worker signs (`content/ticket`): asked by a current writer (an owner, to
delete), for the current epoch, naming the asker's one-off key and the box. -/
def Issued (writer owner : Acct → Prop) (current : Nat) (asker : Acct) (t : Ticket Pub Ns) : Prop :=
  writer asker ∧ t.epoch = current ∧ (t.delete = true → owner asker)

theorem write_needs_bound_ticket {me : Pub} {now : Nat} {g : Gate Pub}
    {reg : Option (Ticket Pub Ns)} {w : Wire Pub Ns} (hw : w.write = true)
    (h : boxAccepts me now g reg w) :
    ∃ t, reg = some t ∧ t.key = w.signer ∧ t.box = me ∧ t.epoch = g.epoch ∧ now < t.expires := by
  unfold boxAccepts at h
  simp only [hw, ite_true] at h
  obtain ⟨t, ht, -, hk, hb, hu, -, he, -⟩ := h
  exact ⟨t, ht, hk, hb, he, hu⟩

/-- Every ticket a box registered was signed by the Worker, so some current writer asked for
it (at the epoch it names). -/
theorem ticket_from_writer {writer owner : Acct → Prop} {current : Nat} {t : Ticket Pub Ns}
    (signed : ∃ a, Issued writer owner current a t) : ∃ a, writer a ∧ t.epoch = current := by
  obtain ⟨a, hw, he, -⟩ := signed
  exact ⟨a, hw, he⟩

/-- A ticket from an earlier epoch takes nothing once the gate's epoch moved on. -/
theorem removed_writes_nothing {me : Pub} {now : Nat} {g : Gate Pub} {t : Ticket Pub Ns}
    {w : Wire Pub Ns} (hw : w.write = true) (old : t.epoch < g.epoch) :
    ¬ boxAccepts me now g (some t) w := by
  intro h
  obtain ⟨t', ht', -, -, he, -⟩ := write_needs_bound_ticket hw h
  cases ht'
  omega

/-- Deleting needs a delete ticket, which only an owner is issued. -/
theorem delete_needs_owner {writer owner : Acct → Prop} {current : Nat} {me : Pub} {now : Nat}
    {g : Gate Pub} {t : Ticket Pub Ns} {w : Wire Pub Ns} (hw : w.write = true)
    (hd : w.deleting = true) (h : boxAccepts me now g (some t) w)
    (signed : ∃ a, Issued writer owner current a t) : ∃ a, owner a := by
  unfold boxAccepts at h
  simp only [hw, ite_true] at h
  obtain ⟨t', ht', -, -, -, -, -, -, hdel⟩ := h
  cases ht'
  obtain ⟨a, -, -, ho⟩ := signed
  exact ⟨a, ho (hdel hd)⟩

/-- Registering: the box keeps each ticket's nonce until the ticket expires (`spent`). -/
def register (spent : List (Nat × Nat)) (now nonce expires : Nat) : Option (List (Nat × Nat)) :=
  let live := spent.filter (fun e => now < e.2)
  if live.any (fun e => e.1 = nonce) then none else some ((nonce, expires) :: live)

theorem registers_once {spent spent' : List (Nat × Nat)} {now nonce expires : Nat}
    (h : register spent now nonce expires = some spent') (hu : now < expires) :
    register spent' now nonce expires = none := by
  unfold register at h ⊢
  dsimp only at h ⊢
  split at h
  · exact absurd h (by simp)
  · cases h
    simp [hu]

end Accounts.WhoHidden
