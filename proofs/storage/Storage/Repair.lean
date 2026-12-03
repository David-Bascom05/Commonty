import Storage.Basic

/-!
Properties 2 and 3: repair never makes things worse, and repair finishes, by exactly one box.

The model is one stripe of `n = k + m` pieces (stripes repair independently).

* `loc i` is the signed sibling list: the box piece `i` is recorded on.
* `up b` is the shared view of which boxes answer (a silent box is down).
* `claim i` is the Worker's repair lease for piece `i`: the box allowed to commit its rebuild.
* `stray` lists copies that exist but are not in the sibling list: rebuilds written and not
  committed, and old copies on a box that went silent and whose piece was rebuilt elsewhere.
  Cleanup removes them.

Steps, in any order: a box fails or returns; the Worker grants a lease to a box holding a live
sibling, or lets a lease expire; a box writes a rebuilt copy (it may never commit: an
interrupted repair); the lease holder commits its rebuild onto an up box holding no sibling;
cleanup removes a stray copy.
-/

open Finset

namespace Storage.Repair

abbrev BoxId := ℕ

structure State (n : ℕ) where
  loc : Fin n → BoxId
  up : BoxId → Bool
  claim : Fin n → Option BoxId
  stray : List (BoxId × Fin n)

variable {n : ℕ}

/-- Piece `i` is live when the box recorded for it answers. -/
def live (s : State n) (i : Fin n) : Prop := s.up (s.loc i) = true

instance (s : State n) (i : Fin n) : Decidable (live s i) := by unfold live; infer_instance

def liveSet (s : State n) : Finset (Fin n) := univ.filter (live s)

def liveCount (s : State n) : ℕ := (liveSet s).card

/-- Pieces to rebuild. -/
def missingCount (s : State n) : ℕ := n - liveCount s

/-- The stripe's spare count: live pieces beyond the `k` it needs (0 when it has none). -/
def spare (k : ℕ) (s : State n) : ℕ := liveCount s - k

/-- `b` holds a live sibling of the stripe. -/
def holdsLive (s : State n) (b : BoxId) : Prop := ∃ j, live s j ∧ s.loc j = b

inductive Label (n : ℕ) where
  | fail (b : BoxId)
  | recover (b : BoxId)
  | grant (i : Fin n) (b : BoxId)
  | expire (i : Fin n)
  | write (i : Fin n) (b target : BoxId)
  | commit (i : Fin n) (b target : BoxId)
  | cleanup (x : BoxId × Fin n)

def Label.isFail : Label n → Prop
  | .fail _ => True
  | _ => False

def Label.isCommit : Label n → Prop
  | .commit _ _ _ => True
  | _ => False

/-- One step of the system. `k` is the number of pieces a rebuild needs. -/
inductive Step (k : ℕ) : State n → Label n → State n → Prop
  | fail (s : State n) (b : BoxId) :
      Step k s (.fail b) { s with up := Function.update s.up b false }
  | recover (s : State n) (b : BoxId) :
      Step k s (.recover b) { s with up := Function.update s.up b true }
  | grant (s : State n) (i : Fin n) (b : BoxId) :
      s.claim i = none → ¬ live s i → s.up b = true → holdsLive s b →
      Step k s (.grant i b) { s with claim := Function.update s.claim i (some b) }
  | expire (s : State n) (i : Fin n) :
      Step k s (.expire i) { s with claim := Function.update s.claim i none }
  | write (s : State n) (i : Fin n) (b target : BoxId) :
      Step k s (.write i b target) { s with stray := (target, i) :: s.stray }
  | commit (s : State n) (i : Fin n) (b target : BoxId) :
      s.claim i = some b → ¬ live s i → k ≤ liveCount s → s.up target = true →
      target ∉ Set.range s.loc →
      Step k s (.commit i b target)
        { s with loc := Function.update s.loc i target,
                 claim := Function.update s.claim i none,
                 stray := (s.loc i, i) :: s.stray }
  | cleanup (s : State n) (x : BoxId × Fin n) :
      x ∈ s.stray → Step k s (.cleanup x) { s with stray := s.stray.erase x }

/-! ### Property 2: no step but a failure lowers the live count -/

theorem liveCount_mono_of_live_imp (s s' : State n) (h : ∀ i, live s i → live s' i) :
    liveCount s ≤ liveCount s' := by
  apply Finset.card_le_card
  intro i hi
  simp only [liveSet, mem_filter, mem_univ, true_and] at hi ⊢
  exact h i hi

