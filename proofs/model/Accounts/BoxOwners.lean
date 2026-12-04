import Mathlib

/-!
accounts.md "What is proved", item 6: what anyone but a box's owner sees is the same whichever
account owns which box.

Ownership is a map `own` from boxes to accounts. What is kept per box (accounts.md, Privacy):
its public facts and how it is (the public repository's opaque name, architecture, drivers,
time zone, disks by random ids, public keys and sealed secrets; what admins see of its health),
which have no owner field (the `public-facts` check fails on owner keys), and the record "this
box is mine", signed by the owner and sealed to the owner's own devices. The users Worker also
knows each account's storage limit, `max granted contributed` (`Accounts.Limits.limit`), since
it issues upload tokens to match it.

Observers (`Observer`): an outsider (the public, Cloudflare's edge, admins, any box), the Worker
(an outsider that also knows limits), or a member, who also opens the records of the boxes it
owns. An admin who is a member sees as that member.

Not in the view, so not covered: what boxes and the repair Worker see of stored pieces
(`Storage.BoxView`). Placement mostly ignores ownership, but large files put one data piece in
the owner's own home, named by one of the owner's boxes (`place::local_first`), so where an
account's large-file pieces gather follows which boxes it owns. Removing a box from an account
drains that account's pieces off it (docs/design/storage.md, Removing a box): a box sees its
pieces by owner space, so the removed box, and any box watching, sees whose space empties. Also
not covered: which device reaches which box, as the relay or a house network sees it; and time:
when records are written (a slot written from a device's address, an account's slots all sealed
again after a revoke) links them to each other and to that device. This is a snapshot.

The encryption assumption, as `Storage.BoxView.Hiding`: what an observer sees of a sealed
record depends on the plaintext only through its length, never on the key or the plaintext
(`Hiding`), and a box's record has one length whoever owns it (`FixedLen`: an account id and a
signature, fixed width).

* `view_independent`: two ownership maps give an observer the same view when they agree on which
  boxes the observer owns and, for the Worker, give every account the same limit.
* `swap_invisible`: so permuting owners among accounts, the observer's own account left in
  place, changes nothing an outsider or member sees.
* `slots_independent`: the list the storage Worker serves as built (`mine-list`,
  core/storage/store/src/mine.rs): each owned box's record sealed, in the order of random slot
  ids that do not follow the boxes or their owners, and nothing beside them, is the same
  whoever owns which box.
* `worker_view_when_granted`: the Worker's view is unchanged too when what every account was
  granted covers what its boxes give, both before and after.
* `worker_sees_contribution`: and only then: moving a box whose capacity is above its owner's
  grant to another account changes the limit the Worker sees. The limit tells the Worker how
  much an account's boxes give, so item 6 holds for the Worker only up to that.
-/

namespace Accounts.BoxOwners

variable {A B K Pt C ObsC F : Type*} [DecidableEq A]

structure Sealing (K Pt C : Type*) where
  wrap : K → Pt → C
  len : Pt → ℕ

/-- The encryption assumption (see the module doc). -/
structure Hiding (S : Sealing K Pt C) (ObsC : Type*) where
  obs : C → ObsC
  hides : ∀ k k' pt pt', S.len pt = S.len pt' → obs (S.wrap k pt) = obs (S.wrap k' pt')

structure Fleet (A B K Pt F : Type*) where
  boxes : List B
  accounts : List A
  /-- public facts and health: no owner field -/
  facts : B → F
  cap : B → ℕ
  granted : A → ℕ
  /-- the owner's devices, to which its records are sealed -/
  keyOf : A → K
  /-- "this box is mine", signed by the owner -/
  record : B → A → Pt

def FixedLen (S : Sealing K Pt C) (Fl : Fleet A B K Pt F) : Prop :=
  ∀ β a a', S.len (Fl.record β a) = S.len (Fl.record β a')

/-- What account `a`'s boxes give. -/
def contributed (Fl : Fleet A B K Pt F) (own : B → A) (a : A) : ℕ :=
  ((Fl.boxes.filter fun β => own β = a).map Fl.cap).sum

/-- `usage::limit`, as `Accounts.Limits.limit`. -/
def limit (Fl : Fleet A B K Pt F) (own : B → A) (a : A) : ℕ :=
  max (Fl.granted a) (contributed Fl own a)

inductive Observer (A : Type*) where
  | outsider
  | worker
  | member (c : A)

/-- What an observer sees of one box: its facts, its sealed record, and the record opened
when the observer owns the box. -/
structure Entry (F ObsC Pt : Type*) where
  facts : F
  sealed : ObsC
  opened : Option Pt

def entry (S : Sealing K Pt C) (H : Hiding S ObsC) (Fl : Fleet A B K Pt F) (own : B → A) :
    Observer A → B → Entry F ObsC Pt
  | o, β =>
    { facts := Fl.facts β
      sealed := H.obs (S.wrap (Fl.keyOf (own β)) (Fl.record β (own β)))
      opened := match o with
        | .member c => if own β = c then some (Fl.record β c) else none
        | _ => none }

