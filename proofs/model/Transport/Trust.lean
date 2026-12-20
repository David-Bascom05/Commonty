import Std
set_option autoImplicit false
set_option relaxedAutoImplicit false
/-!
The transport's trust rule (docs/design/transport.md, Identity and trust;
`core/transport`): a connection's peer key is the key its handshake proved,
and a connection is handed on only when the signed records name that key,
as what they say it is. The records change over time: a refresh replaces
them whole (`Roster::replace`). The implementation checks at iroh's
`after_handshake` hook and again when it wraps the connection (`wrap`); the
dialer checks before any packet (`before_connect`). Frames are taken only on
connections handed on.

Proved here: a connection is handed on only as the peer the records name
for its key at that moment; a frame is taken only on such a connection, as
that peer; nothing is dialed to a key the records do not name; and a key no
records ever name is never handed on, never dialed and never heard.
-/
namespace Transport.Trust

abbrev Key := Nat
abbrev Peer := Nat

/-- The signed records at one moment: key to what it is. -/
abbrev Records := List (Key × Peer)

def lookup (r : Records) (k : Key) : Option Peer := (r.find? (fun e => e.1 = k)).map Prod.snd

structure St where
  records : Records
  /-- handshakes the hook passed, waiting to be wrapped -/
  pending : List Key
  /-- connections handed on: (id, key, peer) -/
  conns : List (Nat × Key × Peer)
  /-- frames taken, each with the connection it came on -/
  taken : List (Nat × Key × Peer)
  /-- dials sent -/
  dialed : List Key
  next : Nat

inductive Ev where
  /-- a refresh: the records replaced whole -/
  | refresh (r : Records)
  /-- a handshake proved key `k`, either way; the hook checks it -/
  | handshake (k : Key)
  /-- the pending handshake at index `i` is wrapped, checked again -/
  | wrap (i : Nat)
  /-- a frame arrives on connection `c` -/
  | frame (c : Nat)
  /-- this node asks to dial `k` -/
  | dial (k : Key)
  /-- connection `c` ends -/
  | close (c : Nat)

def step (s : St) : Ev → St
  | .refresh r => { s with records := r }
  | .handshake k => if (lookup s.records k).isSome then { s with pending := k :: s.pending } else s
  | .wrap i =>
    match s.pending[i]? with
    | none => s
    | some k =>
      match lookup s.records k with
      | none => { s with pending := s.pending.eraseIdx i }
      | some p =>
        { s with pending := s.pending.eraseIdx i, conns := (s.next, k, p) :: s.conns,
                 next := s.next + 1 }
  | .frame c =>
    match s.conns.find? (fun x => x.1 = c) with
    | none => s
    | some x => { s with taken := x :: s.taken }
  | .dial k => if (lookup s.records k).isSome then { s with dialed := k :: s.dialed } else s
  | .close c => { s with conns := s.conns.filter (fun x => x.1 ≠ c) }

def run (s : St) (evs : List Ev) : St := evs.foldl step s

/-- A connection is handed on only as what the records name its key right
    then. -/
theorem conn_named (s : St) (e : Ev) (x : Nat × Key × Peer) (h : x ∈ (step s e).conns) :
    x ∈ s.conns ∨ lookup s.records x.2.1 = some x.2.2 := by
  cases e with
  | refresh r => exact Or.inl h
  | handshake k => simp only [step] at h; split at h <;> exact Or.inl h
  | wrap i =>
    simp only [step] at h
    split at h
    · exact Or.inl h
    · next k _ =>
      split at h
      · exact Or.inl h
      · next p hp =>
        simp only [List.mem_cons] at h
        rcases h with rfl | h
        · exact Or.inr hp
        · exact Or.inl h
  | frame c => simp only [step] at h; split at h <;> exact Or.inl h
  | dial k => simp only [step] at h; split at h <;> exact Or.inl h
  | close c => exact Or.inl (List.mem_filter.mp h).1

