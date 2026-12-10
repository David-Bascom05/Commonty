import Std
set_option autoImplicit false
set_option relaxedAutoImplicit false
/-!
The private networks' records as a node keeps them (`core/network`, kept.rs;
docs/design/compute.md, Networking): they reach it over the live change
feed, from a device, another box or the box's own programs, and the feed is
only transport. Each record names its kind, its subject and how new it is;
a node keeps one per kind and subject. It takes a record only when the
record checks (signed by the kind's own signer, its chain whole) and is newer
than the one held; anything else is refused and changes nothing. How new a
record is: the log's and an access record's length, a chain's generation,
the guests ledger's and an invite list's version, and a placement's
controller count with how long it lasts after it (the same count said again
lasting longer is newer; a higher count is newer whatever it lasts), each
read as one number here.

Proved here: a forged record changes nothing; a stale one changes nothing;
whatever arrives, in whatever order and from whoever sends it, everything a
node holds checks; and what a node holds for a subject only gets newer, so a
removal or a revocation, once taken, is never undone by an older record.
-/
namespace Network.Delivery

abbrev Key := Nat
abbrev Subject := Nat

inductive Kind where
  | log
  | chain
  | access
  | guests
  | invites
  | placement
  deriving DecidableEq

structure Rec where
  kind : Kind
  subject : Subject
  version : Nat
  -- who signed it, and whether the signature (or the chain) checks
  signer : Key
  sound : Bool
  deriving DecidableEq

/-- each kind's signer: fleet.json's keys, as the node was given them -/
abbrev Signers := Kind → Key

def checks (sg : Signers) (r : Rec) : Prop := r.sound = true ∧ r.signer = sg r.kind

instance (sg : Signers) (r : Rec) : Decidable (checks sg r) := by
  unfold checks; infer_instance

abbrev Store := Kind → Subject → Option Rec

def newer (s : Store) (r : Rec) : Prop :=
  match s r.kind r.subject with
  | none => True
  | some h => h.version < r.version

instance (s : Store) (r : Rec) : Decidable (newer s r) := by
  unfold newer; split <;> infer_instance

def take (sg : Signers) (s : Store) (r : Rec) : Store :=
  if checks sg r ∧ newer s r then
    fun k x => if k = r.kind ∧ x = r.subject then some r else s k x
  else s

def takeAll (sg : Signers) (s : Store) (rs : List Rec) : Store := rs.foldl (take sg) s

def empty : Store := fun _ _ => none

/-- every record held checks, and is held under its own kind and subject -/
def sound (sg : Signers) (s : Store) : Prop :=
  ∀ k x r, s k x = some r → checks sg r ∧ r.kind = k ∧ r.subject = x

theorem forged_changes_nothing (sg : Signers) (s : Store) (r : Rec) (h : ¬ checks sg r) :
    take sg s r = s := by
  unfold take
  simp [h]

theorem stale_changes_nothing (sg : Signers) (s : Store) (r : Rec) (h : ¬ newer s r) :
    take sg s r = s := by
  unfold take
  simp [h]

theorem take_sound (sg : Signers) (s : Store) (r : Rec) (hs : sound sg s) : sound sg (take sg s r) := by
  intro k x q hq
  unfold take at hq
  by_cases hc : checks sg r ∧ newer s r
  · simp only [hc, and_self, ite_true] at hq
    by_cases hk : k = r.kind ∧ x = r.subject
    · simp only [hk, and_self, ite_true, Option.some.injEq] at hq
      subst hq
      exact ⟨hc.1, hk.1.symm, hk.2.symm⟩
    · simp only [hk, ite_false] at hq
      exact hs k x q hq
  · simp only [hc, ite_false] at hq
    exact hs k x q hq

theorem empty_sound (sg : Signers) : sound sg empty := by
  intro k x r h
  simp [empty] at h

/-- Whatever reaches a node, from whoever: what it holds checks. -/
theorem held_records_check (sg : Signers) (rs : List Rec) : sound sg (takeAll sg empty rs) := by
  unfold takeAll
  suffices ∀ s, sound sg s → sound sg (rs.foldl (take sg) s) from this empty (empty_sound sg)
  induction rs with
  | nil => intro s hs; exact hs
  | cons r rs ih => intro s hs; exact ih _ (take_sound sg s r hs)

/-- the version held for a subject, 0 for none -/
def held (s : Store) (k : Kind) (x : Subject) : Nat :=
  match s k x with
  | none => 0
  | some r => r.version

theorem take_never_older (sg : Signers) (s : Store) (r : Rec) (k : Kind) (x : Subject) :
    held s k x ≤ held (take sg s r) k x := by
  unfold take
  by_cases hc : checks sg r ∧ newer s r
  · simp only [hc, and_self, ite_true]
    by_cases hk : k = r.kind ∧ x = r.subject
    · obtain ⟨rfl, rfl⟩ := hk
      have hn := hc.2
      unfold newer at hn
      unfold held
      split at hn
      · rename_i h; simp
      · rename_i h' h; simp; exact Nat.le_of_lt hn
    · unfold held; simp [hk]
  · simp [hc]

/-- What a node holds for a subject only gets newer, whatever comes after:
an older record (the chain before a revoke, the log before a removal) never
takes its place again. -/
theorem never_older (sg : Signers) (s : Store) (rs : List Rec) (k : Kind) (x : Subject) :
    held s k x ≤ held (takeAll sg s rs) k x := by
  unfold takeAll
  induction rs generalizing s with
  | nil => exact Nat.le_refl _
  | cons r rs ih => exact Nat.le_trans (take_never_older sg s r k x) (ih (take sg s r))

/-- A record signed by another kind's signer (a box's own key, say) is never
taken, however new it claims to be. -/
theorem only_its_signer (sg : Signers) (s : Store) (r : Rec) (h : r.signer ≠ sg r.kind) :
    take sg s r = s :=
  forged_changes_nothing sg s r (fun hc => h hc.2)

end Network.Delivery