/-- Everything an observer sees: every box's entry, and for the Worker every account's limit. -/
def view (S : Sealing K Pt C) (H : Hiding S ObsC) (Fl : Fleet A B K Pt F) (o : Observer A)
    (own : B → A) : List (Entry F ObsC Pt) × List ℕ :=
  (Fl.boxes.map (entry S H Fl own o),
    match o with
    | .worker => Fl.accounts.map (limit Fl own)
    | _ => [])

/-- Item 6. -/
theorem view_independent (S : Sealing K Pt C) (H : Hiding S ObsC) (Fl : Fleet A B K Pt F)
    (hlen : FixedLen S Fl) (o : Observer A) (own₁ own₂ : B → A)
    (hmine : ∀ c, o = .member c → ∀ β ∈ Fl.boxes, (own₁ β = c ↔ own₂ β = c))
    (hlim : o = .worker → ∀ a ∈ Fl.accounts, limit Fl own₁ a = limit Fl own₂ a) :
    view S H Fl o own₁ = view S H Fl o own₂ := by
  unfold view
  refine Prod.ext (List.map_congr_left fun β hβ => ?_) ?_
  · simp only [entry, H.hides _ (Fl.keyOf (own₂ β)) _ _ (hlen β (own₁ β) (own₂ β))]
    cases o with
    | member c =>
      have := hmine c rfl β hβ
      by_cases h : own₁ β = c
      · simp [h, this.mp h]
      · simp [h, mt this.mpr h]
    | _ => rfl
  · cases o with
    | worker => exact List.map_congr_left (hlim rfl)
    | _ => rfl

/-- Permuting which account owns which box, the observer's own account fixed, changes nothing an
outsider or a member sees. -/
theorem swap_invisible (S : Sealing K Pt C) (H : Hiding S ObsC) (Fl : Fleet A B K Pt F)
    (hlen : FixedLen S Fl) (o : Observer A) (hw : o ≠ .worker) (σ : A ≃ A)
    (hfix : ∀ c, o = .member c → σ c = c) (own : B → A) :
    view S H Fl o own = view S H Fl o (σ ∘ own) := by
  refine view_independent S H Fl hlen o own _ ?_ (fun h => absurd h hw)
  intro c hc β _
  have h := hfix c hc
  constructor
  · intro e; simp [e, h]
  · intro e
    simp only [Function.comp] at e
    rw [← h] at e
    exact σ.injective e

omit [DecidableEq A] in
/-- The storage Worker's list of records as built: the owned boxes' records sealed, in an order
(`owned`, by random slot id) that does not depend on who owns which box. -/
theorem slots_independent (S : Sealing K Pt C) (H : Hiding S ObsC) (Fl : Fleet A B K Pt F)
    (hlen : FixedLen S Fl) (owned : List B) (own₁ own₂ : B → A) :
    owned.map (fun β => H.obs (S.wrap (Fl.keyOf (own₁ β)) (Fl.record β (own₁ β)))) =
      owned.map (fun β => H.obs (S.wrap (Fl.keyOf (own₂ β)) (Fl.record β (own₂ β)))) :=
  List.map_congr_left fun β _ => H.hides _ _ _ _ (hlen β (own₁ β) (own₂ β))

/-- The Worker's view is unchanged when every account's grant covers what its boxes give, before
and after. -/
theorem worker_view_when_granted (S : Sealing K Pt C) (H : Hiding S ObsC)
    (Fl : Fleet A B K Pt F) (hlen : FixedLen S Fl) (own₁ own₂ : B → A)
    (h₁ : ∀ a ∈ Fl.accounts, contributed Fl own₁ a ≤ Fl.granted a)
    (h₂ : ∀ a ∈ Fl.accounts, contributed Fl own₂ a ≤ Fl.granted a) :
    view S H Fl .worker own₁ = view S H Fl .worker own₂ :=
  view_independent S H Fl hlen .worker own₁ own₂ (fun _ h => by cases h) fun _ a ha => by
    simp only [limit, max_eq_left (h₁ a ha), max_eq_left (h₂ a ha)]

/-- Moving a box whose capacity is above its owner's grant to another account changes what the
Worker sees: the limit shows what an account's boxes give. -/
theorem worker_sees_contribution (S : Sealing K Pt C) (H : Hiding S ObsC)
    (Fl : Fleet A B K Pt F) {a b : A} {β : B} (hab : a ≠ b) (hboxes : Fl.boxes = [β])
    (ha : a ∈ Fl.accounts) (hcap : Fl.granted a < Fl.cap β) :
    view S H Fl .worker (fun _ => a) ≠ view S H Fl .worker (fun _ => b) := by
  intro h
  have h2 := congrArg Prod.snd h
  simp only [view] at h2
  have hl := (List.map_inj_left.mp h2) a ha
  simp [limit, contributed, hboxes, Ne.symm hab] at hl
  omega

end Accounts.BoxOwners