/-- A frame is taken only on a connection handed on, as its peer. -/
theorem frame_on_conn (s : St) (e : Ev) (x : Nat × Key × Peer) (h : x ∈ (step s e).taken) :
    x ∈ s.taken ∨ x ∈ s.conns := by
  cases e with
  | refresh r => exact Or.inl h
  | handshake k => simp only [step] at h; split at h <;> exact Or.inl h
  | wrap i =>
    simp only [step] at h
    split at h
    · exact Or.inl h
    · split at h <;> exact Or.inl h
  | frame c =>
    simp only [step] at h
    split at h
    · exact Or.inl h
    · next y hy =>
      simp only [List.mem_cons] at h
      rcases h with rfl | h
      · exact Or.inr (List.mem_of_find?_eq_some hy)
      · exact Or.inl h
  | dial k => simp only [step] at h; split at h <;> exact Or.inl h
  | close c => exact Or.inl h

/-- Nothing is dialed to a key the records do not name. -/
theorem dial_named (s : St) (e : Ev) (k : Key) (h : k ∈ (step s e).dialed) :
    k ∈ s.dialed ∨ (lookup s.records k).isSome := by
  cases e with
  | refresh r => exact Or.inl h
  | handshake j => simp only [step] at h; split at h <;> exact Or.inl h
  | wrap i =>
    simp only [step] at h
    split at h
    · exact Or.inl h
    · split at h <;> exact Or.inl h
  | frame c => simp only [step] at h; split at h <;> exact Or.inl h
  | dial j =>
    simp only [step] at h
    split at h
    · next hs =>
      simp only [List.mem_cons] at h
      rcases h with rfl | h
      · exact Or.inr hs
      · exact Or.inl h
    · exact Or.inl h
  | close c => exact Or.inl h

/-- No trace of key `k`: no connection, frame or dial with it. -/
def Clean (k : Key) (s : St) : Prop :=
  (∀ x ∈ s.conns, x.2.1 ≠ k) ∧ (∀ x ∈ s.taken, x.2.1 ≠ k) ∧ k ∉ s.dialed

/-- Records that do not name `k`, now and after every refresh in `evs`. -/
def NeverNamed (k : Key) (r : Records) (evs : List Ev) : Prop :=
  lookup r k = none ∧ ∀ r', Ev.refresh r' ∈ evs → lookup r' k = none

theorem step_clean (k : Key) (s : St) (e : Ev) (hn : lookup s.records k = none)
    (c : Clean k s) : Clean k (step s e) := by
  obtain ⟨cc, ct, cd⟩ := c
  refine ⟨fun x hx => ?_, fun x hx => ?_, fun hk => ?_⟩
  · rcases conn_named s e x hx with h | h
    · exact cc x h
    · intro he; rw [he, hn] at h; cases h
  · rcases frame_on_conn s e x hx with h | h
    · exact ct x h
    · exact cc x h
  · rcases dial_named s e k hk with h | h
    · exact cd h
    · rw [hn] at h; exact Bool.false_ne_true h

theorem step_records (s : St) (e : Ev) :
    (step s e).records = s.records ∨ ∃ r, e = .refresh r ∧ (step s e).records = r := by
  cases e with
  | refresh r => exact Or.inr ⟨r, rfl, rfl⟩
  | handshake k => left; simp only [step]; split <;> rfl
  | wrap i =>
    left; simp only [step]
    split
    · rfl
    · split <;> rfl
  | frame c => left; simp only [step]; split <;> rfl
  | dial k => left; simp only [step]; split <;> rfl
  | close c => left; rfl

/-- A key no records ever name is never handed on, never dialed and never
    heard, whatever happens. -/
theorem stranger_never (k : Key) (evs : List Ev) :
    ∀ s : St, NeverNamed k s.records evs → Clean k s → Clean k (run s evs) := by
  induction evs with
  | nil => intro s _ c; exact c
  | cons e evs ih =>
    intro s hn c
    have c1 := step_clean k s e hn.1 c
    apply ih (step s e) _ c1
    refine ⟨?_, fun r' hr' => hn.2 r' (List.mem_cons_of_mem _ hr')⟩
    rcases step_records s e with h | ⟨r, he, h⟩
    · rw [h]; exact hn.1
    · rw [h]; subst he; exact hn.2 r List.mem_cons_self

end Transport.Trust

