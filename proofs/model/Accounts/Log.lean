import Accounts.Names

/-!
accounts.md "What is proved", items 1 and 3, and the log's limits: the names log as a state
machine, as `accounts-core`'s `log::apply` runs it.

Adversary. Anyone may submit any message, and the Worker decides which messages reach the
log, in what order, how often and with what time stamp: a run is *any* list of messages. The
only thing nobody can do is sign for a key they do not hold; that is the hypothesis
`Unforged` (the signature scheme is unforgeable), stated about the signed part of a message
(signer, sequence number, action). The time stamp is the Worker's and is not signed.

* `names_unique`: in every state any run reaches, no two accounts hold one name (current or
  earlier), every name held stands (`StandingName`; new ones are `ValidName` at admission,
  `Admit`), keys are distinct; item 1.
* `names_at_most_six`, `requests_at_most_five`: an account holds at most 6 names (its name
  and at most 5 earlier ones) and a member has at most 5 open invite requests, in every state.
* `holds_signed`, `worker_cannot_give_name`: an account holds a name only if its own key
  signed a claim or rename of exactly that name; item 3 ("a Worker that lies can never give a
  name to another key").
* `run_frame`: an account whose key signed nothing that was applied keeps its names, and its
  admin flag changes only by the owner's approval; item 3.
* `applied_once`: whatever the adversary replays, each signed message takes effect at most
  once (per key, applied sequence numbers strictly increase); item 3, "old messages replayed".
* `admin_needs_owner`: an account is admin only if it is the first account (the fleet's
  owner, or the fleet's key itself had it claimed first) or the owner signed its approval.
* `owner_is_first`: the owner is the fleet's key until the first claim, then the first
  account, for good. `first_invites`: before any account at most one invite is open (a new
  one replaces the last; only the fleet's key invites then), and the first claim leaves none
  open, so no first invite outlives the first account.
-/

set_option linter.unusedSectionVars false
-- each case of an action is reduced the same way; some need it, some do not
set_option linter.unusedTactic false

namespace Accounts.Log

def maxOld : ℕ := 5
def maxOpen : ℕ := 5
def gap : ℕ := 30 * 24 * 60 * 60
def day : ℕ := 24 * 60 * 60

inductive Action (Key : Type) where
  | claim (n : List ℕ)
  | rename (n : List ℕ)
  | invite (k : Key)
  | request (k : Key)
  | propose (k : Key)
  | approve (k : Key)
  | decline (k : Key)
  /-- the signer's account signed in: what organisations count as active -/
  | heartbeat
  deriving DecidableEq

structure Msg (Key : Type) where
  signer : Key
  seq : ℕ
  action : Action Key
  /-- the Worker's time stamp: not signed -/
  time : ℕ

/-- What the signature covers. -/
def Msg.signed {Key : Type} (m : Msg Key) : Key × ℕ × Action Key := (m.signer, m.seq, m.action)

structure Account (Key : Type) where
  key : Key
  name : List ℕ
  old : List (List ℕ)
  admin : Bool
  renamedAt : ℕ
  /-- log time of the claim or the latest heartbeat -/
  seen : ℕ

def Account.Holds {Key : Type} (a : Account Key) (n : List ℕ) : Prop := n = a.name ∨ n ∈ a.old

structure State (Key : Type) where
  /-- the fleet's key until the first claim, the first account from then on -/
  owner : Key
  accounts : List (Account Key)
  invited : List Key
  /-- (who asked, whom to invite) -/
  requests : List (Key × Key)
  proposed : List Key
  last : Key → ℕ
  now : ℕ

variable {Key : Type} [DecidableEq Key]

open Classical

def init (owner : Key) : State Key := ⟨owner, [], [], [], [], fun _ => 0, 0⟩

def HasAccount (s : State Key) (k : Key) : Prop := ∃ a ∈ s.accounts, a.key = k
def Held (s : State Key) (n : List ℕ) : Prop := ∃ a ∈ s.accounts, a.Holds n
def IsAdmin (s : State Key) (k : Key) : Prop :=
  k = s.owner ∨ ∃ a ∈ s.accounts, a.key = k ∧ a.admin = true
def openRequests (s : State Key) (k : Key) : ℕ := (s.requests.filter fun r => r.1 = k).length

def RenameOK (a : Account Key) (t : ℕ) : Prop :=
  a.old.length < maxOld ∧ (a.old = [] ∨ a.renamedAt + gap ≤ t)

def ActionOK (s : State Key) (m : Msg Key) : Action Key → Prop
  | .claim n => StandingName n ∧ ¬ HasAccount s m.signer ∧
      (m.signer = s.owner ∨ m.signer ∈ s.invited) ∧ ¬ Held s n
  | .rename n => StandingName n ∧ (∃ a ∈ s.accounts, a.key = m.signer ∧ n ≠ a.name ∧
      RenameOK a m.time) ∧ ∀ b ∈ s.accounts, b.Holds n → b.key = m.signer
  | .invite k => IsAdmin s m.signer ∧ ¬ HasAccount s k ∧ k ∉ s.invited
  | .request k => HasAccount s m.signer ∧ ¬ HasAccount s k ∧ k ∉ s.invited ∧
      (∀ r ∈ s.requests, r.2 ≠ k) ∧ openRequests s m.signer < maxOpen
  | .propose k => IsAdmin s m.signer ∧ (∃ a ∈ s.accounts, a.key = k ∧ a.admin = false) ∧
      k ∉ s.proposed
  | .approve k => m.signer = s.owner ∧ (∃ a ∈ s.accounts, a.key = k ∧ a.admin = false) ∧
      k ∈ s.proposed
  | .decline k => IsAdmin s m.signer ∧ ∃ r ∈ s.requests, r.2 = k
  | .heartbeat => ∃ a ∈ s.accounts, a.key = m.signer ∧ a.seen + day ≤ m.time

/-- `log::check`: fresh sequence number, time not going back, then the action's rules. -/
def Allowed (s : State Key) (m : Msg Key) : Prop :=
  s.last m.signer < m.seq ∧ s.now ≤ m.time ∧ ActionOK s m m.action

/-- A new message's name meets today's rule (`log::fresh`). Replay asks only `Allowed`, whose
names need only stand, so a log written under an older rule still replays. -/
def Fresh (m : Msg Key) : Prop :=
  match m.action with
  | .claim n => ValidName n
  | .rename n => ValidName n
  | _ => True

/-- What the Worker adds (`log::admit`): fresh, and allowed. -/
def Admit (s : State Key) (m : Msg Key) : Prop := Fresh m ∧ Allowed s m

/-- The owner after a claim: the claimer when it is the first account. -/
def claimOwner (s : State Key) (m : Msg Key) : Key := if s.accounts = [] then m.signer else s.owner

/-- The invites a claim or an invite keeps: none before the first account. -/
def keptInvites (s : State Key) : List Key := if s.accounts = [] then [] else s.invited

def renameAcc (k : Key) (n : List ℕ) (t : ℕ) (a : Account Key) : Account Key :=
  if a.key = k then { a with name := n, old := a.old ++ [a.name], renamedAt := t } else a

def approveAcc (k : Key) (a : Account Key) : Account Key :=
  if a.key = k then { a with admin := true } else a

def seeAcc (k : Key) (t : ℕ) (a : Account Key) : Account Key :=
  if a.key = k then { a with seen := t } else a

def accountsAfter (s : State Key) (m : Msg Key) : List (Account Key) :=
  match m.action with
  | .claim n => s.accounts ++ [⟨m.signer, n, [], decide (claimOwner s m = m.signer), 0, m.time⟩]
  | .heartbeat => s.accounts.map (seeAcc m.signer m.time)
  | .rename n => s.accounts.map (renameAcc m.signer n m.time)
  | .approve k => s.accounts.map (approveAcc k)
  | _ => s.accounts

def requestsAfter (s : State Key) (m : Msg Key) : List (Key × Key) :=
  match m.action with
  | .invite k => s.requests.filter fun r => r.2 ≠ k
  | .decline k => s.requests.filter fun r => r.2 ≠ k
  | .request k => s.requests ++ [(m.signer, k)]
  | _ => s.requests

/-- `log::effect` and the counter and clock updates of `log::apply`. -/
def effect (s : State Key) (m : Msg Key) : State Key where
  owner := match m.action with
    | .claim _ => claimOwner s m
    | _ => s.owner
  accounts := accountsAfter s m
  invited := match m.action with
    | .invite k => keptInvites s ++ [k]
    | .claim _ => keptInvites s
    | _ => s.invited
  requests := requestsAfter s m
  proposed := match m.action with
    | .propose k => s.proposed ++ [k]
    | _ => s.proposed
  last := Function.update s.last m.signer m.seq
  now := m.time

/-- `log::apply`: a refused message changes nothing. -/
noncomputable def step (s : State Key) (m : Msg Key) : State Key :=
  if Allowed s m then effect s m else s

noncomputable def run (s : State Key) (ms : List (Msg Key)) : State Key := ms.foldl step s

/-- The messages a run takes in, in order. -/
noncomputable def applied : State Key → List (Msg Key) → List (Msg Key)
  | _, [] => []
  | s, m :: ms => (if Allowed s m then [m] else []) ++ applied (step s m) ms

/-- Unforgeable signatures: every message signed by an honest key is one that key signed. -/
def Unforged (honest : Key → Prop) (issued : Set (Key × ℕ × Action Key))
    (ms : List (Msg Key)) : Prop :=
  ∀ m ∈ ms, honest m.signer → m.signed ∈ issued

/-! ## Basic facts about one step -/

theorem accountsAfter_ne_nil {s : State Key} {m : Msg Key} (h : s.accounts ≠ []) :
    accountsAfter s m ≠ [] := by
  unfold accountsAfter; split <;> simp [h]

theorem step_accounts_ne_nil {s : State Key} {m : Msg Key} (h : s.accounts ≠ []) :
    (step s m).accounts ≠ [] := by
  unfold step; split
  · exact accountsAfter_ne_nil h
  · exact h

/-- Once there is an account, the owner never moves. -/
theorem step_owner {s : State Key} (m : Msg Key) (h : s.accounts ≠ []) :
    (step s m).owner = s.owner := by
  unfold step; split
  · simp only [effect]; split <;> simp [claimOwner, h]
  · rfl

theorem step_accounts (s : State Key) (m : Msg Key) :
    (step s m).accounts = if Allowed s m then accountsAfter s m else s.accounts := by
  unfold step; split <;> rfl

theorem step_requests (s : State Key) (m : Msg Key) :
    (step s m).requests = if Allowed s m then requestsAfter s m else s.requests := by
  unfold step; split <;> rfl

theorem step_last_le (s : State Key) (m : Msg Key) (k : Key) :
    s.last k ≤ (step s m).last k := by
  unfold step; split
  · rename_i h
    simp only [effect, Function.update]
    split
    · subst_vars; exact h.1.le
    · exact le_rfl
  · exact le_rfl

theorem step_last_self (s : State Key) (m : Msg Key) (h : Allowed s m) :
    (step s m).last m.signer = m.seq := by
  simp [step, h, effect]

theorem renameAcc_key (k : Key) (n : List ℕ) (t : ℕ) (a : Account Key) :
    (renameAcc k n t a).key = a.key := by
  unfold renameAcc; split <;> rfl

theorem approveAcc_key (k : Key) (a : Account Key) : (approveAcc k a).key = a.key := by
  unfold approveAcc; split <;> rfl

theorem renameAcc_holds {k : Key} {n x : List ℕ} {t : ℕ} {a : Account Key}
    (h : (renameAcc k n t a).Holds x) : (a.key = k ∧ x = n) ∨ a.Holds x := by
  unfold renameAcc at h; split at h
  · rename_i hk
    rcases h with h | h
    · exact Or.inl ⟨hk, h⟩
    · simp only [List.mem_append, List.mem_singleton] at h
      rcases h with h | h
      · exact Or.inr (Or.inr h)
      · exact Or.inr (Or.inl h)
  · exact Or.inr h

theorem approveAcc_holds {k : Key} {x : List ℕ} {a : Account Key} :
    (approveAcc k a).Holds x ↔ a.Holds x := by
  unfold approveAcc; split <;> rfl

theorem seeAcc_key (k : Key) (t : ℕ) (a : Account Key) : (seeAcc k t a).key = a.key := by
  unfold seeAcc; split <;> rfl

theorem seeAcc_holds {k : Key} {t : ℕ} {x : List ℕ} {a : Account Key} :
    (seeAcc k t a).Holds x ↔ a.Holds x := by
  unfold seeAcc; split <;> rfl

/-- Distinct keys make an account the only one with its key. -/
theorem key_unique {l : List (Account Key)} {R : Account Key → Account Key → Prop}
    (hp : l.Pairwise fun a b => a.key ≠ b.key ∧ R a b) {a b : Account Key}
    (ha : a ∈ l) (hb : b ∈ l) (hk : a.key = b.key) : a = b := by
  induction l with
  | nil => simp at ha
  | cons c l ih =>
    rw [List.pairwise_cons] at hp
    simp only [List.mem_cons] at ha hb
    rcases ha with rfl | ha <;> rcases hb with rfl | hb
    · rfl
    · exact absurd hk (hp.1 b hb).1
    · exact absurd hk.symm (hp.1 a ha).1
    · exact ih hp.2 ha hb

/-! ## Item 1 and the limits: the invariant -/

def Inv (s : State Key) : Prop :=
  s.accounts.Pairwise (fun a b => a.key ≠ b.key ∧ ∀ n, a.Holds n → ¬ b.Holds n) ∧
  (∀ a ∈ s.accounts, (∀ n, a.Holds n → StandingName n) ∧ a.old.length ≤ maxOld) ∧
  (∀ k, openRequests s k ≤ maxOpen)

theorem inv_init (o : Key) : Inv (init o) := by
  refine ⟨List.Pairwise.nil, by simp [init], fun k => by simp [init, openRequests, maxOpen]⟩

theorem filter_filter_le (l : List (Key × Key)) (p q : Key × Key → Bool) :
    ((l.filter p).filter q).length ≤ (l.filter q).length :=
  ((List.filter_sublist).filter q).length_le

theorem accountsAfter_inv {s : State Key} {m : Msg Key} (hi : Inv s) (h : Allowed s m) :
    (accountsAfter s m).Pairwise (fun a b => a.key ≠ b.key ∧ ∀ n, a.Holds n → ¬ b.Holds n) ∧
    ∀ a ∈ accountsAfter s m, (∀ n, a.Holds n → StandingName n) ∧ a.old.length ≤ maxOld := by
  obtain ⟨hp, hv, -⟩ := hi
  obtain ⟨-, -, ha⟩ := h
  unfold accountsAfter
  cases hm : m.action with
  | claim n =>
    try dsimp only at *
    rw [hm] at ha
    obtain ⟨hn, hno, -, hfree⟩ := ha
    refine ⟨List.pairwise_append.2 ⟨hp, List.pairwise_singleton _ _, ?_⟩, ?_⟩
    · intro a hA b hB
      simp only [List.mem_singleton] at hB; subst hB
      refine ⟨fun hk => hno ⟨a, hA, hk⟩, fun x hx hb => ?_⟩
      rcases hb with hb | hb
      · exact hfree ⟨a, hA, by simpa [hb] using hx⟩
      · simp at hb
    · intro a hA
      simp only [List.mem_append, List.mem_singleton] at hA
      rcases hA with hA | rfl
      · exact hv a hA
      · refine ⟨fun x hx => ?_, by simp [maxOld]⟩
        rcases hx with rfl | hx
        · exact hn
        · simp at hx
  | rename n =>
    try dsimp only at *
    rw [hm] at ha
    obtain ⟨hn, ⟨w, hw, hwk, -, hok⟩, hown⟩ := ha
    refine ⟨?_, ?_⟩
    · rw [List.pairwise_map]
      refine hp.imp_of_mem fun {a b} hA hB ⟨hk, hab⟩ => ?_
      refine ⟨by rwa [renameAcc_key, renameAcc_key], fun x hx hy => ?_⟩
      rcases renameAcc_holds hx with ⟨hak, rfl⟩ | hx <;>
        rcases renameAcc_holds hy with ⟨hbk, hxn⟩ | hy
      · exact hk (hak.trans hbk.symm)
      · exact hk (hak.trans (hown b hB hy).symm)
      · exact hk ((hown a hA (hxn ▸ hx)).trans hbk.symm)
      · exact hab x hx hy
    · intro a' ha'
      obtain ⟨a, hA, rfl⟩ := List.mem_map.1 ha'
      unfold renameAcc
      split
      · rename_i hak
        have := key_unique hp hA hw (hak.trans hwk.symm); subst this
        refine ⟨fun x hx => ?_, ?_⟩
        · rcases hx with rfl | hx
          · exact hn
          · simp only [List.mem_append, List.mem_singleton] at hx
            rcases hx with hx | rfl
            · exact (hv a hA).1 x (Or.inr hx)
            · exact (hv a hA).1 _ (Or.inl rfl)
        · simp only [List.length_append, List.length_singleton]; exact hok.1
      · exact hv a hA
  | approve k =>
    try dsimp only at *
    refine ⟨?_, ?_⟩
    · rw [List.pairwise_map]
      refine hp.imp fun {a b} ⟨hk, hab⟩ => ⟨by rwa [approveAcc_key, approveAcc_key],
        fun x hx hy => hab x (approveAcc_holds.1 hx) (approveAcc_holds.1 hy)⟩
    · intro a' ha'
      obtain ⟨a, hA, rfl⟩ := List.mem_map.1 ha'
      refine ⟨fun x hx => (hv a hA).1 x (approveAcc_holds.1 hx), ?_⟩
      unfold approveAcc; split
      · exact (hv a hA).2
      · exact (hv a hA).2
  | invite k => (try dsimp only at *); exact ⟨hp, hv⟩
  | request k => (try dsimp only at *); exact ⟨hp, hv⟩
  | propose k => (try dsimp only at *); exact ⟨hp, hv⟩
  | decline k => (try dsimp only at *); exact ⟨hp, hv⟩
  | heartbeat =>
    try dsimp only at *
    refine ⟨?_, ?_⟩
    · rw [List.pairwise_map]
      refine hp.imp fun {a b} ⟨hk, hab⟩ => ⟨by rwa [seeAcc_key, seeAcc_key],
        fun x hx hy => hab x (seeAcc_holds.1 hx) (seeAcc_holds.1 hy)⟩
    · intro a' ha'
      obtain ⟨a, hA, rfl⟩ := List.mem_map.1 ha'
      refine ⟨fun x hx => (hv a hA).1 x (seeAcc_holds.1 hx), ?_⟩
      unfold seeAcc; split
      · exact (hv a hA).2
      · exact (hv a hA).2

theorem requestsAfter_inv {s : State Key} {m : Msg Key} (hi : Inv s) (h : Allowed s m) (k : Key) :
    ((requestsAfter s m).filter fun r => r.1 = k).length ≤ maxOpen := by
  have hr := hi.2.2 k
  unfold openRequests at hr
  obtain ⟨-, -, ha⟩ := h
  unfold requestsAfter
  cases hm : m.action with
  | invite j => (try dsimp only at *); exact (filter_filter_le _ _ _).trans hr
  | decline j => (try dsimp only at *); exact (filter_filter_le _ _ _).trans hr
  | request j =>
    try dsimp only at *
    rw [hm] at ha
    obtain ⟨-, -, -, -, hlt⟩ := ha
    unfold openRequests at hlt
    rw [List.filter_append, List.length_append]
    by_cases hk : m.signer = k
    · subst hk; simp; omega
    · simp [hk]; exact hr
  | claim n => (try dsimp only at *); exact hr
  | rename n => (try dsimp only at *); exact hr
  | heartbeat => (try dsimp only at *); exact hr
  | propose j => (try dsimp only at *); exact hr
  | approve j => (try dsimp only at *); exact hr

theorem step_inv {s : State Key} (hi : Inv s) (m : Msg Key) : Inv (step s m) := by
  by_cases h : Allowed s m
  · obtain ⟨hp, hv⟩ := accountsAfter_inv hi h
    refine ⟨?_, ?_, fun k => ?_⟩
    · rw [step_accounts]; simp only [h, ↓reduceIte]; exact hp
    · rw [step_accounts]; simp only [h, ↓reduceIte]; exact hv
    · unfold openRequests; rw [step_requests]; simp only [h, ↓reduceIte]
      exact requestsAfter_inv hi h k
  · simp only [step, h, ↓reduceIte]; exact hi

theorem run_inv {s : State Key} (hi : Inv s) (ms : List (Msg Key)) : Inv (run s ms) := by
  induction ms generalizing s with
  | nil => exact hi
  | cons m ms ih => exact ih (step_inv hi m)

/-- Item 1: whatever messages arrive, in whatever order, no two accounts hold one name. -/
theorem names_unique (o : Key) (ms : List (Msg Key)) :
    let s := run (init o) ms
    ∀ i j (hi : i < s.accounts.length) (hj : j < s.accounts.length), i ≠ j →
      ∀ n, ¬ (s.accounts[i].Holds n ∧ s.accounts[j].Holds n) := by
  intro s i j hi hj hij n ⟨ha, hb⟩
  have hp := (run_inv (inv_init o) ms).1
  rw [List.pairwise_iff_getElem] at hp
  rcases Nat.lt_or_gt_of_ne hij with h | h
  · exact (hp i j hi hj h).2 n ha hb
  · exact (hp j i hj hi h).2 n hb ha

theorem names_valid (o : Key) (ms : List (Msg Key)) :
    ∀ a ∈ (run (init o) ms).accounts, ∀ n, a.Holds n → StandingName n :=
  fun a ha => ((run_inv (inv_init o) ms).2.1 a ha).1

/-- The squatting limit: an account holds at most 6 names. -/
theorem names_at_most_six (o : Key) (ms : List (Msg Key)) :
    ∀ a ∈ (run (init o) ms).accounts, (a.name :: a.old).length ≤ 6 := by
  intro a ha
  have := ((run_inv (inv_init o) ms).2.1 a ha).2
  simp only [List.length_cons, maxOld] at *; omega

/-- A member has at most 5 open invite requests. -/
theorem requests_at_most_five (o : Key) (ms : List (Msg Key)) (k : Key) :
    openRequests (run (init o) ms) k ≤ 5 :=
  (run_inv (inv_init o) ms).2.2 k

/-! ## Item 3: only an account's own key changes it -/

theorem step_holds {s : State Key} {m : Msg Key} {a' : Account Key}
    (ha : a' ∈ (step s m).accounts) {n : List ℕ} (hn : a'.Holds n) :
    (∃ a ∈ s.accounts, a.key = a'.key ∧ a.Holds n) ∨
      (Allowed s m ∧ m.signer = a'.key ∧ (m.action = .claim n ∨ m.action = .rename n)) := by
  rw [step_accounts] at ha
  split at ha
  · rename_i h
    unfold accountsAfter at ha
    cases hm : m.action with
    | claim x =>
      try dsimp only at *
      rw [hm] at ha
      simp only [List.mem_append, List.mem_singleton] at ha
      rcases ha with ha | rfl
      · exact Or.inl ⟨a', ha, rfl, hn⟩
      · rcases hn with rfl | hn
        · exact Or.inr ⟨h, rfl, Or.inl rfl⟩
        · simp at hn
    | rename x =>
      try dsimp only at *
      rw [hm] at ha
      obtain ⟨a, hA, rfl⟩ := List.mem_map.1 ha
      rcases renameAcc_holds hn with ⟨hk, rfl⟩ | hn
      · exact Or.inr ⟨h, by rw [renameAcc_key, hk], Or.inr rfl⟩
      · exact Or.inl ⟨a, hA, (renameAcc_key _ _ _ _).symm, hn⟩
    | approve k =>
      try dsimp only at *
      rw [hm] at ha
      obtain ⟨a, hA, rfl⟩ := List.mem_map.1 ha
      exact Or.inl ⟨a, hA, (approveAcc_key _ _).symm, approveAcc_holds.1 hn⟩
    | invite k => (try dsimp only at *); rw [hm] at ha; exact Or.inl ⟨a', ha, rfl, hn⟩
    | request k => (try dsimp only at *); rw [hm] at ha; exact Or.inl ⟨a', ha, rfl, hn⟩
    | propose k => (try dsimp only at *); rw [hm] at ha; exact Or.inl ⟨a', ha, rfl, hn⟩
    | decline k => (try dsimp only at *); rw [hm] at ha; exact Or.inl ⟨a', ha, rfl, hn⟩
    | heartbeat =>
      try dsimp only at *
      rw [hm] at ha
      obtain ⟨a, hA, rfl⟩ := List.mem_map.1 ha
      exact Or.inl ⟨a, hA, (seeAcc_key _ _ _).symm, seeAcc_holds.1 hn⟩
  · exact Or.inl ⟨a', ha, rfl, hn⟩

theorem mem_applied_cons {s : State Key} {m m' : Msg Key} {ms : List (Msg Key)}
    (h : m' ∈ applied (step s m) ms) : m' ∈ applied s (m :: ms) := by
  simp only [applied, List.mem_append]; exact Or.inr h

theorem self_mem_applied {s : State Key} {m : Msg Key} {ms : List (Msg Key)} (h : Allowed s m) :
    m ∈ applied s (m :: ms) := by
  simp [applied, h]

theorem applied_sublist (s : State Key) (ms : List (Msg Key)) : applied s ms ⊆ ms := by
  induction ms generalizing s with
  | nil => simp [applied]
  | cons m ms ih =>
    intro x hx
    simp only [applied, List.mem_append] at hx
    rcases hx with hx | hx
    · split at hx
      · simp only [List.mem_singleton] at hx; subst hx; exact List.mem_cons_self
      · simp at hx
    · exact List.mem_cons_of_mem _ (ih _ hx)

/-- Any name an account holds at the end it held at the start, or its own key signed a claim
or rename of that name, and that message was applied. -/
theorem holds_signed (s : State Key) (ms : List (Msg Key)) {a' : Account Key}
    (ha : a' ∈ (run s ms).accounts) {n : List ℕ} (hn : a'.Holds n) :
    (∃ a ∈ s.accounts, a.key = a'.key ∧ a.Holds n) ∨
      ∃ m ∈ applied s ms, m.signer = a'.key ∧ (m.action = .claim n ∨ m.action = .rename n) := by
  induction ms generalizing s with
  | nil => exact Or.inl ⟨a', ha, rfl, hn⟩
  | cons m ms ih =>
    rcases ih (step s m) ha with ⟨a, hA, hk, hh⟩ | ⟨m', hm', hk, hact⟩
    · rcases step_holds hA hh with ⟨a0, h0, hk0, hh0⟩ | ⟨hal, hs, hact⟩
      · exact Or.inl ⟨a0, h0, hk0.trans hk, hh0⟩
      · exact Or.inr ⟨m, self_mem_applied hal, hs.trans hk, hact⟩
    · exact Or.inr ⟨m', mem_applied_cons hm', hk, hact⟩

/-- Item 3, "a Worker that lies can never give a name to another key": from the empty log,
an honest key's account holds a name only if that key signed a claim or rename of it. -/
theorem worker_cannot_give_name (o : Key) (honest : Key → Prop)
    (issued : Set (Key × ℕ × Action Key)) (ms : List (Msg Key)) (hu : Unforged honest issued ms)
    {a : Account Key} (ha : a ∈ (run (init o) ms).accounts) (hh : honest a.key)
    {n : List ℕ} (hn : a.Holds n) :
    ∃ seq, (a.key, seq, Action.claim n) ∈ issued ∨ (a.key, seq, Action.rename n) ∈ issued := by
  rcases holds_signed (init o) ms ha hn with ⟨b, hb, -⟩ | ⟨m, hm, hk, hact⟩
  · simp [init] at hb
  · have hs := hu m (applied_sublist _ _ hm) (hk ▸ hh)
    refine ⟨m.seq, ?_⟩
    rcases hact with h | h
    · left; rw [← hk, ← h]; exact hs
    · right; rw [← hk, ← h]; exact hs

/-- One step leaves alone every account whose key did not sign it, except that the owner's
approval sets an admin flag. -/
theorem step_frame {s : State Key} {m : Msg Key} {a : Account Key}
    (ha : a ∈ s.accounts) (hk : m.signer ≠ a.key) :
    ∃ a' ∈ (step s m).accounts, a'.key = a.key ∧ a'.name = a.name ∧ a'.old = a.old ∧
      (a'.admin = a.admin ∨ (Allowed s m ∧ m.signer = s.owner ∧ m.action = .approve a.key)) := by
  rw [step_accounts]
  split
  · rename_i h
    unfold accountsAfter
    cases hm : m.action with
    | claim x => (try dsimp only at *); exact ⟨a, List.mem_append_left _ ha, rfl, rfl, rfl, Or.inl rfl⟩
    | rename x =>
      try dsimp only at *
      refine ⟨renameAcc m.signer x m.time a, List.mem_map_of_mem ha, renameAcc_key _ _ _ _, ?_⟩
      simp [renameAcc, Ne.symm hk]
    | approve k =>
      try dsimp only at *
      refine ⟨approveAcc k a, List.mem_map_of_mem ha, approveAcc_key _ _, ?_⟩
      unfold approveAcc; split
      · rename_i hak
        have h3 := h.2.2; rw [hm] at h3
        exact ⟨rfl, rfl, Or.inr ⟨h, h3.1, by rw [hak]⟩⟩
      · exact ⟨rfl, rfl, Or.inl rfl⟩
    | invite k => (try dsimp only at *); exact ⟨a, ha, rfl, rfl, rfl, Or.inl rfl⟩
    | request k => (try dsimp only at *); exact ⟨a, ha, rfl, rfl, rfl, Or.inl rfl⟩
    | propose k => (try dsimp only at *); exact ⟨a, ha, rfl, rfl, rfl, Or.inl rfl⟩
    | decline k => (try dsimp only at *); exact ⟨a, ha, rfl, rfl, rfl, Or.inl rfl⟩
    | heartbeat =>
      try dsimp only at *
      refine ⟨seeAcc m.signer m.time a, List.mem_map_of_mem ha, seeAcc_key _ _ _, ?_⟩
      unfold seeAcc; split <;> exact ⟨rfl, rfl, Or.inl rfl⟩
  · exact ⟨a, ha, rfl, rfl, rfl, Or.inl rfl⟩

/-- Item 3 over a whole run: an account none of whose signed messages was applied ends with
the same names it started with; its admin flag changes only by an applied owner approval. -/
theorem run_frame {s : State Key} (hi : Inv s) (ms : List (Msg Key)) {a : Account Key}
    (ha : a ∈ s.accounts) (hk : ∀ m ∈ applied s ms, m.signer ≠ a.key) :
    ∃ a' ∈ (run s ms).accounts, a'.key = a.key ∧ a'.name = a.name ∧ a'.old = a.old ∧
      (a'.admin = a.admin ∨
        ∃ m ∈ applied s ms, m.signer = s.owner ∧ m.action = .approve a.key) := by
  induction ms generalizing s a with
  | nil => exact ⟨a, ha, rfl, rfl, rfl, Or.inl rfl⟩
  | cons m ms ih =>
    have hk' : ∀ m' ∈ applied (step s m) ms, m'.signer ≠ a.key :=
      fun m' hm' => hk m' (mem_applied_cons hm')
    by_cases hal : Allowed s m
    · have hsk : m.signer ≠ a.key := hk m (self_mem_applied hal)
      obtain ⟨b, hb, hbk, hbn, hbo, hba⟩ := step_frame ha hsk
      obtain ⟨a', ha', hk2, hn2, ho2, hadm⟩ := ih (step_inv hi m) hb (hbk ▸ hk')
      refine ⟨a', ha', hk2.trans hbk, hn2.trans hbn, ho2.trans hbo, ?_⟩
      rcases hadm with hadm | ⟨m', hm', hs', ha'⟩
      · rcases hba with hba | ⟨-, hs, hact⟩
        · exact Or.inl (hadm.trans hba)
        · exact Or.inr ⟨m, self_mem_applied hal, hs, hact⟩
      · exact Or.inr ⟨m', mem_applied_cons hm', hs'.trans (step_owner m (List.ne_nil_of_mem ha)), hbk ▸ ha'⟩
    · have hs : step s m = s := by simp [step, hal]
      obtain ⟨a', ha', h1, h2, h3, hadm⟩ := ih (step_inv hi m) (by rw [hs]; exact ha) hk'
      refine ⟨a', ha', h1, h2, h3, ?_⟩
      rcases hadm with hadm | ⟨m', hm', hs', ha'⟩
      · exact Or.inl hadm
      · exact Or.inr ⟨m', mem_applied_cons hm', hs'.trans (step_owner m (List.ne_nil_of_mem ha)), ha'⟩

theorem step_admin {s : State Key} {m : Msg Key} {a' : Account Key}
    (ha : a' ∈ (step s m).accounts) (hadm : a'.admin = true) :
    (∃ a ∈ s.accounts, a.key = a'.key ∧ a.admin = true) ∨ a'.key = (step s m).owner ∨
      (Allowed s m ∧ m.signer = s.owner ∧ m.action = .approve a'.key) := by
  rw [step_accounts] at ha
  split at ha
  · rename_i h
    unfold accountsAfter at ha
    cases hm : m.action with
    | claim x =>
      try dsimp only at *
      rw [hm] at ha
      simp only [List.mem_append, List.mem_singleton] at ha
      rcases ha with ha | rfl
      · exact Or.inl ⟨a', ha, rfl, hadm⟩
      · simp only [decide_eq_true_eq] at hadm
        refine Or.inr (Or.inl ?_)
        simp only [step, h, if_true, effect, hm]; exact hadm.symm
    | rename x =>
      try dsimp only at *
      rw [hm] at ha
      obtain ⟨a, hA, rfl⟩ := List.mem_map.1 ha
      refine Or.inl ⟨a, hA, (renameAcc_key _ _ _ _).symm, ?_⟩
      unfold renameAcc at hadm; split at hadm <;> exact hadm
    | approve k =>
      try dsimp only at *
      rw [hm] at ha
      obtain ⟨a, hA, rfl⟩ := List.mem_map.1 ha
      unfold approveAcc at hadm ⊢
      split
      · rename_i hak
        have h3 := h.2.2; rw [hm] at h3
        exact Or.inr (Or.inr ⟨h, h3.1, by rw [hak]⟩)
      · simp only [‹¬ a.key = k›, ↓reduceIte] at hadm; exact Or.inl ⟨a, hA, rfl, hadm⟩
    | invite k => (try dsimp only at *); rw [hm] at ha; exact Or.inl ⟨a', ha, rfl, hadm⟩
    | request k => (try dsimp only at *); rw [hm] at ha; exact Or.inl ⟨a', ha, rfl, hadm⟩
    | propose k => (try dsimp only at *); rw [hm] at ha; exact Or.inl ⟨a', ha, rfl, hadm⟩
    | decline k => (try dsimp only at *); rw [hm] at ha; exact Or.inl ⟨a', ha, rfl, hadm⟩
    | heartbeat =>
      try dsimp only at *
      rw [hm] at ha
      obtain ⟨a, hA, rfl⟩ := List.mem_map.1 ha
      refine Or.inl ⟨a, hA, (seeAcc_key _ _ _).symm, ?_⟩
      unfold seeAcc at hadm; split at hadm <;> exact hadm
  · exact Or.inl ⟨a', ha, rfl, hadm⟩

/-- Once there is an account, no run moves the owner. -/
theorem run_owner {s : State Key} (ms : List (Msg Key)) (h : s.accounts ≠ []) :
    (run s ms).owner = s.owner := by
  induction ms generalizing s with
  | nil => rfl
  | cons m ms ih =>
    show (run (step s m) ms).owner = s.owner
    rw [ih (step_accounts_ne_nil h), step_owner m h]

/-- An approval is about an account, so there is one. -/
theorem approve_has_account {s : State Key} {m : Msg Key} {k : Key} (hal : Allowed s m)
    (hm : m.action = .approve k) : s.accounts ≠ [] := by
  have h3 := hal.2.2; rw [hm] at h3
  obtain ⟨a, ha, -⟩ := h3.2.1
  exact List.ne_nil_of_mem ha

/-- Only the fleet's owner makes admins: from the empty log, an admin account is the owner
(the first account) or the owner signed its approval. -/
theorem admin_needs_owner (o : Key) (ms : List (Msg Key)) {a : Account Key}
    (ha : a ∈ (run (init o) ms).accounts) (hadm : a.admin = true) :
    a.key = (run (init o) ms).owner ∨
      ∃ m ∈ applied (init o) ms, m.signer = (run (init o) ms).owner ∧ m.action = .approve a.key := by
  suffices ∀ (s : State Key), ∀ a ∈ (run s ms).accounts, a.admin = true →
      (∃ b ∈ s.accounts, b.key = a.key ∧ b.admin = true) ∨ a.key = (run s ms).owner ∨
        ∃ m ∈ applied s ms, m.signer = (run s ms).owner ∧ m.action = .approve a.key by
    rcases this (init o) a ha hadm with ⟨b, hb, -⟩ | h
    · simp [init] at hb
    · exact h
  clear ha hadm a
  induction ms with
  | nil => intro s a ha hadm; exact Or.inl ⟨a, ha, rfl, hadm⟩
  | cons m ms ih =>
    intro s a ha hadm
    have hrun : run s (m :: ms) = run (step s m) ms := rfl
    rw [hrun] at ha ⊢
    rcases ih (step s m) a ha hadm with ⟨b, hb, hbk, hba⟩ | h | ⟨m', hm', h1, h2⟩
    · rcases step_admin hb hba with ⟨c, hc, hck, hca⟩ | hbo | ⟨hal, h1, h2⟩
      · exact Or.inl ⟨c, hc, hck.trans hbk, hca⟩
      · refine Or.inr (Or.inl ?_)
        rw [run_owner ms (List.ne_nil_of_mem hb), ← hbk, hbo]
      · have hne := approve_has_account hal h2
        refine Or.inr (Or.inr ⟨m, self_mem_applied hal, ?_, hbk ▸ h2⟩)
        rw [run_owner ms (step_accounts_ne_nil hne), step_owner m hne, h1]
    · exact Or.inr (Or.inl h)
    · exact Or.inr (Or.inr ⟨m', mem_applied_cons hm', h1, h2⟩)

/-- The owner is the fleet's key `o` while there is no account, then the first account's key. -/
def OwnerFirst (o : Key) (s : State Key) : Prop :=
  (s.accounts = [] → s.owner = o) ∧ (s.accounts.head?.map Account.key = some s.owner ∨ s.accounts = [])

theorem head_key_map {f : Account Key → Account Key} (hf : ∀ a, (f a).key = a.key)
    (l : List (Account Key)) : (l.map f).head?.map Account.key = l.head?.map Account.key := by
  cases l <;> simp [hf]

theorem step_ownerFirst {o : Key} {s : State Key} (h : OwnerFirst o s) (m : Msg Key) :
    OwnerFirst o (step s m) := by
  obtain ⟨h1, h2⟩ := h
  unfold step; split
  · rename_i hal
    by_cases h0 : s.accounts = []
    · cases hm : m.action with
      | claim n =>
        refine ⟨fun hn => by simp [effect, accountsAfter, hm] at hn, Or.inl ?_⟩
        simp [effect, accountsAfter, hm, claimOwner, h0]
      | _ =>
        refine ⟨fun _ => ?_, Or.inr ?_⟩ <;>
          simp_all [effect, accountsAfter]
    · have hd := h2.resolve_right h0
      refine ⟨fun hn => absurd hn (accountsAfter_ne_nil h0), Or.inl ?_⟩
      cases hm : m.action with
      | claim n =>
        cases hs : s.accounts with
        | nil => exact absurd hs h0
        | cons a l => simp_all [effect, accountsAfter, claimOwner]
      | rename n => simp only [effect, accountsAfter, hm]; rw [head_key_map (renameAcc_key _ _ _)]; exact hd
      | approve k => simp only [effect, accountsAfter, hm]; rw [head_key_map (approveAcc_key _)]; exact hd
      | heartbeat => simp only [effect, accountsAfter, hm]; rw [head_key_map (seeAcc_key _ _)]; exact hd
      | invite k => simp only [effect, accountsAfter, hm]; exact hd
      | request k => simp only [effect, accountsAfter, hm]; exact hd
      | propose k => simp only [effect, accountsAfter, hm]; exact hd
      | decline k => simp only [effect, accountsAfter, hm]; exact hd
  · exact ⟨h1, h2⟩

/-- "Owner" only means whoever was first: from the empty log the owner is the fleet's key
until an account exists, and from then on the first account's key, for good. -/
theorem owner_is_first (o : Key) (ms : List (Msg Key)) : OwnerFirst o (run (init o) ms) := by
  suffices ∀ s, OwnerFirst o s → OwnerFirst o (run s ms) from this _ ⟨fun _ => rfl, Or.inr rfl⟩
  induction ms with
  | nil => exact fun s h => h
  | cons m ms ih => exact fun s h => ih _ (step_ownerFirst h m)

/-- At most one first invite open while there is no account. -/
def FirstInvites (s : State Key) : Prop := s.accounts = [] → s.invited.length ≤ 1

theorem step_firstInvites {s : State Key} (h : FirstInvites s) (m : Msg Key) :
    FirstInvites (step s m) := by
  intro he
  have h0 : s.accounts = [] := by
    by_contra hne; exact step_accounts_ne_nil hne he
  unfold step at he ⊢; split
  · rename_i hal
    simp only [hal, ↓reduceIte] at he
    cases hm : m.action with
    | claim n => simp [effect, accountsAfter, hm] at he
    | invite k => simp [effect, hm, keptInvites, h0]
    | _ => simp only [effect, hm]; exact h h0
  · exact h h0

/-- First invites: before any account at most one invite is open (a new one replaces the
last), and the first claim takes the fleet's ownership to the claimer and leaves no invite
open, so no first invite outlives the first account. -/
theorem first_invites (o : Key) (ms : List (Msg Key)) : FirstInvites (run (init o) ms) := by
  suffices ∀ s, FirstInvites s → FirstInvites (run s ms) from this _ (by simp [FirstInvites, init])
  induction ms with
  | nil => exact fun s h => h
  | cons m ms ih => exact fun s h => ih _ (step_firstInvites h m)

theorem first_claim {s : State Key} {m : Msg Key} {n : List ℕ} (hal : Allowed s m)
    (hm : m.action = .claim n) (h0 : s.accounts = []) :
    (step s m).owner = m.signer ∧ (step s m).invited = [] := by
  simp [step, hal, effect, hm, claimOwner, keptInvites, h0]

/-! ## Item 3: replays -/

theorem applied_gt_last (s : State Key) (ms : List (Msg Key)) :
    ∀ m ∈ applied s ms, s.last m.signer < m.seq := by
  induction ms generalizing s with
  | nil => simp [applied]
  | cons m ms ih =>
    intro x hx
    simp only [applied, List.mem_append] at hx
    rcases hx with hx | hx
    · split at hx
      · simp only [List.mem_singleton] at hx; subst hx; exact ‹Allowed s x›.1
      · simp at hx
    · exact lt_of_le_of_lt (step_last_le s m x.signer) (ih _ x hx)

/-- Per key, the applied messages have strictly increasing sequence numbers. -/
theorem applied_increasing (s : State Key) (ms : List (Msg Key)) :
    (applied s ms).Pairwise fun m m' => m.signer = m'.signer → m.seq < m'.seq := by
  induction ms generalizing s with
  | nil => simp [applied]
  | cons m ms ih =>
    simp only [applied]
    refine List.pairwise_append.2 ⟨?_, ih _, ?_⟩
    · split <;> simp
    · intro x hx y hy hxy
      split at hx
      · rename_i hal
        simp only [List.mem_singleton] at hx; subst hx
        have := applied_gt_last _ _ y hy
        rw [← hxy, step_last_self s x hal] at this
        exact this
      · simp at hx

/-- Whatever the adversary replays, each signed message takes effect at most once. -/
theorem applied_once (s : State Key) (ms : List (Msg Key)) :
    ((applied s ms).map Msg.signed).Nodup := by
  rw [List.Nodup, List.pairwise_map]
  refine (applied_increasing s ms).imp fun {m m'} h heq => ?_
  simp only [Msg.signed, Prod.mk.injEq] at heq
  exact lt_irrefl _ (heq.2.1 ▸ h heq.1)


/-! ## Heartbeats: what "active" rests on -/

/-- An account's last-seen time moves only by a heartbeat its own key signed, to that
message's time, at least a day after the one before; so the log holds at most one heartbeat
a day per account, and nobody else can make an account look active. -/
theorem heartbeat_signed {s : State Key} (hi : Inv s) {m : Msg Key} {a : Account Key}
    (ha : a ∈ s.accounts) :
    ∃ a' ∈ (step s m).accounts, a'.key = a.key ∧
      (a'.seen = a.seen ∨ (Allowed s m ∧ m.action = .heartbeat ∧ m.signer = a.key ∧
        a'.seen = m.time ∧ a.seen + day ≤ m.time)) := by
  rw [step_accounts]
  split
  · rename_i h
    unfold accountsAfter
    cases hm : m.action with
    | claim x => exact ⟨a, List.mem_append_left _ ha, rfl, Or.inl rfl⟩
    | rename x =>
      refine ⟨renameAcc m.signer x m.time a, List.mem_map_of_mem ha, renameAcc_key _ _ _ _, ?_⟩
      unfold renameAcc; split <;> exact Or.inl rfl
    | approve k =>
      refine ⟨approveAcc k a, List.mem_map_of_mem ha, approveAcc_key _ _, ?_⟩
      unfold approveAcc; split <;> exact Or.inl rfl
    | heartbeat =>
      refine ⟨seeAcc m.signer m.time a, List.mem_map_of_mem ha, seeAcc_key _ _ _, ?_⟩
      unfold seeAcc; split
      · rename_i hak
        have h3 := h.2.2; rw [hm] at h3
        obtain ⟨b, hb, hbk, hday⟩ := h3
        have := key_unique hi.1 hb ha (hbk.trans hak.symm); subst this
        exact Or.inr ⟨h, rfl, hak.symm, rfl, hday⟩
      · exact Or.inl rfl
    | invite k => exact ⟨a, ha, rfl, Or.inl rfl⟩
    | request k => exact ⟨a, ha, rfl, Or.inl rfl⟩
    | propose k => exact ⟨a, ha, rfl, Or.inl rfl⟩
    | decline k => exact ⟨a, ha, rfl, Or.inl rfl⟩
  · exact ⟨a, ha, rfl, Or.inl rfl⟩

end Accounts.Log
