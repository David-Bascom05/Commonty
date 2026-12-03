import Storage.Basic
import Storage.ReedSolomon

/-!
Property 1, durability.

A stripe of ratio `k + m` sits on the places of its sibling list. A failure takes out a set of
failure domains at some level (regions, homes, boxes or disks). The pieces that survive are
those whose domain is not in the failed set.

* `durability_distinct`: pieces on distinct places, at most `m` places lost, at least `k`
  pieces survive.
* `lost_le_of_perDomain`: at most `a` pieces per domain, `f` domains lost, at most `f * a`
  pieces lost.
* `survives_of_perDomain`: hence the stripe survives `f` domain losses whenever `f * a ≤ m`.
* `rebuild_after_failures`: the survivors rebuild the data (Reed-Solomon, proved in
  `Storage.ReedSolomon`).
-/

open Finset

namespace Storage

variable {α : Type*} [DecidableEq α]

/-- Indices of the pieces whose domain (under `dom`) is not in `failed`. -/
def survivorsBy (dom : Place → α) (pl : Placement) (failed : Finset α) : Finset (Fin pl.length) :=
  univ.filter fun i => dom (pl.get i) ∉ failed

/-- Indices of the pieces whose domain is in `failed`. -/
def lostBy (dom : Place → α) (pl : Placement) (failed : Finset α) : Finset (Fin pl.length) :=
  univ.filter fun i => dom (pl.get i) ∈ failed

/-- Pieces at places (disks) not in `failed`. -/
def survivors (pl : Placement) (failed : Finset Place) : Finset (Fin pl.length) :=
  survivorsBy id pl failed

theorem survivorsBy_card_add_lostBy (dom : Place → α) (pl : Placement) (failed : Finset α) :
    (survivorsBy dom pl failed).card + (lostBy dom pl failed).card = pl.length := by
  have := Finset.card_filter_add_card_filter_not (s := (univ : Finset (Fin pl.length)))
    (fun i => dom (pl.get i) ∈ failed)
  simp only [card_univ, Fintype.card_fin] at this
  rw [survivorsBy, lostBy]
  omega

/-- How many pieces of the stripe sit in domain `g`. -/
def perDomainCount (dom : Place → α) (pl : Placement) (g : α) : ℕ :=
  (univ.filter fun i : Fin pl.length => dom (pl.get i) = g).card

/-- The placement puts at most `a` pieces in any one domain. -/
def AtMostPerDomain (dom : Place → α) (pl : Placement) (a : ℕ) : Prop :=
  ∀ g, perDomainCount dom pl g ≤ a

/-- Losing the domains `failed` loses at most `∑` of their piece counts. -/
theorem lostBy_card_le_sum (dom : Place → α) (pl : Placement) (failed : Finset α) :
    (lostBy dom pl failed).card ≤ ∑ g ∈ failed, perDomainCount dom pl g := by
  have : lostBy dom pl failed =
      failed.biUnion (fun g => univ.filter fun i : Fin pl.length => dom (pl.get i) = g) := by
    ext i; simp [lostBy]
  rw [this]
  exact card_biUnion_le

/-- At most `a` pieces per domain and `f` domains lost: at most `f * a` pieces lost. -/
theorem lost_le_of_perDomain (dom : Place → α) (pl : Placement) (a f : ℕ)
    (hspread : AtMostPerDomain dom pl a) (failed : Finset α) (hf : failed.card ≤ f) :
    (lostBy dom pl failed).card ≤ f * a := by
  calc (lostBy dom pl failed).card ≤ ∑ g ∈ failed, perDomainCount dom pl g :=
        lostBy_card_le_sum dom pl failed
    _ ≤ failed.card * a := Finset.sum_le_card_nsmul _ _ _ (fun g _ => hspread g)
    _ ≤ f * a := Nat.mul_le_mul_right a hf

/-- A stripe needing `k` pieces survives the loss of any `f` domains under `dom`. -/
def SurvivesLosses (dom : Place → α) (pl : Placement) (k f : ℕ) : Prop :=
  ∀ failed : Finset α, failed.card ≤ f → k ≤ (survivorsBy dom pl failed).card

/-- The hierarchy version of durability: a ratio `k + m` stripe with at most `a` pieces per
domain survives the loss of any `f` domains when `f * a ≤ m`. -/
theorem survives_of_perDomain (dom : Place → α) (pl : Placement) (r : Ratio)
    (hlen : pl.length = r.n) (a f : ℕ) (hspread : AtMostPerDomain dom pl a) (hfa : f * a ≤ r.m) :
    SurvivesLosses dom pl r.k f := by
  intro failed hf
  have h1 := survivorsBy_card_add_lostBy dom pl failed
  have h2 := lost_le_of_perDomain dom pl a f hspread failed hf
  have h3 : pl.length = r.k + r.m := hlen
  omega

/-- Distinct places put at most one piece on each place. -/
theorem atMostOne_of_nodup (pl : Placement) (h : pl.Nodup) : AtMostPerDomain id pl 1 := by
  intro g
  rw [perDomainCount, Finset.card_le_one]
  intro i hi j hj
  simp only [mem_filter, mem_univ, true_and, id] at hi hj
  exact (List.nodup_iff_injective_get.mp h) (hi.trans hj.symm)

