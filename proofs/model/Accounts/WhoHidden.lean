/-!
Boxes do not learn who reads or writes a shared namespace (shared-content.md, Who reads and
writes, rules 1 to 8; photos.md, Prerequisite). The code: the users Worker's `content/gate`,
`content/reader` and `content/ticket` (`worker/src/content.rs`), the box's `SharedGate`
(`storage/net/src/shared.rs`) and the device's `Content::prepare` (`keys/src/content.rs`).

A box sees of a request only its wire part: the key that signed it, the namespace, the operation
and, for writes, the ticket registered by that key. It never sees an account or a way. Its answer
uses the Worker's gate, which `gateOf` computes from the Worker's current state: which ways can
read, write and delete now, the key set epoch, and the reader record a writer named.

- `blind`: two requests differing only in who sent them are answered alike (rule 1).
- `only_current_writers_write`: a write a box takes rests on a ticket issued to a way that can
  write now (rules 5, 6); `only_owners_delete` likewise for deleting.
- `only_current_members_read`: a read a box takes is signed with a reader key whose every
  holder could read when it was named and every one of those can read now (rules 3, 4).
- `revoked_way_loses_both`: a way that can no longer read or write gets no read and no write
  taken, whatever keys and tickets it kept (rule 7).
- `removed_reads_nothing`: a member holding only keys from before the epoch moved signs no read
  a box takes.
- `reader_named_by_current_writer`, `never_back_a_generation`, `lost_way_needs_next_generation`,
  `removal_forces_new_generation`: the Worker's rules for naming a reader key (rules 3, 4); with
  key holders exactly the group's ways, a key a removed way holds is never named again.
- `removed_writes_nothing`: a ticket from before the epoch moved takes nothing.
- `registers_once`: a ticket's nonce registers once at a box until the ticket expires.

The box keeps a gate up to 10 seconds; the model takes the gate as the Worker's current one, so
"now" here is within that.
-/

namespace Accounts.WhoHidden

-- a way (a device's key), a signing key's public half, its seed, a content key, a namespace,
-- and the Worker's keyed digest of who may write and delete
variable {Way Pub Seed CKey Ns D : Type}

/-- What a box sees of a request. -/
structure Wire (Pub Ns : Type) where
  signer : Pub
  ns : Ns
  write : Bool
  deleting : Bool

/-- A request as sent: which way sent it, and what the box sees. -/
structure Sent (Way Pub Ns : Type) where
  who : Way
  wire : Wire Pub Ns

/-- The Worker's word to a box (`Gate`). -/
structure Gate (Pub D : Type) where
  reader : Option Pub
  epoch : Nat
  writers : D
  deleted : Bool

/-- A write ticket (`Ticket`). -/
structure Ticket (Pub Ns D : Type) where
  ns : Ns
  key : Pub
  box : Pub
  epoch : Nat
  writers : D
  delete : Bool
  expires : Nat

/-- The box's decision (`SharedGate::authorize`): `me` is the box, `now` its clock, `reg` the
ticket the request's signer registered, if any. -/
def boxAccepts (me : Pub) (now : Nat) (g : Gate Pub D) (reg : Option (Ticket Pub Ns D))
    (w : Wire Pub Ns) : Prop :=
  if w.write then
    ∃ t, reg = some t ∧ t.ns = w.ns ∧ t.key = w.signer ∧ t.box = me ∧ now < t.expires ∧
      g.deleted = false ∧ t.epoch = g.epoch ∧ t.writers = g.writers ∧
      (w.deleting = true → t.delete = true)
  else g.reader = some w.signer

theorem blind (me : Pub) (now : Nat) (g : Gate Pub D) (reg : Option (Ticket Pub Ns D))
    (a b : Sent Way Pub Ns) (h : a.wire = b.wire) :
    boxAccepts me now g reg a.wire ↔ boxAccepts me now g reg b.wire := by
  rw [h]

theorem read_needs_current_reader {me : Pub} {now : Nat} {g : Gate Pub D}
    {reg : Option (Ticket Pub Ns D)} {w : Wire Pub Ns} (hr : w.write = false)
    (h : boxAccepts me now g reg w) : g.reader = some w.signer := by
  unfold boxAccepts at h
  simp only [hr, Bool.false_eq_true, ite_false] at h
  exact h

theorem write_needs_bound_ticket {me : Pub} {now : Nat} {g : Gate Pub D}
    {reg : Option (Ticket Pub Ns D)} {w : Wire Pub Ns} (hw : w.write = true)
    (h : boxAccepts me now g reg w) :
    ∃ t, reg = some t ∧ t.key = w.signer ∧ t.box = me ∧ t.epoch = g.epoch ∧
      t.writers = g.writers ∧ now < t.expires ∧ (w.deleting = true → t.delete = true) := by
  unfold boxAccepts at h
  simp only [hw, ite_true] at h
  obtain ⟨t, ht, -, hk, hb, hu, -, he, hwr, hd⟩ := h
  exact ⟨t, ht, hk, hb, he, hwr, hu, hd⟩

/-! The Worker. -/

/-- A reader record (`ReaderRecord`): the reader key, its epoch and generation, and the ways in
the naming writer's MLS group for that generation: everyone who holds the key it is made from. -/
structure Rec (Way Pub : Type) where
  reader : Pub
  epoch : Nat
  generation : Nat
  ways : List Way

/-- What the Worker knows now: which ways are members of the thing's key set (every way of every
account in the names log reaching it with Read: who MLS keeps in the group), who can write and
delete (under account policy too), the key set epoch, the reader record. -/
structure World (Way Pub : Type) where
  canRead : Way → Prop
  canWrite : Way → Prop
  canDelete : Way → Prop
  epoch : Nat
  named : Option (Rec Way Pub)
  deleted : Bool

