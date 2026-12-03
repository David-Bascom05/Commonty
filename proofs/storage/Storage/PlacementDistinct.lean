import Storage.PlacementRule
import Storage.Migration
import Storage.EffectiveRatio

/-!
The placement rule as decided (finding 1, resolved): never two pieces of a stripe on one disk.

Each piece goes to a candidate disk that holds no piece of the stripe yet, chosen regions →
homes → boxes → disks as before (`PlacementRule.choose` over the free disks). With `D` distinct
disks and a target ratio `k + m`, `min n D` pieces are stored, at the effective ratio
`Storage.effective r D`, the Rust `effective_ratio` (`Storage/EffectiveRatio.lean`; one disk:
one whole encrypted copy, `1 + 0`). As disks are added the stripe is re-encoded up to the target through the
migration path.

* `placeDistinct_nodup`: at most one piece per disk, always.
* `placeDistinct_length`: `min n D` pieces are stored, `= (effective r D).n`.
* `placeDistinct_durable`, `placeDistinct_rebuild`: losing any `m'` disks leaves `k'` pieces,
  and they rebuild the stripe.
* `placeDistinct_perRegion_le`: the regions bound for the stored pieces: if every region has at
  least `c` disks and `s ≤ R * c`, no region holds more than `c` pieces.
* `placeDistinct_one_per_region`, `placeDistinct_survives_all_levels`: with at least `n`
  regions, one piece per region and every level survives `m` losses.
* `growth_safe_min`, `growth_safe`, `growth_safe_below_k`, `growth_safe_from_k`: the re-encoding
  to the effective ratio for more disks, stopped at any step, survives `min m'₁ m'₂` losses, so
  every loss it survived before when the spare count does not drop: always below `k` disks and
  from `k` on, but not across `D = k` (finding 9).
* `old_counterexample_impossible`: the old `a1, b1, b2, a1` cannot happen.
-/

open Finset

namespace Storage.PlacementDistinct

open PlacementRule

/-- Candidates that hold no piece yet. -/
def free (cands chosen : List Place) : List Place := cands.filter fun q => q ∉ chosen

def placeDistinct (cands : List Place) : ℕ → Placement
  | 0 => []
  | j + 1 =>
      match PlacementRule.choose (free cands (placeDistinct cands j)) (placeDistinct cands j) with
      | some p => placeDistinct cands j ++ [p]
      | none => placeDistinct cands j

/-- Distinct candidate disks. -/
def disks (cands : List Place) : ℕ := cands.toFinset.card

theorem choose_nil (chosen : List Place) : PlacementRule.choose [] chosen = none := by
  simp [PlacementRule.choose, keepMin]

theorem choose_mem {l chosen : List Place} {p : Place} (h : PlacementRule.choose l chosen = some p) : p ∈ l :=
  keepMin_subset _ _ _ (keepMin_subset _ _ _ (keepMin_subset _ _ _
    (keepMin_subset _ _ _ (List.mem_of_mem_head? h))))

theorem placeDistinct_mem (cands : List Place) (j : ℕ) :
    ∀ p ∈ placeDistinct cands j, p ∈ cands := by
  induction j with
  | zero => simp [placeDistinct]
  | succ j ih =>
      intro p hp
      simp only [placeDistinct] at hp
      cases hc : PlacementRule.choose (free cands (placeDistinct cands j)) (placeDistinct cands j) with
      | none => rw [hc] at hp; exact ih p hp
      | some q =>
          rw [hc] at hp
          rcases List.mem_append.mp hp with hp | hp
          · exact ih p hp
          · simp at hp; subst hp
            exact (List.mem_filter.mp (choose_mem hc)).1

/-- Never two pieces on one disk. -/
theorem placeDistinct_nodup (cands : List Place) (j : ℕ) : (placeDistinct cands j).Nodup := by
  induction j with
  | zero => simp [placeDistinct]
  | succ j ih =>
      simp only [placeDistinct]
      cases hc : PlacementRule.choose (free cands (placeDistinct cands j)) (placeDistinct cands j) with
      | none => exact ih
      | some q =>
          have hq := List.mem_filter.mp (choose_mem hc)
          simp only [decide_eq_true_eq] at hq
          exact List.nodup_append.mpr ⟨ih, List.nodup_singleton _,
            fun a ha b hb => by simp at hb; subst hb; rintro rfl; exact hq.2 ha⟩

