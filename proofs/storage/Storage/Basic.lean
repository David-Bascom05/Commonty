import Mathlib

/-!
Shared vocabulary: places (region, home, box, disk), ratios, placements.

A placement is the sibling list of one stripe: `pl[i]` is where piece `i` lives.
-/

namespace Storage

/-- Where a piece can live. Ids are global: a home id is unique across regions, and so on. -/
structure Place where
  region : ℕ
  home : ℕ
  box : ℕ
  disk : ℕ
deriving DecidableEq, Repr

/-- The levels a failure can take out at once. -/
inductive Level where
  | region
  | home
  | box
  | disk
deriving DecidableEq, Repr

/-- The failure domain a place belongs to at a level: losing that domain loses every place in
it. A box is named by its full path, so two boxes with the same box id in different homes are
different domains. -/
def Place.domain : Level → Place → List ℕ
  | .region, p => [p.region]
  | .home, p => [p.region, p.home]
  | .box, p => [p.region, p.home, p.box]
  | .disk, p => [p.region, p.home, p.box, p.disk]

/-- A file's ratio: `k` data pieces, `m` spare pieces, `n = k + m` in all. -/
structure Ratio where
  k : ℕ
  m : ℕ
deriving DecidableEq, Repr

def Ratio.n (r : Ratio) : ℕ := r.k + r.m

/-- The sibling list of a stripe: piece `i` is at `pl[i]`. -/
abbrev Placement := List Place

end Storage
