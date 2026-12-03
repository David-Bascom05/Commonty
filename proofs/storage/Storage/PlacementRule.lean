import Storage.Durability

/-!
The placement rule, "as far apart as there is room for: different regions first, then homes,
then boxes, then disks", as an algorithm, and what it guarantees.

Pieces are placed one at a time on candidate places (disks with room). Each piece goes to a
candidate with the fewest pieces already in its region; among those, fewest in its home; then
box; then disk; then the first in candidate order.

* `placeAll_length`: with at least one candidate, all `n` pieces are placed.
* `placeAll_balanced`: region counts never differ by more than one between regions that have a
  candidate.
* `placeAll_perRegion_le`: no region holds more than `⌈n / R⌉` pieces, `R` the number of
  regions with a candidate.
* `placeAll_survives_regions`: so the stripe survives `f` region losses when
  `f * ⌈n / R⌉ ≤ m`.
* `placeAll_one_per_region` / `placeAll_survives_all_levels`: with at least `n` regions, one
  piece per region, hence per home, box and disk: losing any `m` regions, homes, boxes or disks
  leaves the stripe rebuildable.
* `regions_first_shares_disk`: but with fewer regions than pieces, regions first can put two
  pieces on one disk while other disks are free, and then losing `m` disks can lose the file
  (FINDINGS.md, finding 1).
-/

namespace Storage.PlacementRule

/-- How many already-chosen pieces share `p`'s domain under `dom`. -/
def countIn (dom : Place → List ℕ) (chosen : List Place) (p : Place) : ℕ :=
  chosen.countP fun q => dom q == dom p

def minVal (f : Place → ℕ) : List Place → ℕ
  | [] => 0
  | [x] => f x
  | x :: y :: rest => min (f x) (minVal f (y :: rest))

theorem minVal_le (f : Place → ℕ) : ∀ (l : List Place), ∀ y ∈ l, minVal f l ≤ f y
  | [], y, hy => by simp at hy
  | [x], y, hy => by simp at hy; subst hy; simp [minVal]
  | x :: z :: rest, y, hy => by
      simp only [minVal]
      rcases List.mem_cons.mp hy with rfl | hy
      · exact min_le_left _ _
      · exact (min_le_right _ _).trans (minVal_le f (z :: rest) y hy)

theorem exists_minVal (f : Place → ℕ) : ∀ (l : List Place), l ≠ [] → ∃ x ∈ l, f x = minVal f l
  | [], h => absurd rfl h
  | [x], _ => ⟨x, by simp, by simp [minVal]⟩
  | x :: z :: rest, _ => by
      simp only [minVal]
      rcases le_total (f x) (minVal f (z :: rest)) with h | h
      · exact ⟨x, by simp, (min_eq_left h).symm⟩
      · obtain ⟨y, hy, hfy⟩ := exists_minVal f (z :: rest) (by simp)
        exact ⟨y, List.mem_cons_of_mem _ hy, by rw [min_eq_right h, hfy]⟩

/-- Keep the candidates that minimise `f`. -/
def keepMin (f : Place → ℕ) (l : List Place) : List Place :=
  l.filter fun x => f x == minVal f l

theorem keepMin_subset (f : Place → ℕ) (l : List Place) : ∀ x ∈ keepMin f l, x ∈ l :=
  fun _ hx => (List.mem_filter.mp hx).1

theorem keepMin_ne_nil (f : Place → ℕ) (l : List Place) (h : l ≠ []) : keepMin f l ≠ [] := by
  obtain ⟨x, hx, hfx⟩ := exists_minVal f l h
  exact List.ne_nil_of_mem (List.mem_filter.mpr ⟨hx, by simp [hfx]⟩)

theorem keepMin_min (f : Place → ℕ) (l : List Place) :
    ∀ x ∈ keepMin f l, ∀ y ∈ l, f x ≤ f y := by
  intro x hx y hy
  have := (List.mem_filter.mp hx).2
  simp only [beq_iff_eq] at this
  rw [this]; exact minVal_le f l y hy

/-- The rule: regions first, then homes, boxes, disks, then candidate order. -/
def choose (cands chosen : List Place) : Option Place :=
  (keepMin (countIn (Place.domain .disk) chosen)
    (keepMin (countIn (Place.domain .box) chosen)
      (keepMin (countIn (Place.domain .home) chosen)
        (keepMin (countIn (Place.domain .region) chosen) cands)))).head?