theorem length_le_disks (cands : List Place) (j : ℕ) :
    (placeDistinct cands j).length ≤ disks cands := by
  rw [← List.toFinset_card_of_nodup (placeDistinct_nodup cands j)]
  exact card_le_card fun p hp =>
    List.mem_toFinset.mpr (placeDistinct_mem cands j p (List.mem_toFinset.mp hp))

theorem free_eq_nil_of_full (cands chosen : List Place) (hsub : ∀ p ∈ chosen, p ∈ cands)
    (hnd : chosen.Nodup) (hlen : disks cands ≤ chosen.length) : free cands chosen = [] := by
  apply List.eq_nil_iff_forall_not_mem.mpr
  intro q hq
  have hq' := List.mem_filter.mp hq
  simp only [decide_eq_true_eq] at hq'
  have hss : chosen.toFinset ⊂ cands.toFinset := by
    refine ⟨fun p hp => List.mem_toFinset.mpr (hsub p (List.mem_toFinset.mp hp)), fun h => ?_⟩
    exact hq'.2 (List.mem_toFinset.mp (h (List.mem_toFinset.mpr hq'.1)))
  have := card_lt_card hss
  rw [List.toFinset_card_of_nodup hnd] at this
  unfold disks at hlen; omega

/-- `min n D` pieces are stored. -/
theorem placeDistinct_length (cands : List Place) (j : ℕ) :
    (placeDistinct cands j).length = min j (disks cands) := by
  induction j with
  | zero => simp [placeDistinct]
  | succ j ih =>
      simp only [placeDistinct]
      by_cases hj : j < disks cands
      · have hne : free cands (placeDistinct cands j) ≠ [] := by
          intro h
          obtain ⟨q, hq⟩ : ∃ q, q ∈ cands ∧ q ∉ placeDistinct cands j := by
            by_contra hall
            push Not at hall
            have := card_le_card (fun p (hp : p ∈ cands.toFinset) =>
              List.mem_toFinset.mpr (hall p (List.mem_toFinset.mp hp)))
            rw [List.toFinset_card_of_nodup (placeDistinct_nodup cands j)] at this
            unfold disks at hj; omega
          have : q ∈ free cands (placeDistinct cands j) := by simp [free, hq.1, hq.2]
          rw [h] at this; simp at this
        obtain ⟨p, hp, _⟩ := choose_spec _ (placeDistinct cands j) hne
        rw [hp, List.length_append, ih]; simp; omega
      · have hnil := free_eq_nil_of_full cands (placeDistinct cands j)
          (placeDistinct_mem cands j) (placeDistinct_nodup cands j) (by rw [ih]; omega)
        rw [hnil, choose_nil, ih]; omega

theorem disks_pos (cands : List Place) (h : cands ≠ []) : 1 ≤ disks cands := by
  obtain ⟨c, hc⟩ := List.exists_mem_of_ne_nil cands h
  exact Finset.card_pos.mpr ⟨c, List.mem_toFinset.mpr hc⟩

/-- The stored pieces are exactly the effective ratio's `k' + m'` (`Storage.effective`, the Rust
`effective_ratio`). -/
theorem placeDistinct_length_eff (cands : List Place) (h : cands ≠ []) (r : Ratio)
    (hk : 1 ≤ r.k) : (placeDistinct cands r.n).length = (effective r (disks cands)).n := by
  rw [placeDistinct_length, effective_n r _ (disks_pos cands h) hk]

/-- Losing any `m'` disks leaves at least `k'` pieces. -/
theorem placeDistinct_durable (cands : List Place) (h : cands ≠ []) (r : Ratio) (hk : 1 ≤ r.k)
    (failed : Finset Place) (hf : failed.card ≤ (effective r (disks cands)).m) :
    (effective r (disks cands)).k ≤ (survivors (placeDistinct cands r.n) failed).card :=
  durability_distinct _ _ (placeDistinct_length_eff cands h r hk) (placeDistinct_nodup cands r.n)
    failed hf

/-- And whenever at least `k'` pieces survive, they rebuild the stripe. -/
theorem placeDistinct_rebuild {F : Type*} [Field F] (cands : List Place) (r : Ratio)
    (pts : Fin (placeDistinct cands r.n).length → F) (hpts : Function.Injective pts)
    (data : Fin (effective r (disks cands)).k → F) (failed : Finset Place)
    (hsurv : (effective r (disks cands)).k ≤ (survivors (placeDistinct cands r.n) failed).card) :
    RS.decode _ pts (survivors (placeDistinct cands r.n) failed) (RS.encode pts data) = data :=
  RS.decode_encode pts hpts data _ hsurv

