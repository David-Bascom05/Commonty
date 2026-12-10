import Movies.Access
/-!
Converting only on permitted boxes (docs/design/movies.md, Playing). A box converting a video
decrypts it, so only a box whose owner can already see the library may be chosen. The code is
`core/movies/core/src/placement.rs` (`permitted`, `choose`): the candidates are filtered by
`permitted` first, and any ranking then picks one of what is left.

- `choose_permitted`: whatever box `choose` returns, for any ranking, is one of the boxes given,
  and its owner can see the library.
- `personal_own_boxes`: for a person's own library, only that person's boxes.
- `never_stranger`: a box whose owner cannot see the library is never chosen.
-/

namespace Movies.Placement

set_option linter.unusedSectionVars false

open Movies.Access

variable {Account Box : Type} [DecidableEq Account]

/-- What the device knows of a box. -/
structure Facts (Account : Type) where
  owner : Account
  optedOut : Bool
  up : Bool

/-- The viewer's side: their account, and whether they may use others' boxes now (one
conversion at once, room in their metered allowance). -/
structure Viewer (Account : Type) where
  account : Account
  othersOk : Bool

def permitted (m : Members Account) (L : Library Account) (v : Viewer Account) (f : Facts Account) : Bool :=
  canSee m L f.owner && (decide (f.owner = v.account) || (!f.optedOut && v.othersOk))

/-- `pick` is any ranking: it returns one of the list it is given, or nothing. -/
def choose (m : Members Account) (L : Library Account) (v : Viewer Account) (facts : Box → Facts Account)
    (pick : List Box → Option Box) (boxes : List Box) : Option Box :=
  pick (boxes.filter fun b => (facts b).up && permitted m L v (facts b))

theorem choose_permitted (m : Members Account) (L : Library Account) (v : Viewer Account)
    (facts : Box → Facts Account) (pick : List Box → Option Box)
    (pick_mem : ∀ l b, pick l = some b → b ∈ l) (boxes : List Box) (b : Box)
    (h : choose m L v facts pick boxes = some b) :
    b ∈ boxes ∧ canSee m L (facts b).owner = true := by
  unfold choose at h
  have hm := pick_mem _ _ h
  rw [List.mem_filter] at hm
  refine ⟨hm.1, ?_⟩
  have := hm.2
  simp only [Bool.and_eq_true, permitted] at this
  exact this.2.1

theorem never_stranger (m : Members Account) (L : Library Account) (v : Viewer Account)
    (facts : Box → Facts Account) (pick : List Box → Option Box)
    (pick_mem : ∀ l b, pick l = some b → b ∈ l) (boxes : List Box) (b : Box)
    (stranger : canSee m L (facts b).owner = false) :
    choose m L v facts pick boxes ≠ some b := by
  intro h
  have := (choose_permitted m L v facts pick pick_mem boxes b h).2
  rw [stranger] at this
  cases this

theorem personal_own_boxes (m : Members Account) (o : Account) (v : Viewer Account)
    (facts : Box → Facts Account) (pick : List Box → Option Box)
    (pick_mem : ∀ l b, pick l = some b → b ∈ l) (boxes : List Box) (b : Box)
    (h : choose m (.personal o) v facts pick boxes = some b) :
    (facts b).owner = o :=
  (personal_only_owner m o _).1 (choose_permitted m _ v facts pick pick_mem boxes b h).2

end Movies.Placement
