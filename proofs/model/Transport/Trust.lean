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
Guests at a relay on a box (docs/design/games.md, How a guest's device reaches
its server; `core/storage/net/src/relay_gate.rs`, `Guests`). A guest's device
shows its own account's chain. The box's records hold the newest chain per
account and say which accounts are on some game server's network (`on`: the
grant, its inviter still allowed, the guest not removed). A key is served only
while a chain held lists it and the records have that account on a server; the
sweep closes every live key that is not.

Proved here: a key is admitted only under a held chain that lists it, of an
account the records have on a server; one whose accounts are on none is
refused; a device the newest chain leaves out is refused, whatever chain it
shows; and after a sweep every live guest is one the records serve now.
-/
namespace Transport.RelayGuests

open Transport.Relay

structure St where
  held : List Chain
  live : List Key

/-- The records serve key `k`: a chain held lists it, its account on a server. -/
def serves (held : List Chain) (on : Owner → Bool) (k : Key) : Bool :=
  held.any (fun c => on c.owner && decide (k ∈ c.devices))

/-- The chain shown, kept when newer: of an account the users log lists as a guest. -/
def shown (held : List Chain) (guests : List Owner) (c : Chain) : List Chain :=
  if c.owner ∈ guests ∧ newer held c = true then put held c else held

/-- Key `k` (proved by the relay's handshake) shows chain `c`. -/
def admit (s : St) (guests : List Owner) (on : Owner → Bool) (k : Key) (c : Chain) : St × Bool :=
  let held := shown s.held guests c
  if c.owner ∈ guests ∧ serves held on k = true then ({ held := held, live := k :: s.live }, true)
  else ({ s with held := held }, false)

/-- The sweep: every live key the records do not serve now closed. -/
def sweep (s : St) (on : Owner → Bool) : St := { s with live := s.live.filter (serves s.held on) }

theorem serves_iff (held : List Chain) (on : Owner → Bool) (k : Key) :
    serves held on k = true ↔ ∃ c ∈ held, on c.owner = true ∧ k ∈ c.devices := by
  simp [serves, List.any_eq_true]

/-- Admitted only under a chain held then that lists the key, of an account on a server. -/
theorem admitted_served (s : St) (guests : List Owner) (on : Owner → Bool) (k : Key) (c : Chain)
    (h : (admit s guests on k c).2 = true) :
    c.owner ∈ guests ∧ ∃ d ∈ (admit s guests on k c).1.held, on d.owner = true ∧ k ∈ d.devices := by
  unfold admit at h ⊢
  simp only at h ⊢
  split at h
  · next hg =>
    rw [ite_eq_left hg]
    exact ⟨hg.1, (serves_iff _ _ _).mp hg.2⟩
  · simp at h

/-- With no account on any server (each grant gone, or none held) nobody is admitted. -/
theorem ungranted_refused (s : St) (guests : List Owner) (on : Owner → Bool) (k : Key) (c : Chain)
    (h : ∀ d ∈ shown s.held guests c, k ∈ d.devices → on d.owner = false) :
    (admit s guests on k c).2 = false := by
  cases hr : (admit s guests on k c).2 with
  | false => rfl
  | true =>
    obtain ⟨_, d, hd, ho, hk⟩ := admitted_served s guests on k c hr
    have hd' : d ∈ shown s.held guests c := by
      revert hd; unfold admit; simp only; split <;> exact id
    rw [h d hd' hk] at ho
    exact absurd ho (by simp)

/-- A device that no chain held lists, and the chain shown leaves out or is not
    newer, is refused: an older chain of its own is no way back in. -/
theorem left_out_refused (s : St) (guests : List Owner) (on : Owner → Bool) (k : Key) (c : Chain)
    (hh : ∀ d ∈ s.held, k ∉ d.devices) (hc : k ∉ c.devices ∨ newer s.held c = false) :
    (admit s guests on k c).2 = false := by
  apply ungranted_refused
  intro d hd hk
  exfalso
  unfold shown at hd
  split at hd
  · next hn =>
    simp only [put, List.mem_cons, List.mem_filter] at hd
    rcases hd with rfl | hd
    · rcases hc with hc | hc
      · exact hc hk
      · rw [hn.2] at hc; exact absurd hc (by simp)
    · exact hh d hd.1 hk
  · exact hh d hd hk

/-- After a sweep, every live guest is one the records serve now. -/
theorem sweep_served (s : St) (on : Owner → Bool) :
    ∀ k ∈ (sweep s on).live, ∃ c ∈ (sweep s on).held, on c.owner = true ∧ k ∈ c.devices := by
  intro k hk
  simp only [sweep, List.mem_filter] at hk
  exact (serves_iff _ _ _).mp hk.2

end Transport.RelayGuests