/-!
Who a relay on a box serves (docs/design/transport.md, Relays;
`core/storage/net/src/relay_gate.rs`). A device shows its account's chain,
a version of the signed device list; chains only move forward, so a version
number stands for one here. The relay keeps the newest chain it has seen per
account; a key is admitted only when the account is a member and the newest
chain held lists the key; a newer chain closes the connections of the
devices it leaves out.

Proved here: every key admitted stays listed by the newest chain held for
its account; a key is admitted only for a member, under a chain that lists
it; and a device a held chain leaves out is refused with any chain no newer.
-/
namespace Transport.Relay

abbrev Key := Nat
abbrev Owner := Nat

structure Chain where
  owner : Owner
  version : Nat
  devices : List Key

structure St where
  members : List Owner
  held : List Chain
  admitted : List (Key × Owner)

def heldFor (held : List Chain) (o : Owner) : Option Chain := held.find? (fun c => c.owner = o)

/-- The held chains with `c` in place of its account's. -/
def put (held : List Chain) (c : Chain) : List Chain := c :: held.filter (fun d => d.owner ≠ c.owner)

def newer (held : List Chain) (c : Chain) : Bool :=
  match heldFor held c.owner with
  | none => true
  | some h => h.version < c.version

/-- The newer chain taken, and the devices it leaves out let go. -/
def take (s : St) (c : Chain) : St :=
  if newer s.held c then
    { s with held := put s.held c,
             admitted := s.admitted.filter (fun a => a.2 ≠ c.owner ∨ a.1 ∈ c.devices) }
  else s