/-- Place `n` pieces; the result is the sibling list. -/
def placeAll (cands : List Place) : ℕ → Placement
  | 0 => []
  | n + 1 =>
      match choose cands (placeAll cands n) with
      | some p => placeAll cands n ++ [p]
      | none => placeAll cands n

theorem choose_spec (cands chosen : List Place) (h : cands ≠ []) :
    ∃ p, choose cands chosen = some p ∧ p ∈ cands ∧
      ∀ q ∈ cands, countIn (Place.domain .region) chosen p ≤
        countIn (Place.domain .region) chosen q := by
  set l1 := keepMin (countIn (Place.domain .region) chosen) cands
  set l2 := keepMin (countIn (Place.domain .home) chosen) l1
  set l3 := keepMin (countIn (Place.domain .box) chosen) l2
  set l4 := keepMin (countIn (Place.domain .disk) chosen) l3
  have h1 : l1 ≠ [] := keepMin_ne_nil _ _ h
  have h4 : l4 ≠ [] := keepMin_ne_nil _ _ (keepMin_ne_nil _ _ (keepMin_ne_nil _ _ h1))
  obtain ⟨p, rest, hp⟩ := List.exists_cons_of_ne_nil h4
  have hp4 : p ∈ l4 := by rw [hp]; exact List.mem_cons_self
  have hp1 : p ∈ l1 :=
    keepMin_subset _ _ p (keepMin_subset _ _ p (keepMin_subset _ _ p hp4))
  refine ⟨p, ?_, keepMin_subset _ _ p hp1, keepMin_min _ _ p hp1⟩
  simp only [choose]
  show l4.head? = some p
  rw [hp]; rfl

theorem placeAll_length (cands : List Place) (h : cands ≠ []) (n : ℕ) :
    (placeAll cands n).length = n := by
  induction n with
  | zero => rfl
  | succ n ih =>
      obtain ⟨p, hp, _⟩ := choose_spec cands (placeAll cands n) h
      simp [placeAll, hp, ih]

theorem placeAll_mem (cands : List Place) (n : ℕ) : ∀ p ∈ placeAll cands n, p ∈ cands := by
  induction n with
  | zero => simp [placeAll]
  | succ n ih =>
      intro p hp
      simp only [placeAll] at hp
      cases hc : choose cands (placeAll cands n) with
      | none => rw [hc] at hp; exact ih p hp
      | some q =>
          rw [hc] at hp
          rcases List.mem_append.mp hp with hp | hp
          · exact ih p hp
          · simp at hp; subst hp
            have := keepMin_subset _ _ _ (keepMin_subset _ _ _ (keepMin_subset _ _ _
              (keepMin_subset _ _ _ (List.mem_of_mem_head? hc))))
            exact this

theorem countIn_append (dom : Place → List ℕ) (l : List Place) (p q : Place) :
    countIn dom (l ++ [p]) q = countIn dom l q + if dom p = dom q then 1 else 0 := by
  simp [countIn, List.countP_append, List.countP_cons, beq_iff_eq]