/-- The gate the Worker signs (`Store::gate`): the reader only while it is of this epoch and
every way that could read when it was named still can. -/
def gateOf (digest : (Way → Prop) → (Way → Prop) → D) (s : World Way Pub) (r : Option Pub) :
    Prop × Gate Pub D :=
  (∀ p, r = some p → ∃ q, s.named = some q ∧ q.reader = p ∧ q.epoch = s.epoch ∧
      ∀ w ∈ q.ways, s.canRead w,
   ⟨r, s.epoch, digest s.canWrite s.canDelete, s.deleted⟩)

/-- A gate as the Worker makes it from a world. -/
def GateOf (digest : (Way → Prop) → (Way → Prop) → D) (s : World Way Pub) (g : Gate Pub D) :
    Prop :=
  ∃ r, (gateOf digest s r).1 ∧ g = (gateOf digest s r).2

/-- A ticket the Worker signs (`Store::ticket`) for way `w` in world `s`. -/
def Issued (digest : (Way → Prop) → (Way → Prop) → D) (s : World Way Pub) (w : Way)
    (t : Ticket Pub Ns D) : Prop :=
  s.canWrite w ∧ (t.delete = true → s.canDelete w) ∧ t.epoch = s.epoch ∧
    t.writers = digest s.canWrite s.canDelete

/-- The digest is keyed and collision-free: equal digests, equal holders. -/
def Faithful (digest : (Way → Prop) → (Way → Prop) → D) : Prop :=
  ∀ a b c d, digest a b = digest c d → a = c ∧ b = d