/-- Commit makes the rebuilt piece live and leaves the others as they were. -/
theorem commit_live (s : State n) (i : Fin n) (target : BoxId) (hup : s.up target = true)
    (j : Fin n) :
    live { s with loc := Function.update s.loc i target } j ↔ (j = i ∨ live s j) := by
  simp only [live]
  by_cases hji : j = i
  · subst hji; simp [hup]
  · simp [hji]

/-- Property 2: every step that is not a box failing keeps every live piece live. Interrupted
repairs (`write` with no `commit`), lease grants and expiries, returning boxes and cleanup
change no live piece; a commit adds one. -/
theorem step_preserves_live {k : ℕ} {s s' : State n} {l : Label n} (hs : Step k s l s')
    (hl : ¬ l.isFail) : ∀ j, live s j → live s' j := by
  intro j hj
  cases hs with
  | fail => exact absurd trivial hl
  | recover b =>
      simp only [live] at hj ⊢
      by_cases hb : s.loc j = b
      · rw [hb]; simp
      · rw [Function.update_of_ne hb]; exact hj
  | grant => exact hj
  | expire => exact hj
  | write => exact hj
  | commit i b target _ hi _ hup hfree =>
      exact (commit_live s i target hup j).mpr (Or.inr hj)
  | cleanup => exact hj

theorem step_liveCount_mono {k : ℕ} {s s' : State n} {l : Label n} (hs : Step k s l s')
    (hl : ¬ l.isFail) : liveCount s ≤ liveCount s' :=
  liveCount_mono_of_live_imp s s' (step_preserves_live hs hl)

/-- Property 2 in the design's words: no repair step lowers a stripe's spare count. -/
theorem step_spare_mono {k : ℕ} {s s' : State n} {l : Label n} (hs : Step k s l s')
    (hl : ¬ l.isFail) : spare k s ≤ spare k s' := by
  unfold spare; have := step_liveCount_mono hs hl; omega