theorem countIn_congr (dom : Place → List ℕ) (l : List Place) (q q' : Place)
    (h : dom q = dom q') : countIn dom l q = countIn dom l q' := by
  simp [countIn, h]

/-- Region counts stay within one of each other. -/
theorem placeAll_balanced (cands : List Place) (h : cands ≠ []) (n : ℕ) :
    ∀ q₁ ∈ cands, ∀ q₂ ∈ cands,
      countIn (Place.domain .region) (placeAll cands n) q₁ ≤
        countIn (Place.domain .region) (placeAll cands n) q₂ + 1 := by
  induction n with
  | zero => intro q₁ _ q₂ _; simp [placeAll, countIn]
  | succ n ih =>
      intro q₁ hq₁ q₂ hq₂
      obtain ⟨p, hp, hpc, hmin⟩ := choose_spec cands (placeAll cands n) h
      simp only [placeAll, hp, countIn_append]
      have h12 := ih q₁ hq₁ q₂ hq₂
      have hp1 := hmin q₁ hq₁
      have hp2 := hmin q₂ hq₂
      split_ifs with e1 e2 e2
      · omega
      · rw [countIn_congr _ _ q₁ p e1.symm]; omega
      · omega
      · omega

/-- The sum over the candidate regions of their piece counts is the number of pieces. -/
theorem sum_counts (R : Finset (List ℕ)) (dom : Place → List ℕ) :
    ∀ (l : List Place), (∀ p ∈ l, dom p ∈ R) →
      ∑ r ∈ R, l.countP (fun q => dom q == r) = l.length
  | [], _ => by simp
  | x :: xs, h => by
      simp only [List.countP_cons, Finset.sum_add_distrib, List.length_cons, beq_iff_eq]
      rw [sum_counts R dom xs (fun p hp => h p (List.mem_cons_of_mem _ hp))]
      congr 1
      rw [Finset.sum_ite_eq]
      simp [h x List.mem_cons_self]

/-- The regions with a candidate. -/
def regions (cands : List Place) : Finset (List ℕ) :=
  (cands.map (Place.domain .region)).toFinset

theorem perDomainCount_eq_countP (dom : Place → List ℕ) (pl : Placement) (g : List ℕ) :
    perDomainCount dom pl g = pl.countP (fun q => dom q == g) := by
  unfold perDomainCount
  conv_rhs => rw [← List.ofFn_get pl]
  rw [List.countP_ofFn]
  simp

/-- No region holds more than `⌈n / R⌉` pieces. -/
theorem regions_pos (cands : List Place) (h : cands ≠ []) : 0 < (regions cands).card := by
  obtain ⟨c, hc⟩ := List.exists_mem_of_ne_nil cands h
  exact Finset.card_pos.mpr ⟨_, List.mem_toFinset.mpr (List.mem_map_of_mem hc)⟩

/-- No region holds more than `⌈n / R⌉` pieces. -/
theorem placeAll_perRegion_le (cands : List Place) (h : cands ≠ []) (n : ℕ) :
    AtMostPerDomain (Place.domain .region) (placeAll cands n)
      ((n + (regions cands).card - 1) / (regions cands).card) := by
  intro g
  have hR := regions_pos cands h
  rw [perDomainCount_eq_countP]
  rcases Nat.eq_zero_or_pos ((placeAll cands n).countP fun q => Place.domain .region q == g)
    with hM | hM
  · rw [hM]; exact Nat.zero_le _
  -- `g` is the region of some placed piece, hence of a candidate
  obtain ⟨p, hp, hpg⟩ := List.countP_pos_iff.mp hM
  simp only [beq_iff_eq] at hpg
  have hpc := placeAll_mem cands n p hp
  have hcount : ∀ r ∈ regions cands,
      (placeAll cands n).countP (fun q => Place.domain .region q == g) - 1 ≤
        (placeAll cands n).countP (fun q => Place.domain .region q == r) := by
    intro r hr
    obtain ⟨q, hq, rfl⟩ := List.mem_map.mp (List.mem_toFinset.mp hr)
    have := placeAll_balanced cands h n p hpc q hq
    simp only [countIn, hpg] at this
    omega
  have hsum := sum_counts (regions cands) (Place.domain .region) (placeAll cands n)
    (fun p hp => List.mem_toFinset.mpr (List.mem_map_of_mem (placeAll_mem cands n p hp)))
  rw [placeAll_length cands h n] at hsum
  have hgR : g ∈ regions cands := by
    rw [← hpg]; exact List.mem_toFinset.mpr (List.mem_map_of_mem hpc)
  generalize hMdef : (placeAll cands n).countP (fun q => Place.domain .region q == g) = M
    at hM hcount ⊢
  have hrest := Finset.card_nsmul_le_sum ((regions cands).erase g) _ (M - 1)
    (fun r hr => hcount r (Finset.mem_of_mem_erase hr))
  rw [Finset.card_erase_of_mem hgR, smul_eq_mul] at hrest
  rw [← Finset.add_sum_erase _ _ hgR, hMdef] at hsum
  generalize (regions cands).card = R at hR hrest ⊢
  obtain ⟨M', rfl⟩ : ∃ M', M = M' + 1 := ⟨M - 1, by omega⟩
  obtain ⟨R', rfl⟩ : ∃ R', R = R' + 1 := ⟨R - 1, by omega⟩
  rw [Nat.le_div_iff_mul_le hR, show n + (R' + 1) - 1 = n + R' by omega]
  simp only [Nat.add_sub_cancel] at hrest
  nlinarith

/-- The stripe placed by the rule survives the loss of any `f` regions when
`f * ⌈n / R⌉ ≤ m`. -/
theorem placeAll_survives_regions (cands : List Place) (h : cands ≠ []) (r : Ratio) (f : ℕ)
    (hf : f * ((r.n + (regions cands).card - 1) / (regions cands).card) ≤ r.m) :
    SurvivesLevelLosses .region (placeAll cands r.n) r.k f :=
  survivesLevelLosses_of_spread .region _ r (placeAll_length cands h r.n) _ f
    (placeAll_perRegion_le cands h r.n) hf

/-- With at least `n` regions, one piece per region. -/
theorem placeAll_one_per_region (cands : List Place) (h : cands ≠ []) (n : ℕ)
    (hR : n ≤ (regions cands).card) :
    AtMostPerDomain (Place.domain .region) (placeAll cands n) 1 := by
  have := placeAll_perRegion_le cands h n
  have hpos := regions_pos cands h
  intro g
  refine (this g).trans ?_
  rw [Nat.div_le_iff_le_mul_add_pred hpos]
  omega

/-- With at least `n` regions, losing any `m` regions, homes, boxes or disks leaves the stripe
rebuildable. -/
theorem placeAll_survives_all_levels (cands : List Place) (h : cands ≠ []) (r : Ratio)
    (hR : r.n ≤ (regions cands).card) (lvl : Level) :
    SurvivesLevelLosses lvl (placeAll cands r.n) r.k r.m := by
  have h1 := placeAll_one_per_region cands h r.n hR
  have hlen := placeAll_length cands h r.n
  have spread : AtMostPerDomain (Place.domain lvl) (placeAll cands r.n) 1 := by
    cases lvl with
    | region => exact h1
    | home => exact spread_region_to_home _ _ h1
    | box => exact spread_home_to_box _ _ (spread_region_to_home _ _ h1)
    | disk => exact spread_box_to_disk _ _ (spread_home_to_box _ _ (spread_region_to_home _ _ h1))
  exact survivesLevelLosses_of_spread lvl _ r hlen 1 r.m spread (by simp)

/-! ### Finding 1: regions first can share a disk while disks are free -/

def a1 : Place := ⟨1, 1, 1, 1⟩
def b1 : Place := ⟨2, 2, 2, 1⟩
def b2 : Place := ⟨2, 2, 2, 2⟩
def b3 : Place := ⟨2, 2, 2, 3⟩

/-- Two regions: one disk in the first, three disks of one box in the second. A 2+2 stripe goes
to `a1, b1, b2, a1`: two pieces share disk `a1` though `b3` is free. -/
theorem regions_first_shares_disk : placeAll [a1, b1, b2, b3] 4 = [a1, b1, b2, a1] := by
  decide

/-- And then losing `m = 2` places (disks `a1` and `b1`) leaves one piece of the two needed.
"Losing any m places leaves every file rebuildable" does not hold for the regions-first rule
when there are fewer regions than pieces. -/
theorem regions_first_disk_loss :
    (survivors [a1, b1, b2, a1] {a1, b1}).card < 2 := by
  decide

/-- What the rule buys instead: that stripe survives losing either region, which the
distinct-disk placement `a1, b1, b2, b3` does not (losing region 2 leaves one piece). -/
theorem regions_first_region_loss :
    SurvivesLevelLosses .region [a1, b1, b2, a1] 2 1 ∧
      ¬ SurvivesLevelLosses .region [a1, b1, b2, b3] 2 1 := by
  constructor
  · apply survivesLevelLosses_of_spread .region _ ⟨2, 2⟩ rfl 2 1
    · intro g; rw [perDomainCount_eq_countP]
      simp only [List.countP_cons, List.countP_nil, Place.domain, a1, b1, b2, beq_iff_eq]
      split_ifs <;> subst_vars <;> simp_all
    · simp
  · intro hs
    have := hs {[2]} (by simp)
    revert this
    decide

end Storage.PlacementRule