/-- A write a box takes now rests on a ticket issued to a way that can write now, whenever and
in whatever world it was issued. -/
theorem only_current_writers_write {digest : (Way → Prop) → (Way → Prop) → D}
    (hf : Faithful digest) {s0 s : World Way Pub} {who : Way} {t : Ticket Pub Ns D}
    {g : Gate Pub D} {me : Pub} {now : Nat} {w : Wire Pub Ns}
    (issued : Issued digest s0 who t) (hg : GateOf digest s g) (hw : w.write = true)
    (h : boxAccepts me now g (some t) w) : s.canWrite who := by
  obtain ⟨t', ht', -, -, -, hwr, -, -⟩ := write_needs_bound_ticket hw h
  cases ht'
  obtain ⟨r, -, rfl⟩ := hg
  obtain ⟨hcw, -, -, hdig⟩ := issued
  have hwr' : t.writers = digest s.canWrite s.canDelete := hwr
  have := hf _ _ _ _ (hdig.symm.trans hwr')
  rw [← this.1]
  exact hcw

theorem only_owners_delete {digest : (Way → Prop) → (Way → Prop) → D}
    (hf : Faithful digest) {s0 s : World Way Pub} {who : Way} {t : Ticket Pub Ns D}
    {g : Gate Pub D} {me : Pub} {now : Nat} {w : Wire Pub Ns}
    (issued : Issued digest s0 who t) (hg : GateOf digest s g) (hw : w.write = true)
    (hd : w.deleting = true) (h : boxAccepts me now g (some t) w) : s.canDelete who := by
  obtain ⟨t', ht', -, -, -, hwr, -, hdel⟩ := write_needs_bound_ticket hw h
  cases ht'
  obtain ⟨r, -, rfl⟩ := hg
  obtain ⟨-, hcd, -, hdig⟩ := issued
  have hwr' : t.writers = digest s.canWrite s.canDelete := hwr
  have := hf _ _ _ _ (hdig.symm.trans hwr')
  rw [← this.2]
  exact hcd (hdel hd)

/-- A read a box takes now is signed with the named reader key, and every way that could read
when it was named can read now. -/
theorem only_current_members_read {digest : (Way → Prop) → (Way → Prop) → D}
    {s : World Way Pub} {g : Gate Pub D} {me : Pub} {now : Nat}
    {reg : Option (Ticket Pub Ns D)} {w : Wire Pub Ns}
    (hg : GateOf digest s g) (hr : w.write = false) (h : boxAccepts me now g reg w) :
    ∃ q, s.named = some q ∧ q.reader = w.signer ∧ q.epoch = s.epoch ∧ ∀ v ∈ q.ways, s.canRead v := by
  have hreader := read_needs_current_reader hr h
  obtain ⟨r, hok, rfl⟩ := hg
  exact hok w.signer hreader

/-- Who can sign for a public key: a way holding a seed whose public half it is. -/
def CanSign (pub : Seed → Pub) (holds : Way → Seed → Prop) (v : Way) (p : Pub) : Prop :=
  ∃ s, holds v s ∧ pub s = p

/-- A way that can no longer read or write gets neither taken, whatever it kept: no read signed
with a reader key only ways from its naming hold (MLS gives a generation's key only to the
group's ways, all of whom could read), and no write on a ticket issued to it. -/
theorem revoked_way_loses_both {digest : (Way → Prop) → (Way → Prop) → D}
    (hf : Faithful digest) (pub : Seed → Pub) (holds : Way → Seed → Prop)
    {s0 s : World Way Pub} {g : Gate Pub D} {me : Pub} {now : Nat} {v : Way}
    (hg : GateOf digest s g)
    (holders_named : ∀ q, s.named = some q → ∀ u, CanSign pub holds u q.reader → u ∈ q.ways)
    (gone_r : ¬ s.canRead v) (gone_w : ¬ s.canWrite v) :
    (∀ (reg : Option (Ticket Pub Ns D)) (w : Wire Pub Ns), w.write = false →
        CanSign pub holds v w.signer → ¬ boxAccepts me now g reg w) ∧
    (∀ (t : Ticket Pub Ns D) (w : Wire Pub Ns), w.write = true →
        Issued digest s0 v t → ¬ boxAccepts me now g (some t) w) := by
  constructor
  · intro reg w hr hs h
    obtain ⟨q, hq, hqr, -, hall⟩ := only_current_members_read hg hr h
    exact gone_r (hall v (holders_named q hq v (hqr ▸ hs)))
  · intro t w hw hi h
    exact gone_w (only_current_writers_write hf hi hg hw h)

/-- A removed member: every content key it holds is from before the current epoch, and every
reader seed it holds was derived from one of them; the named reader key was derived from a key of
its epoch, and different epochs' keys never give one reader key. Then no read it signs is taken. -/
theorem removed_reads_nothing {digest : (Way → Prop) → (Way → Prop) → D}
    (pub : Seed → Pub) (derive : CKey → Seed) (epochOf : CKey → Nat)
    (holdsKey : CKey → Prop) (holdsSeed : Seed → Prop)
    {s : World Way Pub} {g : Gate Pub D} {me : Pub} {now : Nat}
    {reg : Option (Ticket Pub Ns D)} {w : Wire Pub Ns}
    (hold_old : ∀ k, holdsKey k → epochOf k < s.epoch)
    (seeds_from_keys : ∀ x, holdsSeed x → ∃ k, holdsKey k ∧ derive k = x)
    (honest : ∀ q, s.named = some q → ∃ k, epochOf k = q.epoch ∧ pub (derive k) = q.reader)
    (no_collision : ∀ k k', pub (derive k) = pub (derive k') → epochOf k = epochOf k')
    (hg : GateOf digest s g) (hr : w.write = false)
    (signs : ∃ x, holdsSeed x ∧ pub x = w.signer) :
    ¬ boxAccepts me now g reg w := by
  intro hacc
  obtain ⟨q, hq, hqr, hqe, -⟩ := only_current_members_read hg hr hacc
  obtain ⟨k, hk, hkpub⟩ := honest q hq
  obtain ⟨x, hx, hxpub⟩ := signs
  obtain ⟨k', hk', rfl⟩ := seeds_from_keys x hx
  have hsame : epochOf k' = epochOf k := no_collision k' k (by rw [hxpub, hkpub, hqr])
  have hlt := hold_old k' hk'
  omega

/-- A reader naming the Worker takes (`Store::reader`): from a current writer proving it holds
the key, at the current epoch, never an earlier generation, and only while every way in the
group holding the key is a member now; at the held generation, only while the held record's
ways are all members too. -/
def Takes (s : World Way Pub) (writer : Prop) (proves : Prop) (p : Rec Way Pub) : Prop :=
  writer ∧ proves ∧ p.epoch = s.epoch ∧ (∀ v ∈ p.ways, s.canRead v) ∧
    ∀ old, s.named = some old → old.epoch = s.epoch →
      old.generation ≤ p.generation ∧
      ((∃ v ∈ old.ways, ¬ s.canRead v) → old.generation < p.generation)

theorem reader_named_by_current_writer {s : World Way Pub} {writer proves : Prop}
    {p : Rec Way Pub} (h : Takes s writer proves p) : writer ∧ proves ∧ p.epoch = s.epoch :=
  ⟨h.1, h.2.1, h.2.2.1⟩

theorem never_back_a_generation {s : World Way Pub} {writer proves : Prop} {old p : Rec Way Pub}
    (h : Takes s writer proves p) (ho : s.named = some old) (he : old.epoch = s.epoch) :
    old.generation ≤ p.generation := (h.2.2.2.2 old ho he).1

theorem lost_way_needs_next_generation {s : World Way Pub} {writer proves : Prop}
    {old p : Rec Way Pub} (h : Takes s writer proves p) (ho : s.named = some old)
    (he : old.epoch = s.epoch) (lost : ∃ v ∈ old.ways, ¬ s.canRead v) :
    old.generation < p.generation := (h.2.2.2.2 old ho he).2 lost

/-- Removal forces a new generation before any read: when the ways that hold a key are exactly
its group's ways (key derivation membership equals the readers named), a key still held by a way
that is no longer a member is never named, whoever asks. -/
theorem removal_forces_new_generation (pub : Seed → Pub) (holds : Way → Seed → Prop)
    {s : World Way Pub} {writer proves : Prop} {p : Rec Way Pub} {v : Way}
    (exact : ∀ u, CanSign pub holds u p.reader ↔ u ∈ p.ways)
    (hv : CanSign pub holds v p.reader) (gone : ¬ s.canRead v) : ¬ Takes s writer proves p :=
  fun h => gone (h.2.2.2.1 v ((exact v).1 hv))

/-- A ticket from an earlier epoch takes nothing once the gate's epoch moved on. -/
theorem removed_writes_nothing {me : Pub} {now : Nat} {g : Gate Pub D} {t : Ticket Pub Ns D}
    {w : Wire Pub Ns} (hw : w.write = true) (old : t.epoch < g.epoch) :
    ¬ boxAccepts me now g (some t) w := by
  intro h
  obtain ⟨t', ht', -, -, he, -⟩ := write_needs_bound_ticket hw h
  cases ht'
  omega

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
