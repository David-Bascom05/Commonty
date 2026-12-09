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