/-! ### The regions bound for the stored pieces -/

/-- Disks of the candidates in `q`'s region. -/
def capIn (cands : List Place) (q : Place) : ℕ :=
  (cands.toFinset.filter fun x => Place.domain .region x = Place.domain .region q).card

theorem countP_nodup (l : List Place) (hl : l.Nodup) (g : List ℕ) :
    l.countP (fun x => Place.domain .region x == g) =
      (l.toFinset.filter fun x => Place.domain .region x = g).card := by
  rw [List.countP_eq_length_filter, ← List.toFinset_card_of_nodup (hl.filter _)]
  congr 1; ext x; simp

/-- If every region has at least `c` disks and `min n D ≤ R * c`, no region holds more than `c`
of the stored pieces. -/
theorem placeDistinct_perRegion_le (cands : List Place) (n c : ℕ)
    (hcap : ∀ q ∈ cands, c ≤ capIn cands q)
    (hRc : min n (disks cands) ≤ (regions cands).card * c) :
    AtMostPerDomain (Place.domain .region) (placeDistinct cands n) c := by
  suffices key : ∀ j, j ≤ n → ∀ g,
      (placeDistinct cands j).countP (fun x => Place.domain .region x == g) ≤ c by
    intro g; rw [perDomainCount_eq_countP]; exact key n le_rfl g
  intro j
  induction j with
  | zero => intro _ g; simp [placeDistinct]
  | succ j ih =>
      intro hjn g
      have ihj := ih (by omega)
      simp only [placeDistinct]
      cases hc : PlacementRule.choose (free cands (placeDistinct cands j)) (placeDistinct cands j) with
      | none => exact ihj g
      | some p =>
          rw [List.countP_append]
          by_cases hpg : Place.domain .region p = g
          swap
          · simp [hpg]; exact ihj g
          simp only [List.countP_singleton, hpg, beq_self_eq_true, ite_true]
          by_contra hgt
          have hcount : (placeDistinct cands j).countP
              (fun x => Place.domain .region x == g) = c := by have := ihj g; omega
          -- every region already holds at least `c`
          have hfree : free cands (placeDistinct cands j) ≠ [] := by
            intro h; rw [h, choose_nil] at hc; cases hc
          obtain ⟨p', hp', hpmem, hmin⟩ := choose_spec _ (placeDistinct cands j) hfree
          rw [hc] at hp'; cases hp'
          have hall : ∀ r ∈ regions cands, c ≤
              (placeDistinct cands j).countP (fun x => Place.domain .region x == r) := by
            intro r hr
            obtain ⟨q, hq, rfl⟩ := List.mem_map.mp (List.mem_toFinset.mp hr)
            by_cases hqf : ∃ q' ∈ free cands (placeDistinct cands j),
                Place.domain .region q' = Place.domain .region q
            · obtain ⟨q', hq', hqr⟩ := hqf
              have := hmin q' hq'
              simp only [countIn, hpg, hqr] at this
              omega
            · push Not at hqf
              rw [countP_nodup _ (placeDistinct_nodup cands j)]
              refine (hcap q hq).trans (card_le_card fun x hx => ?_)
              simp only [mem_filter, List.mem_toFinset] at hx ⊢
              refine ⟨?_, hx.2⟩
              by_contra hxn
              exact hqf x (by simp [free, hx.1, hxn]) hx.2
          have hsum := sum_counts (regions cands) (Place.domain .region) (placeDistinct cands j)
            (fun x hx => List.mem_toFinset.mpr (List.mem_map_of_mem (placeDistinct_mem cands j x hx)))
          have hge := Finset.card_nsmul_le_sum (regions cands) _ c hall
          rw [smul_eq_mul, hsum, placeDistinct_length] at hge
          have : j < disks cands := by
            by_contra hd
            have := free_eq_nil_of_full cands (placeDistinct cands j) (placeDistinct_mem cands j)
              (placeDistinct_nodup cands j) (by rw [placeDistinct_length]; omega)
            exact hfree this
          have : min j (disks cands) < min n (disks cands) := by omega
          omega

