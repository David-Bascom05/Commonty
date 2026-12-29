import Std
set_option autoImplicit false
set_option relaxedAutoImplicit false
/-!
The private network's admission rule (docs/design/compute.md, Networking;
`core/network`, `rules::admit` and `records::networks`). A network is its
nodes, each carried by one transport key, with one address and a role. A
packet from key `k` with source `s` and destination `d` is taken only when
`k` carries the node at `s`, and that node may reach the node at `d`: on a
member's or an organisation's network any other node, on a game server's
network the server (the hub) and its players (spokes), each player reaching
the server and nobody else. A guest's packet goes only to a port the server's
box holds open for guests, and one to a guest only comes from such a port
(`rules::guest_may`).

The game server's network is made from the people the users log lists now:
a member joins when invited, a guest only while the ledger grants it this
server. Proved here: nothing is taken from a key that carries no node (a
stranger); the source is always the sender's own node; a player reaches only
the server and only the server reaches a player; and a person the users log
dropped, or a guest whose grant was revoked, carries no node, so nothing of
theirs is taken. A guest is heard only on its way to an open port of the
server, and none is open while the box has not been told.
-/
namespace Network.Admission

abbrev Key := Nat
abbrev Addr := Nat

inductive Role where
  | full
  | hub
  | spoke
  | guest
  deriving DecidableEq

structure Node where
  carrier : Key
  addr : Addr
  role : Role
  deriving DecidableEq

def lookup (n : List Node) (ip : Addr) : Option Node := n.find? (fun x => x.addr == ip)

def may (a b : Node) : Bool :=
  match a.role, b.role with
  | .spoke, .hub => true
  | .guest, .hub => true
  | .hub, .spoke => true
  | .hub, .guest => true
  | .spoke, _ => false
  | .guest, _ => false
  | _, .spoke => false
  | _, .guest => false
  | _, _ => true

def admit (n : List Node) (k : Key) (s d : Addr) : Option (Node × Node) :=
  match lookup n s, lookup n d with
  | some a, some b => if a.carrier = k ∧ may a b = true ∧ s ≠ d then some (a, b) else none
  | _, _ => none

theorem lookup_mem {n : List Node} {ip : Addr} {x : Node} (h : lookup n ip = some x) :
    x ∈ n ∧ x.addr = ip := by
  unfold lookup at h
  refine ⟨List.mem_of_find?_eq_some h, ?_⟩
  have := List.find?_some h
  simpa using this

theorem admitted {n : List Node} {k : Key} {s d : Addr} {a b : Node}
    (h : admit n k s d = some (a, b)) :
    a ∈ n ∧ b ∈ n ∧ a.carrier = k ∧ a.addr = s ∧ b.addr = d ∧ may a b = true := by
  unfold admit at h
  cases ha : lookup n s with
  | none => simp [ha] at h
  | some x =>
    cases hb : lookup n d with
    | none => simp [ha, hb] at h
    | some y =>
      simp only [ha, hb] at h
      split at h
      · rename_i c
        simp only [Option.some.injEq, Prod.mk.injEq] at h
        obtain ⟨rfl, rfl⟩ := h
        exact ⟨(lookup_mem ha).1, (lookup_mem hb).1, c.1, (lookup_mem ha).2, (lookup_mem hb).2, c.2.1⟩
      · simp at h

/-- A key that carries no node is never heard. -/
theorem stranger_never {n : List Node} {k : Key} (h : ∀ x ∈ n, x.carrier ≠ k) (s d : Addr) :
    admit n k s d = none := by
  cases e : admit n k s d with
  | none => rfl
  | some p =>
    obtain ⟨a, b⟩ := p
    have := admitted e
    exact absurd this.2.2.1 (h a this.1)

/-- A player is heard only on its way to the server, and only the server reaches a player. -/
theorem spoke_hub {n : List Node} {k : Key} {s d : Addr} {a b : Node}
    (h : admit n k s d = some (a, b)) :
    (a.role = .spoke → b.role = .hub) ∧ (b.role = .spoke → a.role = .hub) := by
  have m := (admitted h).2.2.2.2.2
  unfold may at m
  constructor <;> intro r <;> cases ha : a.role <;> cases hb : b.role <;> simp_all

/-- The same of a guest. -/
theorem guest_hub {n : List Node} {k : Key} {s d : Addr} {a b : Node}
    (h : admit n k s d = some (a, b)) :
    (a.role = .guest → b.role = .hub) ∧ (b.role = .guest → a.role = .hub) := by
  have m := (admitted h).2.2.2.2.2
  unfold may at m
  constructor <;> intro r <;> cases ha : a.role <;> cases hb : b.role <;> simp_all

/-- TCP or UDP, and a port. -/
abbrev Port := Bool × Nat

/-- What the box adds for a guest: `opened` is what it was told of each server
    (nothing, until it is). -/
def portsAllow (opened : Addr → List Port) (a b : Node) (sport dport : Port) : Bool :=
  if a.role = .guest then decide (dport ∈ opened b.addr)
  else if b.role = .guest then decide (sport ∈ opened a.addr)
  else true