/-- A commit raises the live count by exactly one. -/
theorem commit_liveCount {k : ℕ} {s s' : State n} {i : Fin n} {b t : BoxId}
    (hs : Step k s (.commit i b t) s') : liveCount s' = liveCount s + 1 := by
  cases hs with
  | commit _ _ _ _ hi _ hup hfree =>
    unfold liveCount liveSet
    have : univ.filter (live { s with loc := Function.update s.loc i t,
                                       claim := Function.update s.claim i none,
                                       stray := (s.loc i, i) :: s.stray }) =
        insert i (univ.filter (live s)) := by
      ext j
      simp only [mem_filter, mem_univ, true_and, mem_insert]
      exact commit_live s i t hup j
    rw [this, card_insert_of_notMem]
    simpa using hi

/-- A failure loses at most the pieces on that one box; with distinct boxes, at most one. -/
theorem fail_liveCount {k : ℕ} {s s' : State n} {b : BoxId} (hs : Step k s (.fail b) s')
    (hinj : Function.Injective s.loc) : liveCount s ≤ liveCount s' + 1 := by
  cases hs with
  | fail =>
    unfold liveCount liveSet
    have hsub : univ.filter (live s) ⊆
        (univ.filter fun j => s.loc j = b) ∪
          (univ.filter (live { s with up := Function.update s.up b false })) := by
      intro j hj
      simp only [mem_filter, mem_univ, true_and, live, mem_union] at hj ⊢
      by_cases hb : s.loc j = b
      · exact Or.inl hb
      · right; rw [Function.update_of_ne hb]; exact hj
    have hone : (univ.filter fun j => s.loc j = b).card ≤ 1 := by
      rw [card_le_one]; intro x hx y hy
      simp only [mem_filter, mem_univ, true_and] at hx hy
      exact hinj (hx.trans hy.symm)
    calc (univ.filter (live s)).card ≤ _ := card_le_card hsub
      _ ≤ _ := card_union_le _ _
      _ ≤ _ := by omega

/-! ### Invariant: the sibling list names distinct boxes -/

theorem step_preserves_injective {k : ℕ} {s s' : State n} {l : Label n} (hs : Step k s l s')
    (hinj : Function.Injective s.loc) : Function.Injective s'.loc := by
  cases hs with
  | commit i b target _ _ _ _ hfree =>
      intro x y hxy
      simp only at hxy
      by_cases hx : x = i <;> by_cases hy : y = i
      · rw [hx, hy]
      · subst hx; rw [Function.update_self, Function.update_of_ne hy] at hxy
        exact absurd ⟨y, hxy.symm⟩ hfree
      · subst hy; rw [Function.update_self, Function.update_of_ne hx] at hxy
        exact absurd ⟨x, hxy⟩ hfree
      · rw [Function.update_of_ne hx, Function.update_of_ne hy] at hxy; exact hinj hxy
  | _ => exact hinj

/-! ### Property 3a: one rebuilder per missing piece -/

/-- At any moment at most one box may commit a rebuild of piece `i`: the lease holder. -/
def mayCommit (s : State n) (b : BoxId) (i : Fin n) : Prop := s.claim i = some b

theorem at_most_one_committer (s : State n) (i : Fin n) (b₁ b₂ : BoxId)
    (h₁ : mayCommit s b₁ i) (h₂ : mayCommit s b₂ i) : b₁ = b₂ := by
  unfold mayCommit at h₁ h₂; rw [h₁] at h₂; exact Option.some.inj h₂

/-- A committed rebuild was done by the lease holder. -/
theorem commit_by_lease_holder {k : ℕ} {s s' : State n} {i : Fin n} {b t : BoxId}
    (hs : Step k s (.commit i b t) s') : mayCommit s b i := by
  cases hs with
  | commit _ _ _ hc => exact hc

/-- A commit makes the piece live, so a second commit of the same piece needs it to go
missing again first: one rebuild per time a piece goes missing. -/
theorem commit_makes_live {k : ℕ} {s s' : State n} {i : Fin n} {b t : BoxId}
    (hs : Step k s (.commit i b t) s') : live s' i := by
  cases hs with
  | commit _ _ _ _ _ _ hup hfree => exact (commit_live s i t hup i).mpr (Or.inl rfl)

theorem commit_needs_missing {k : ℕ} {s s' : State n} {i : Fin n} {b t : BoxId}
    (hs : Step k s (.commit i b t) s') : ¬ live s i := by
  cases hs with
  | commit _ _ _ _ hi => exact hi

/-- In any run, between two commits of piece `i` there is a moment when piece `i` is missing
(it is missing just before the second). And just after the first, it is live. -/
theorem no_duplicate_rebuild {k : ℕ} (σ : ℕ → State n) (ℓ : ℕ → Label n)
    (hrun : ∀ t, Step k (σ t) (ℓ t) (σ (t + 1))) (i : Fin n) (t₁ t₂ : ℕ) (b₁ b₂ x₁ x₂ : BoxId)
    (h₁ : ℓ t₁ = .commit i b₁ x₁) (h₂ : ℓ t₂ = .commit i b₂ x₂) (hlt : t₁ < t₂) :
    live (σ (t₁ + 1)) i ∧ ¬ live (σ t₂) i ∧ t₁ + 1 ≤ t₂ := by
  have s1 := hrun t₁; rw [h₁] at s1
  have s2 := hrun t₂; rw [h₂] at s2
  exact ⟨commit_makes_live s1, commit_needs_missing s2, hlt⟩

/-! ### One committed rebuild per lease, whatever the boxes' views -/

/-- Only a grant of piece `i` sets its lease: every other step keeps "no lease" for `i`. -/
theorem claim_none_preserved {k : ℕ} {s s' : State n} {l : Label n} (hs : Step k s l s')
    (i : Fin n) (hl : ∀ b, l ≠ .grant i b) (h : s.claim i = none) : s'.claim i = none := by
  cases hs with
  | grant i' b _ _ _ _ =>
      simp only
      by_cases hi : i = i'
      · subst hi; exact absurd rfl (hl b)
      · rw [Function.update_of_ne hi]; exact h
  | expire i' =>
      simp only
      by_cases hi : i = i'
      · subst hi; simp
      · rw [Function.update_of_ne hi]; exact h
  | commit i' b t _ _ _ _ _ =>
      simp only
      by_cases hi : i = i'
      · subst hi; simp
      · rw [Function.update_of_ne hi]; exact h
  | _ => exact h

/-- A commit clears the piece's lease. -/
theorem commit_clears_claim {k : ℕ} {s s' : State n} {i : Fin n} {b t : BoxId}
    (hs : Step k s (.commit i b t) s') : s'.claim i = none := by
  cases hs with
  | commit => simp

/-- Between two commits of piece `i` the arbiter granted a new lease for `i`. Boxes may hold
any views at all: the grant and commit steps read only the arbiter's lease, so each lease yields
at most one committed rebuild. -/
theorem grant_between_commits {k : ℕ} (σ : ℕ → State n) (ℓ : ℕ → Label n)
    (hrun : ∀ t, Step k (σ t) (ℓ t) (σ (t + 1))) (i : Fin n) (t₁ t₂ : ℕ) (b₁ b₂ x₁ x₂ : BoxId)
    (h₁ : ℓ t₁ = .commit i b₁ x₁) (h₂ : ℓ t₂ = .commit i b₂ x₂) (hlt : t₁ < t₂) :
    ∃ t, t₁ < t ∧ t < t₂ ∧ ∃ b, ℓ t = .grant i b := by
  by_contra hno
  push Not at hno
  have s1 := hrun t₁; rw [h₁] at s1
  have hnone : ∀ d, t₁ + 1 + d ≤ t₂ → (σ (t₁ + 1 + d)).claim i = none := by
    intro d; induction d with
    | zero => intro _; exact commit_clears_claim s1
    | succ d ih =>
        intro hd
        have := hrun (t₁ + 1 + d)
        exact claim_none_preserved this i
          (fun b hb => hno (t₁ + 1 + d) (by omega) (by omega) b hb) (ih (by omega))
  have s2 := hrun t₂; rw [h₂] at s2
  have hc := commit_by_lease_holder s2
  unfold mayCommit at hc
  have := hnone (t₂ - (t₁ + 1)) (by omega)
  rw [show t₁ + 1 + (t₂ - (t₁ + 1)) = t₂ by omega] at this
  rw [this] at hc; cases hc

/-! The fixed rule a box uses to decide whether it should ask for the lease: the holder of the
next live sibling after the missing piece, in sibling-list order. -/

/-- The index whose holder rebuilds missing piece `i`: the first live sibling after `i`,
wrapping around. -/
def repairerIdx (s : State n) (i : Fin n) : Option (Fin n) :=
  ((List.finRange n).rotate (i.val + 1)).find? (fun j => decide (live s j))

def repairer (s : State n) (i : Fin n) : Option BoxId := (repairerIdx s i).map s.loc

/-- Box `b`, looking at its own view `v`, decides it should rebuild piece `i`. -/
def thinksRepairer (v : State n) (b : BoxId) (i : Fin n) : Prop :=
  ¬ live v i ∧ repairer v i = some b

theorem unique_repairer_same_view (v : State n) (i : Fin n) (b₁ b₂ : BoxId)
    (h₁ : thinksRepairer v b₁ i) (h₂ : thinksRepairer v b₂ i) : b₁ = b₂ := by
  have := h₁.2.symm.trans h₂.2; exact Option.some.inj this

/-- When some sibling is live, the rule names a box, and that box holds a live sibling. -/
theorem repairer_exists (s : State n) (i : Fin n) (j : Fin n) (hj : live s j) :
    ∃ b, repairer s i = some b ∧ holdsLive s b := by
  unfold repairer repairerIdx
  have hmem : j ∈ (List.finRange n).rotate (i.val + 1) := by
    rw [List.mem_rotate]; exact List.mem_finRange j
  cases hfind : ((List.finRange n).rotate (i.val + 1)).find? (fun j => decide (live s j)) with
  | none =>
      rw [List.find?_eq_none] at hfind
      exact absurd (by simpa using hj) (hfind j hmem)
  | some j' =>
      have := List.find?_some hfind
      exact ⟨s.loc j', rfl, j', by simpa using this, rfl⟩

/-- Same views, one repairer: if every box sees the same state, exactly one box decides to
rebuild a missing piece (when any sibling is live). -/
theorem exactly_one_repairer (s : State n) (views : BoxId → State n) (hsame : ∀ b, views b = s)
    (i : Fin n) (hi : ¬ live s i) (j : Fin n) (hj : live s j) :
    ∃ b, thinksRepairer (views b) b i ∧ ∀ b', thinksRepairer (views b') b' i → b' = b := by
  obtain ⟨b, hb, _⟩ := repairer_exists s i j hj
  refine ⟨b, by rw [hsame]; exact ⟨hi, hb⟩, fun b' hb' => ?_⟩
  rw [hsame] at hb'
  exact Option.some.inj (hb'.2.symm.trans hb)

/-- The rule alone is not enough when views differ (a box that has not yet seen another fall
silent): here boxes 20 and 30 both decide to rebuild piece 0. The Worker's lease is what makes
the rebuild happen once (`at_most_one_committer`). -/
def divergentA : State 3 :=
  { loc := ![10, 20, 30], up := fun b => b == 20, claim := fun _ => none, stray := [] }

def divergentB : State 3 :=
  { loc := ![10, 20, 30], up := fun b => b == 30, claim := fun _ => none, stray := [] }

theorem divergent_views_two_repairers :
    thinksRepairer divergentA 20 0 ∧ thinksRepairer divergentB 30 0 := by
  refine ⟨⟨?_, ?_⟩, ⟨?_, ?_⟩⟩ <;> decide

/-! ### Property 3b: repair finishes -/

/-- Repair can make progress: some piece is missing, the stripe can be rebuilt, some box holds a
live sibling, and some up box holds no sibling. -/
def RepairPossible (k : ℕ) (s : State n) : Prop :=
  (∃ i, ¬ live s i) ∧ k ≤ liveCount s ∧ (∃ b, holdsLive s b) ∧
    ∃ t, s.up t = true ∧ t ∉ Set.range s.loc

theorem missingCount_pos_iff (s : State n) : 0 < missingCount s ↔ ∃ i, ¬ live s i := by
  unfold missingCount liveCount liveSet
  constructor
  · intro h
    by_contra hall
    push Not at hall
    have : univ.filter (live s) = univ := by
      ext j; simp [hall j]
    rw [this, card_univ, Fintype.card_fin] at h; omega
  · rintro ⟨i, hi⟩
    have : (univ.filter (live s)).card < (univ : Finset (Fin n)).card :=
      card_lt_card (filter_ssubset.mpr ⟨i, mem_univ _, hi⟩)
    rw [card_univ, Fintype.card_fin] at this; omega

/-- With at least `n` up boxes, a missing piece and enough live pieces, repair is possible. -/
theorem repairPossible_of (k : ℕ) (hk : 1 ≤ k) (s : State n) (U : Finset BoxId)
    (hU : n ≤ U.card) (hup : ∀ b ∈ U, s.up b = true) (hmiss : ∃ i, ¬ live s i)
    (hlive : k ≤ liveCount s) : RepairPossible k s := by
  refine ⟨hmiss, hlive, ?_, ?_⟩
  · have : 0 < (liveSet s).card := by unfold liveCount at hlive; omega
    obtain ⟨j, hj⟩ := Finset.card_pos.mp this
    exact ⟨s.loc j, j, by simpa [liveSet] using hj, rfl⟩
  · obtain ⟨i, hi⟩ := hmiss
    have hsub : U ∩ univ.image s.loc ⊆ (univ.erase i).image s.loc := by
      intro x hx
      simp only [mem_inter, mem_image, mem_univ, true_and, mem_erase] at hx ⊢
      obtain ⟨hxU, j, rfl⟩ := hx
      exact ⟨j, ⟨fun hji => by subst hji; exact hi (hup _ hxU), trivial⟩, rfl⟩
    have hcard : (U ∩ univ.image s.loc).card < U.card := by
      calc (U ∩ univ.image s.loc).card ≤ ((univ.erase i).image s.loc).card := card_le_card hsub
        _ ≤ (univ.erase i).card := card_image_le
        _ = n - 1 := by rw [card_erase_of_mem (mem_univ _), card_univ, Fintype.card_fin]
        _ < n := by have := i.isLt; omega
        _ ≤ U.card := hU
    obtain ⟨t, htU, htn⟩ : ∃ t ∈ U, t ∉ U ∩ univ.image s.loc := by
      by_contra hall; push Not at hall
      exact absurd (card_le_card (show U ⊆ U ∩ univ.image s.loc from hall)) (by omega)
    refine ⟨t, hup t htU, ?_⟩
    rintro ⟨j, hj⟩
    exact htn (mem_inter.mpr ⟨htU, mem_image.mpr ⟨j, mem_univ _, hj⟩⟩)

/-- Steps other than failures never take a box down. -/
theorem step_preserves_up {k : ℕ} {s s' : State n} {l : Label n} (hs : Step k s l s')
    (hl : ¬ l.isFail) (b : BoxId) (hb : s.up b = true) : s'.up b = true := by
  cases hs with
  | fail => exact absurd trivial hl
  | recover b' =>
      simp only
      by_cases h : b = b'
      · subst h; simp
      · rw [Function.update_of_ne h]; exact hb
  | _ => exact hb

/-- The fairness assumption about a run from time `T` on: no box fails any more, at least `n`
boxes are up, the stripe can still be rebuilt, and whenever repair is possible some rebuild is
eventually committed (the Worker grants leases and lease holders finish or their lease expires
and another box gets one). -/
structure Fair (k : ℕ) (σ : ℕ → State n) (ℓ : ℕ → Label n) (T : ℕ) (U : Finset BoxId) :
    Prop where
  noFail : ∀ t, T ≤ t → ¬ (ℓ t).isFail
  enoughBoxes : n ≤ U.card
  boxesUp : ∀ b ∈ U, (σ T).up b = true
  rebuildable : k ≤ liveCount (σ T)
  progress : ∀ t, T ≤ t → RepairPossible k (σ t) → ∃ t', t ≤ t' ∧ (ℓ t').isCommit

theorem liveCount_le_n (s : State n) : liveCount s ≤ n := by
  unfold liveCount liveSet
  calc _ ≤ (univ : Finset (Fin n)).card := card_filter_le _ _
    _ = n := by simp

section run

variable {k : ℕ} (σ : ℕ → State n) (ℓ : ℕ → Label n) (hrun : ∀ t, Step k (σ t) (ℓ t) (σ (t + 1)))
  {T : ℕ} {U : Finset BoxId}
include hrun

theorem liveCount_mono_after (hfair : Fair k σ ℓ T U) :
    ∀ d t, T ≤ t → liveCount (σ t) ≤ liveCount (σ (t + d)) := by
  intro d; induction d with
  | zero => intro t _; exact le_rfl
  | succ d ih =>
      intro t ht
      exact (ih t ht).trans (step_liveCount_mono (hrun (t + d)) (hfair.noFail _ (by omega)))

theorem up_after (hfair : Fair k σ ℓ T U) :
    ∀ d, ∀ b ∈ U, (σ (T + d)).up b = true := by
  intro d; induction d with
  | zero => exact hfair.boxesUp
  | succ d ih =>
      intro b hb
      exact step_preserves_up (hrun (T + d)) (hfair.noFail _ (by omega)) b (ih b hb)

/-- Property 3b: under `Fair`, the stripe gets back to all `n` pieces live, and stays there. -/
theorem repair_finishes (hk : 1 ≤ k) (hfair : Fair k σ ℓ T U) :
    ∃ t, T ≤ t ∧ ∀ t', t ≤ t' → liveCount (σ t') = n := by
  have mono : ∀ t t', T ≤ t → t ≤ t' → liveCount (σ t) ≤ liveCount (σ t') := by
    intro t t' ht htt'
    obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le htt'
    exact liveCount_mono_after σ ℓ hrun hfair d t ht
  have upAll : ∀ t, T ≤ t → ∀ b ∈ U, (σ t).up b = true := by
    intro t ht
    obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le ht
    exact up_after σ ℓ hrun hfair d
  -- by induction on the number of missing pieces
  have key : ∀ d t, T ≤ t → missingCount (σ t) ≤ d → ∃ t', t ≤ t' ∧ missingCount (σ t') = 0 := by
    intro d; induction d with
    | zero => intro t _ h; exact ⟨t, le_rfl, by omega⟩
    | succ d ih =>
        intro t ht hd
        by_cases h0 : missingCount (σ t) = 0
        · exact ⟨t, le_rfl, h0⟩
        have hmiss := (missingCount_pos_iff (σ t)).mp (by omega)
        have hposs : RepairPossible k (σ t) :=
          repairPossible_of k hk (σ t) U hfair.enoughBoxes (upAll t ht) hmiss
            (hfair.rebuildable.trans (mono T t le_rfl ht))
        obtain ⟨t', htt', hc⟩ := hfair.progress t ht hposs
        cases hl : ℓ t' with
        | commit i b x =>
            have hstep := hrun t'; rw [hl] at hstep
            have h1 := commit_liveCount hstep
            have h2 := mono t t' ht htt'
            have h3 := liveCount_le_n (σ (t' + 1))
            obtain ⟨t'', h4, h5⟩ := ih (t' + 1) (by omega) (by unfold missingCount at *; omega)
            exact ⟨t'', by omega, h5⟩
        | _ => rw [hl] at hc; exact absurd hc id
  obtain ⟨t, ht, h0⟩ := key n T le_rfl (by unfold missingCount; omega)
  refine ⟨t, ht, fun t' htt' => ?_⟩
  have := mono t t' (by omega) htt'
  have := liveCount_le_n (σ t')
  unfold missingCount at h0
  have := liveCount_le_n (σ t)
  omega

end run

end Storage.Repair