theorem capIn_pos (cands : List Place) (q : Place) (hq : q ∈ cands) : 1 ≤ capIn cands q :=
  Finset.card_pos.mpr ⟨q, by simp [hq]⟩

/-- With at least `n` regions, one stored piece per region. -/
theorem placeDistinct_one_per_region (cands : List Place) (n : ℕ)
    (hR : n ≤ (regions cands).card) :
    AtMostPerDomain (Place.domain .region) (placeDistinct cands n) 1 :=
  placeDistinct_perRegion_le cands n 1 (fun q hq => capIn_pos cands q hq) (by omega)

/-- Stored pieces survive `f` region losses when the regions bound `c` gives `f * c ≤ m'`. -/
theorem placeDistinct_survives_regions (cands : List Place) (h : cands ≠ []) (r : Ratio)
    (hk : 1 ≤ r.k) (c f : ℕ)
    (hcap : ∀ q ∈ cands, c ≤ capIn cands q)
    (hRc : min r.n (disks cands) ≤ (regions cands).card * c)
    (hf : f * c ≤ (effective r (disks cands)).m) :
    SurvivesLevelLosses .region (placeDistinct cands r.n) (effective r (disks cands)).k f :=
  survivesLevelLosses_of_spread .region _ _ (placeDistinct_length_eff cands h r hk) c f
    (placeDistinct_perRegion_le cands r.n c hcap hRc) hf

/-- With at least `n` regions every level survives `m` losses, at the target ratio. -/
theorem placeDistinct_survives_all_levels (cands : List Place) (r : Ratio)
    (hR : r.n ≤ (regions cands).card) (lvl : Level) :
    SurvivesLevelLosses lvl (placeDistinct cands r.n) r.k r.m := by
  have hD : r.n ≤ disks cands := by
    refine hR.trans ?_
    unfold disks
    refine le_trans (card_le_card (t := cands.toFinset.image (Place.domain .region))
      fun g hg => ?_) card_image_le
    obtain ⟨q, hq, rfl⟩ := List.mem_map.mp (List.mem_toFinset.mp hg)
    exact mem_image.mpr ⟨q, List.mem_toFinset.mpr hq, rfl⟩
  have hlen : (placeDistinct cands r.n).length = r.n := by
    rw [placeDistinct_length]; omega
  have h1 := placeDistinct_one_per_region cands r.n hR
  have spread : AtMostPerDomain (Place.domain lvl) (placeDistinct cands r.n) 1 := by
    cases lvl with
    | region => exact h1
    | home => exact spread_region_to_home _ _ h1
    | box => exact spread_home_to_box _ _ (spread_region_to_home _ _ h1)
    | disk => exact spread_box_to_disk _ _ (spread_home_to_box _ _ (spread_region_to_home _ _ h1))
  exact survivesLevelLosses_of_spread lvl _ r hlen 1 r.m spread (by simp)

/-! ### Growth to the target ratio -/

/-- Growth: the stripe stored at the effective ratio for its `D₁ = disks cands` disks is
re-encoded to the effective ratio for `D₂` disks through the migration steps. At every reachable
point, stopped there or not, it survives the loss of any `min m'₁ m'₂` disks: every loss it
survived before, whenever the new spare count is not lower (`growth_safe`). -/
theorem growth_safe_min (cands : List Place) (h : cands ≠ []) (r : Ratio) (hk : 1 ≤ r.k)
    (D₂ : ℕ) (s : Migration.State)
    (hs : Migration.Reachable (effective r (disks cands)) (effective r D₂)
      (placeDistinct cands r.n) s)
    (failed : Finset Place)
    (hf : failed.card ≤ min (effective r (disks cands)).m (effective r D₂).m) :
    Migration.Rebuildable (effective r (disks cands)) (effective r D₂) s failed :=
  Migration.migration_safe _ _ _ (placeDistinct_nodup cands r.n)
    (placeDistinct_length_eff cands h r hk) s hs failed hf

/-- Growth never has a moment with less durability than before, when the new spare count is
not lower. -/
theorem growth_safe (cands : List Place) (h : cands ≠ []) (r : Ratio) (hk : 1 ≤ r.k) (D₂ : ℕ)
    (hm : (effective r (disks cands)).m ≤ (effective r D₂).m) (s : Migration.State)
    (hs : Migration.Reachable (effective r (disks cands)) (effective r D₂)
      (placeDistinct cands r.n) s)
    (failed : Finset Place) (hf : failed.card ≤ (effective r (disks cands)).m) :
    Migration.Rebuildable (effective r (disks cands)) (effective r D₂) s failed :=
  growth_safe_min cands h r hk D₂ s hs failed (le_min hf (hf.trans hm))