def admitPorts (n : List Node) (opened : Addr → List Port) (k : Key) (s d : Addr) (sport dport : Port) :
    Option (Node × Node) :=
  match admit n k s d with
  | some (a, b) => if portsAllow opened a b sport dport = true then some (a, b) else none
  | none => none

theorem admitPorts_admit {n : List Node} {opened : Addr → List Port} {k : Key} {s d : Addr}
    {sp dp : Port} {a b : Node} (h : admitPorts n opened k s d sp dp = some (a, b)) :
    admit n k s d = some (a, b) ∧ portsAllow opened a b sp dp = true := by
  unfold admitPorts at h
  split at h
  · rename_i x y e
    split at h
    · rename_i p
      simp only [Option.some.injEq, Prod.mk.injEq] at h
      obtain ⟨rfl, rfl⟩ := h
      exact ⟨e, p⟩
    · simp at h
  · simp at h

/-- A guest's packet is taken only to an open port of the server. -/
theorem guest_open_only {n : List Node} {opened : Addr → List Port} {k : Key} {s d : Addr}
    {sp dp : Port} {a b : Node} (h : admitPorts n opened k s d sp dp = some (a, b))
    (g : a.role = .guest) : b.role = .hub ∧ dp ∈ opened d := by
  obtain ⟨e, p⟩ := admitPorts_admit h
  refine ⟨(guest_hub e).1 g, ?_⟩
  have hd := (admitted e).2.2.2.2.1
  simpa [portsAllow, g, hd] using p

/-- And the server opens nothing at a guest: what reaches one is an answer
    from an open port. -/
theorem to_guest_answers_only {n : List Node} {opened : Addr → List Port} {k : Key} {s d : Addr}
    {sp dp : Port} {a b : Node} (h : admitPorts n opened k s d sp dp = some (a, b))
    (g : b.role = .guest) : a.role = .hub ∧ sp ∈ opened s := by
  obtain ⟨e, p⟩ := admitPorts_admit h
  have ha := (guest_hub e).2 g
  refine ⟨ha, ?_⟩
  have hs := (admitted e).2.2.2.1
  simpa [portsAllow, g, ha, hs] using p

/-- Nothing of a guest's is taken by a server whose ports are not told. -/
theorem untold_closed {n : List Node} {opened : Addr → List Port} {k : Key} {s d : Addr}
    {sp dp : Port} {a b : Node} (none : opened d = [])
    (h : admitPorts n opened k s d sp dp = some (a, b)) : a.role ≠ .guest := by
  intro g
  have := (guest_open_only h g).2
  simp [none] at this

structure Person where
  account : Nat
  guest : Bool
  devices : List Key

/-- Who joins a game server's network: invited members, guests the ledger grants it. -/
def joins (invited granted : Nat → Bool) (p : Person) : Bool :=
  if p.guest then granted p.account else invited p.account

def gameNet (server : Node) (addrOf : Key → Addr) (people : List Person) (invited granted : Nat → Bool) :
    List Node :=
  server :: ((people.filter (joins invited granted)).flatMap
    (fun p => p.devices.map (fun d => ⟨d, addrOf d, if p.guest then .guest else .spoke⟩)))

theorem carried_by {server : Node} {addrOf : Key → Addr} {people : List Person}
    {invited granted : Nat → Bool} {x : Node}
    (h : x ∈ gameNet server addrOf people invited granted) :
    x = server ∨ ∃ p ∈ people, joins invited granted p = true ∧ x.carrier ∈ p.devices := by
  unfold gameNet at h
  rcases List.mem_cons.mp h with h | h
  · exact Or.inl h
  · right
    obtain ⟨p, hp, hx⟩ := List.mem_flatMap.mp h
    obtain ⟨d, hd, rfl⟩ := List.mem_map.mp hx
    exact ⟨p, (List.mem_filter.mp hp).1, (List.mem_filter.mp hp).2, hd⟩

/-- Someone the users log dropped is never heard on the network made after. -/
theorem removed_refused {server : Node} {addrOf : Key → Addr} {people : List Person}
    {invited granted : Nat → Bool} {k : Key}
    (gone : ∀ p ∈ people, k ∉ p.devices) (notServer : server.carrier ≠ k) (s d : Addr) :
    admit (gameNet server addrOf people invited granted) k s d = none := by
  apply stranger_never
  intro x hx
  rcases carried_by hx with rfl | ⟨p, hp, _, hk⟩
  · exact notServer
  · intro e
    exact gone p hp (e ▸ hk)

/-- A guest whose grant was revoked is never heard on the server's network (its
devices are its own: no other person lists them). -/
theorem revoked_refused {server : Node} {addrOf : Key → Addr} {people : List Person}
    {invited granted : Nat → Bool} {g : Person} {k : Key}
    (guest : g.guest = true) (revoked : granted g.account = false) (dev : k ∈ g.devices)
    (own : ∀ p ∈ people, k ∈ p.devices → p = g) (notServer : server.carrier ≠ k) (s d : Addr) :
    admit (gameNet server addrOf people invited granted) k s d = none := by
  apply stranger_never
  intro x hx
  rcases carried_by hx with rfl | ⟨p, hp, hj, hk⟩
  · exact notServer
  · intro e
    have := own p hp (e ▸ hk)
    subst this
    simp [joins, guest, revoked] at hj

end Network.Admission
