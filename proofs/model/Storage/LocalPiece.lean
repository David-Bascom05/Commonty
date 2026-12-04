import Storage.PlacementDistinct

/-!
Large files keep a data piece in the owner's home (Rust `place::local_first`), and that never
spreads a stripe less than the placement rule did.

The Rust takes the places `choose` gave and either keeps them, reorders them (a local spare
piece trades places with data piece 0), or puts one local place the stripe does not use in one
slot, kept only when `spread` says no level lost a group or a loss it survived (`no_worse`).
`Pick` is those three moves; the last one carries that check as its hypothesis.

* `survivesLevelLosses_perm`: surviving a number of losses at a level is a matter of counts:
  any reordering survives the same.
* `pick_length`, `pick_nodup`: as many pieces, never two on one disk.
* `pick_survives`: whatever the placement survived, the pick survives.
* `pick_placeDistinct_survives_all_levels`: with at least `n` regions, the placement rule's
  stripe survives `m` losses at every level (`placeDistinct_survives_all_levels`), and so does
  any pick of it: the preference never reduces the spread `placeDistinct` guarantees.
-/

open Finset

namespace Storage.LocalPiece

open PlacementDistinct

/-- What the local preference may do to a placement. -/
inductive Pick (k : ℕ) (pl : Placement) : Placement → Prop
  | keep : Pick k pl pl
  | reorder {q : Placement} : q.Perm pl → Pick k pl q
  | swapIn {q : Placement} (i : ℕ) (p : Place) (hi : i < pl.length) (hp : p ∉ pl)
      (hq : q.Perm (pl.set i p))
      (hsurv : ∀ lvl f, SurvivesLevelLosses lvl pl k f →
        SurvivesLevelLosses lvl (pl.set i p) k f) : Pick k pl q

theorem card_filter_get {β : Type*} (l : List β) (P : β → Prop) [DecidablePred P] :
    (univ.filter fun i : Fin l.length => P (l.get i)).card = l.countP (fun x => decide (P x)) := by
  induction l with
  | nil => simp
  | cons a l ih =>
    rw [Finset.card_filter] at ih ⊢
    show (∑ i : Fin (l.length + 1), if P ((a :: l).get i) then 1 else 0) = _
    rw [Fin.sum_univ_succ]
    simp only [List.get_eq_getElem, Fin.val_zero, List.getElem_cons_zero, Fin.val_succ,
      List.getElem_cons_succ, List.countP_cons] at ih ⊢
    rw [ih]
    by_cases h : P a <;> simp [h]; omega

theorem survivorsBy_card {α : Type*} [DecidableEq α] (dom : Place → α) (pl : Placement)
    (failed : Finset α) :
    (survivorsBy dom pl failed).card = pl.countP (fun x => decide (dom x ∉ failed)) :=
  card_filter_get pl (fun x => dom x ∉ failed)

theorem survivesLevelLosses_perm {q pl : Placement} (h : q.Perm pl) (lvl : Level) (k f : ℕ) :
    SurvivesLevelLosses lvl q k f ↔ SurvivesLevelLosses lvl pl k f := by
  unfold SurvivesLevelLosses SurvivesLosses
  simp only [survivorsBy_card, h.countP_eq]

theorem pick_length {k : ℕ} {pl q : Placement} (h : Pick k pl q) : q.length = pl.length := by
  cases h with
  | keep => rfl
  | reorder hq => exact hq.length_eq
  | swapIn i p hi hp hq hsurv => rw [hq.length_eq, List.length_set]

theorem pick_nodup {k : ℕ} {pl q : Placement} (h : Pick k pl q) (hn : pl.Nodup) : q.Nodup := by
  cases h with
  | keep => exact hn
  | reorder hq => exact hq.nodup_iff.mpr hn
  | swapIn i p hi hp hq hsurv => exact hq.nodup_iff.mpr (hn.set hp)

theorem pick_survives {k : ℕ} {pl q : Placement} (h : Pick k pl q) (lvl : Level) (f : ℕ)
    (hs : SurvivesLevelLosses lvl pl k f) : SurvivesLevelLosses lvl q k f := by
  cases h with
  | keep => exact hs
  | reorder hq => exact (survivesLevelLosses_perm hq lvl k f).mpr hs
  | swapIn i p hi hp hq hsurv =>
    exact (survivesLevelLosses_perm hq lvl k f).mpr (hsurv lvl f hs)

/-- The preference on top of the placement rule: with at least `n` regions, every level
survives `m` losses, one piece per disk, `n` pieces. -/
theorem pick_placeDistinct_survives_all_levels (cands : List Place) (r : Ratio)
    (hR : r.n ≤ (PlacementRule.regions cands).card) (q : Placement)
    (h : Pick r.k (placeDistinct cands r.n) q) (lvl : Level) :
    SurvivesLevelLosses lvl q r.k r.m ∧ q.Nodup ∧ q.length = (placeDistinct cands r.n).length :=
  ⟨pick_survives h lvl r.m (placeDistinct_survives_all_levels cands r hR lvl),
    pick_nodup h (placeDistinct_nodup cands r.n), pick_length h⟩

/-- And at the effective ratio, with fewer disks than pieces: whatever the stored stripe
survives at a level, the pick survives. -/
theorem pick_keeps_every_guarantee (cands : List Place) (j k : ℕ) (q : Placement)
    (h : Pick k (placeDistinct cands j) q) :
    (∀ lvl f, SurvivesLevelLosses lvl (placeDistinct cands j) k f →
      SurvivesLevelLosses lvl q k f) ∧ q.Nodup :=
  ⟨fun lvl f hs => pick_survives h lvl f hs, pick_nodup h (placeDistinct_nodup cands j)⟩

end Storage.LocalPiece