/-- Growing while staying below `k` disks is safe at every step. -/
theorem growth_safe_below_k (cands : List Place) (h : cands ≠ []) (r : Ratio) (hk : 1 ≤ r.k)
    (D₂ : ℕ) (hD : disks cands ≤ D₂) (hD₂ : D₂ < r.k) (s : Migration.State)
    (hs : Migration.Reachable (effective r (disks cands)) (effective r D₂)
      (placeDistinct cands r.n) s)
    (failed : Finset Place) (hf : failed.card ≤ (effective r (disks cands)).m) :
    Migration.Rebuildable (effective r (disks cands)) (effective r D₂) s failed :=
  growth_safe cands h r hk D₂
    (effective_spare_mono_below_k r hk (disks_pos cands h) hD hD₂) s hs failed hf

/-- Growing from `k` disks on is safe at every step. -/
theorem growth_safe_from_k (cands : List Place) (h : cands ≠ []) (r : Ratio) (hk : 1 ≤ r.k)
    (D₂ : ℕ) (hk₁ : r.k ≤ disks cands) (hD : disks cands ≤ D₂) (s : Migration.State)
    (hs : Migration.Reachable (effective r (disks cands)) (effective r D₂)
      (placeDistinct cands r.n) s)
    (failed : Finset Place) (hf : failed.card ≤ (effective r (disks cands)).m) :
    Migration.Rebuildable (effective r (disks cands)) (effective r D₂) s failed :=
  growth_safe cands h r hk D₂ (effective_spare_mono_from_k r hk₁ hD) s hs failed hf

/-- Under the proportional rule (`Storage.effectiveProp`, the suggested fix of finding 9) growth
is safe at every step for any number of added disks, `D = k` included. -/
theorem growthProp_safe (cands : List Place) (h : cands ≠ []) (r : Ratio) (hk : 1 ≤ r.k)
    (D₂ : ℕ) (hD : disks cands ≤ D₂) (s : Migration.State)
    (hs : Migration.Reachable (effectiveProp r (disks cands)) (effectiveProp r D₂)
      (placeDistinct cands r.n) s)
    (failed : Finset Place) (hf : failed.card ≤ (effectiveProp r (disks cands)).m) :
    Migration.Rebuildable (effectiveProp r (disks cands)) (effectiveProp r D₂) s failed :=
  Migration.migration_safe _ _ _ (placeDistinct_nodup cands r.n)
    (by rw [placeDistinct_length, effectiveProp_n r _ (disks_pos cands h) hk]) s hs failed
    (le_min hf (hf.trans (effectiveProp_spare_mono r hk (disks_pos cands h) hD)))

/-- Under the safety-first rule (`Storage.effectiveSafe`, what the code does) growth is safe at
every step for any number of added disks. -/
theorem growthSafe_safe (cands : List Place) (h : cands ≠ []) (r : Ratio)
    (D₂ : ℕ) (hD : disks cands ≤ D₂) (s : Migration.State)
    (hs : Migration.Reachable (effectiveSafe r (disks cands)) (effectiveSafe r D₂)
      (placeDistinct cands r.n) s)
    (failed : Finset Place) (hf : failed.card ≤ (effectiveSafe r (disks cands)).m) :
    Migration.Rebuildable (effectiveSafe r (disks cands)) (effectiveSafe r D₂) s failed :=
  Migration.migration_safe _ _ _ (placeDistinct_nodup cands r.n)
    (by rw [placeDistinct_length, effectiveSafe_n r _ (disks_pos cands h)]) s hs failed
    (le_min hf (hf.trans (effectiveSafe_spare_mono r hD)))

/-- The old rule's `a1, b1, b2, a1` cannot happen: the new rule places `a1, b1, b2, b3`. -/
theorem old_counterexample_impossible :
    placeDistinct [a1, b1, b2, b3] 4 = [a1, b1, b2, b3] ∧
      ∀ cands n, placeDistinct cands n ≠ [a1, b1, b2, a1] := by
  refine ⟨by decide, fun cands n h => ?_⟩
  have := placeDistinct_nodup cands n
  rw [h] at this
  simp [a1, b1, b2] at this

end Storage.PlacementDistinct