/-- Property 1: pieces of a `k + m` stripe on distinct places; losing any set of at most `m`
places leaves at least `k` pieces. -/
theorem durability_distinct (pl : Placement) (r : Ratio) (hlen : pl.length = r.n)
    (hnodup : pl.Nodup) (failed : Finset Place) (hf : failed.card ≤ r.m) :
    r.k ≤ (survivors pl failed).card :=
  survives_of_perDomain id pl r hlen 1 r.m (atMostOne_of_nodup pl hnodup) (by simp) failed hf

/-- Losing one domain at a coarser level is losing the places in it: the survivors by domain
are exactly the pieces whose place is not in a failed domain. Used to read `SurvivesLosses`
at the levels of `Place.domain`. -/
def SurvivesLevelLosses (lvl : Level) (pl : Placement) (k f : ℕ) : Prop :=
  SurvivesLosses (Place.domain lvl) pl k f

/-- Property 1, hierarchy form: at most `a` pieces per region (resp. home, box, disk) and
`f * a ≤ m`: the stripe survives any `f` region (resp. home, box, disk) losses. -/
theorem survivesLevelLosses_of_spread (lvl : Level) (pl : Placement) (r : Ratio)
    (hlen : pl.length = r.n) (a f : ℕ) (hspread : AtMostPerDomain (Place.domain lvl) pl a)
    (hfa : f * a ≤ r.m) : SurvivesLevelLosses lvl pl r.k f :=
  survives_of_perDomain _ pl r hlen a f hspread hfa

/-- Domains nest: if a coarser domain is a function of a finer one, a placement with at most
`a` pieces per coarse domain has at most `a` per fine domain. So a stripe spread one per region
is spread one per home, box and disk too. -/
theorem atMostPerDomain_of_coarser {β : Type*} [DecidableEq β] (fine : Place → α)
    (coarse : Place → β) (h : α → β) (hc : ∀ p, coarse p = h (fine p)) (pl : Placement) (a : ℕ)
    (hspread : AtMostPerDomain coarse pl a) : AtMostPerDomain fine pl a := by
  intro g
  refine le_trans (Finset.card_le_card ?_) (hspread (h g))
  intro i hi
  simp only [mem_filter, mem_univ, true_and] at hi ⊢
  rw [hc, hi]

/-- The levels nest: each domain is a prefix of the finer one. -/
theorem domain_coarser (p : Place) :
    Place.domain .region p = (Place.domain .home p).take 1 ∧
    Place.domain .home p = (Place.domain .box p).take 2 ∧
    Place.domain .box p = (Place.domain .disk p).take 3 := by
  simp [Place.domain]

/-- Spread over regions implies spread over homes; over homes, spread over boxes; over boxes,
spread over disks. -/
theorem spread_region_to_home (pl : Placement) (a : ℕ)
    (h : AtMostPerDomain (Place.domain .region) pl a) :
    AtMostPerDomain (Place.domain .home) pl a :=
  atMostPerDomain_of_coarser _ _ (List.take 1) (fun p => (domain_coarser p).1) pl a h

theorem spread_home_to_box (pl : Placement) (a : ℕ)
    (h : AtMostPerDomain (Place.domain .home) pl a) :
    AtMostPerDomain (Place.domain .box) pl a :=
  atMostPerDomain_of_coarser _ _ (List.take 2) (fun p => (domain_coarser p).2.1) pl a h

theorem spread_box_to_disk (pl : Placement) (a : ℕ)
    (h : AtMostPerDomain (Place.domain .box) pl a) :
    AtMostPerDomain (Place.domain .disk) pl a :=
  atMostPerDomain_of_coarser _ _ (List.take 3) (fun p => (domain_coarser p).2.2) pl a h

/-- The rebuild: data symbols of a stripe of ratio `k + m`, encoded at distinct points, placed
on distinct places; after losing at most `m` places, decoding from the surviving pieces gives
the data back. -/
theorem rebuild_after_failures {F : Type*} [Field F] (pl : Placement) (r : Ratio)
    (hlen : pl.length = r.n) (hnodup : pl.Nodup) (pts : Fin pl.length → F)
    (hpts : Function.Injective pts) (data : Fin r.k → F) (failed : Finset Place)
    (hf : failed.card ≤ r.m) :
    RS.decode r.k pts (survivors pl failed) (RS.encode pts data) = data :=
  RS.decode_encode pts hpts data _ (durability_distinct pl r hlen hnodup failed hf)

/-- The same at any level: at most `a` pieces per domain, `f` domains lost, `f * a ≤ m`. -/
theorem rebuild_after_domain_failures {F : Type*} [Field F] (dom : Place → α) (pl : Placement)
    (r : Ratio) (hlen : pl.length = r.n) (a f : ℕ) (hspread : AtMostPerDomain dom pl a)
    (hfa : f * a ≤ r.m) (pts : Fin pl.length → F) (hpts : Function.Injective pts)
    (data : Fin r.k → F) (failed : Finset α) (hf : failed.card ≤ f) :
    RS.decode r.k pts (survivorsBy dom pl failed) (RS.encode pts data) = data :=
  RS.decode_encode pts hpts data _ (survives_of_perDomain dom pl r hlen a f hspread hfa failed hf)

end Storage