/-- Key `k` (proved by the relay's handshake) shows chain `c`. -/
def admit (s : St) (k : Key) (c : Chain) : St × Bool :=
  if c.owner ∈ s.members then
    match heldFor (take s c).held c.owner with
    | some h => if k ∈ h.devices then ({ take s c with admitted := (k, c.owner) :: (take s c).admitted }, true)
                else (take s c, false)
    | none => (take s c, false)
  else (s, false)

/-- Every admitted key is listed by the newest chain held for its account. -/
def Inv (s : St) : Prop := ∀ a ∈ s.admitted, ∃ h, heldFor s.held a.2 = some h ∧ a.1 ∈ h.devices

theorem heldFor_put_self (held : List Chain) (c : Chain) : heldFor (put held c) c.owner = some c := by
  simp [heldFor, put]

theorem heldFor_put_other (held : List Chain) (c : Chain) (o : Owner) (h : o ≠ c.owner) :
    heldFor (put held c) o = heldFor held o := by
  unfold heldFor put
  rw [List.find?_cons_of_neg (by simp; exact fun e => h e.symm)]
  induction held with
  | nil => rfl
  | cons d ds ih =>
    by_cases hd : d.owner = c.owner
    · have hne : ¬ (d.owner = o) := fun e => h (e ▸ hd)
      rw [List.filter_cons_of_neg (by simp [hd]), ih, List.find?_cons_of_neg (by simp [hne])]
    · rw [List.filter_cons_of_pos (by simp [hd])]
      by_cases ho : d.owner = o
      · rw [List.find?_cons_of_pos (by simp [ho]), List.find?_cons_of_pos (by simp [ho])]
      · rw [List.find?_cons_of_neg (by simp [ho]), List.find?_cons_of_neg (by simp [ho]), ih]

theorem take_inv (s : St) (c : Chain) (hi : Inv s) : Inv (take s c) := by
  unfold take
  split
  · intro a ha
    simp only [List.mem_filter] at ha
    obtain ⟨ha, hk⟩ := ha
    by_cases ho : a.2 = c.owner
    · refine ⟨c, ?_, ?_⟩
      · rw [ho]; exact heldFor_put_self _ _
      · simpa [ho] using hk
    · obtain ⟨h, hh, hm⟩ := hi a ha
      exact ⟨h, by rw [heldFor_put_other _ _ _ ho]; exact hh, hm⟩
  · exact hi

theorem admit_inv (s : St) (k : Key) (c : Chain) (hi : Inv s) : Inv (admit s k c).1 := by
  have h1 := take_inv s c hi
  unfold admit
  split
  · split
    · next h hh =>
      split
      · next hk =>
        intro a ha
        simp only [List.mem_cons] at ha
        rcases ha with rfl | ha
        · exact ⟨h, hh, hk⟩
        · exact h1 a ha
      · exact h1
    · exact h1
  · exact hi

theorem take_members (s : St) (c : Chain) : (take s c).members = s.members := by
  unfold take; split <;> rfl

/-- A key is admitted only for a member, and only when the newest chain held
    for its account lists it. -/
theorem admitted_listed (s : St) (k : Key) (c : Chain) (h : (admit s k c).2 = true) :
    c.owner ∈ s.members ∧ ∃ ch, heldFor (admit s k c).1.held c.owner = some ch ∧ k ∈ ch.devices := by
  unfold admit at h ⊢
  split at h
  · next hm =>
    refine ⟨hm, ?_⟩
    simp only [hm, ite_true]
    split at h
    · next ch hch =>
      split at h
      · next hk => simp only [hch, hk, ite_true]; exact ⟨ch, rfl, hk⟩
      · simp at h
    · simp at h
  · simp at h

/-- Once the relay holds a chain for an account that leaves `k` out, `k` is
    refused for that account with any chain no newer. -/
theorem revoked_refused (s : St) (k : Key) (c : Chain) (h : Chain)
    (hh : heldFor s.held c.owner = some h) (hk : k ∉ h.devices) (hv : c.version ≤ h.version) :
    (admit s k c).2 = false := by
  have hn : newer s.held c = false := by
    simp only [newer, hh]; simp; omega
  have ht : take s c = s := by simp [take, hn]
  unfold admit
  split
  · simp only [ht, hh, hk, ite_false]
  · rfl

end Transport.Relay

/-!
Guests at a relay on a box (docs/design/games.md, Guests;
`core/storage/net/src/relay_gate.rs`, `admit_guest`). A guest shows a pass:
its inviter's chain and an invite one of the inviter's devices signed. The
relay keeps the newest chain per account as for members; a guest is admitted
only when the inviter is a member and the newest chain held lists the device
that signed, and a newer chain that drops that device closes its guests.

The guests ledger the box holds (`GuestLedger`) has the last word: a guest
key is admitted only while the ledger grants it the pass's thing (`admitL`),
and the sweep closes every live guest it no longer grants (`sweepL`).

Proved here: every admitted guest's signing device is listed by the newest
chain held for its inviter's account; a guest is admitted only for a member's
invite, signed by a device that chain lists; an invite signed by a device
a held chain leaves out is refused under any chain no newer; a guest is
admitted only while the ledger grants it; and after a sweep every live guest
is one the ledger grants.
-/
namespace Transport.RelayGuests

open Transport.Relay

structure St where
  members : List Owner
  held : List Chain
  /-- guest key, inviter's account, the device that signed its invite -/
  guests : List (Key × Owner × Key)

/-- The newer chain taken, and the guests of the devices it leaves out let go. -/
def take (s : St) (c : Chain) : St :=
  if newer s.held c then
    { s with held := put s.held c,
             guests := s.guests.filter (fun g => g.2.1 ≠ c.owner ∨ g.2.2 ∈ c.devices) }
  else s

/-- Guest `k` (proved by the relay's handshake) shows an invite device `d`
    signed, with its inviter's chain `c`. -/
def admit (s : St) (k : Key) (c : Chain) (d : Key) : St × Bool :=
  if c.owner ∈ s.members then
    match heldFor (take s c).held c.owner with
    | some h => if d ∈ h.devices then ({ take s c with guests := (k, c.owner, d) :: (take s c).guests }, true)
                else (take s c, false)
    | none => (take s c, false)
  else (s, false)

/-- Every admitted guest's signing device is listed by the newest chain held
    for its inviter's account. -/
def Inv (s : St) : Prop := ∀ g ∈ s.guests, ∃ h, heldFor s.held g.2.1 = some h ∧ g.2.2 ∈ h.devices

theorem take_inv (s : St) (c : Chain) (hi : Inv s) : Inv (take s c) := by
  unfold take
  split
  · intro g hg
    simp only [List.mem_filter] at hg
    obtain ⟨hg, hk⟩ := hg
    by_cases ho : g.2.1 = c.owner
    · refine ⟨c, ?_, ?_⟩
      · rw [ho]; exact heldFor_put_self _ _
      · simpa [ho] using hk
    · obtain ⟨h, hh, hm⟩ := hi g hg
      exact ⟨h, by rw [heldFor_put_other _ _ _ ho]; exact hh, hm⟩
  · exact hi

theorem admit_inv (s : St) (k : Key) (c : Chain) (d : Key) (hi : Inv s) : Inv (admit s k c d).1 := by
  have h1 := take_inv s c hi
  unfold admit
  split
  · split
    · next h hh =>
      split
      · next hd =>
        intro g hg
        simp only [List.mem_cons] at hg
        rcases hg with rfl | hg
        · exact ⟨h, hh, hd⟩
        · exact h1 g hg
      · exact h1
    · exact h1
  · exact hi

/-- A guest is admitted only on a member's invite, signed by a device the
    newest chain held for the inviter's account lists. -/
theorem admitted_listed (s : St) (k : Key) (c : Chain) (d : Key) (h : (admit s k c d).2 = true) :
    c.owner ∈ s.members ∧ ∃ ch, heldFor (admit s k c d).1.held c.owner = some ch ∧ d ∈ ch.devices := by
  unfold admit at h ⊢
  split at h
  · next hm =>
    refine ⟨hm, ?_⟩
    simp only [hm, ite_true]
    split at h
    · next ch hch =>
      split at h
      · next hd => simp only [hch, hd, ite_true]; exact ⟨ch, rfl, hd⟩
      · simp at h
    · simp at h
  · simp at h

/-- Once the relay holds a chain for an account that leaves device `d` out,
    an invite `d` signed is refused with any chain no newer. -/
theorem revoked_refused (s : St) (k : Key) (c : Chain) (d : Key) (h : Chain)
    (hh : heldFor s.held c.owner = some h) (hd : d ∉ h.devices) (hv : c.version ≤ h.version) :
    (admit s k c d).2 = false := by
  have hn : newer s.held c = false := by
    simp only [newer, hh]; simp; omega
  have ht : take s c = s := by simp [take, hn]
  unfold admit
  split
  · simp only [ht, hh, hd, ite_false]
  · rfl

/-- The pass checked as `admit` does, and only for a key the ledger grants. -/
def admitL (s : St) (granted : Key → Bool) (k : Key) (c : Chain) (d : Key) : St × Bool :=
  if granted k then admit s k c d else (s, false)

/-- The sweep: every live guest the ledger no longer grants closed. -/
def sweepL (s : St) (granted : Key → Bool) : St :=
  { s with guests := s.guests.filter (fun g => granted g.1) }

theorem admitL_inv (s : St) (g : Key → Bool) (k : Key) (c : Chain) (d : Key) (hi : Inv s) :
    Inv (admitL s g k c d).1 := by
  unfold admitL
  split
  · exact admit_inv s k c d hi
  · exact hi

/-- A guest is admitted only while the ledger grants it, and only as `admit`
    would: a member's invite, signed by a device the newest chain lists. -/
theorem admitL_granted (s : St) (g : Key → Bool) (k : Key) (c : Chain) (d : Key)
    (h : (admitL s g k c d).2 = true) :
    g k = true ∧ c.owner ∈ s.members ∧ ∃ ch, heldFor (admitL s g k c d).1.held c.owner = some ch ∧ d ∈ ch.devices := by
  unfold admitL at h ⊢
  split at h
  · next hg =>
    rw [if_pos hg]
    exact ⟨hg, admitted_listed s k c d h⟩
  · simp at h

theorem sweepL_inv (s : St) (g : Key → Bool) (hi : Inv s) : Inv (sweepL s g) := by
  intro x hx
  simp only [sweepL, List.mem_filter] at hx
  exact hi x hx.1

/-- After a sweep, every live guest is one the ledger grants. -/
theorem sweepL_granted (s : St) (g : Key → Bool) : ∀ x ∈ (sweepL s g).guests, g x.1 = true := by
  intro x hx
  simp only [sweepL, List.mem_filter] at hx
  exact hx.2

end Transport.RelayGuests
