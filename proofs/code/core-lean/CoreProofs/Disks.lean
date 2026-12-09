import CoreProofs.Place
import CoreProofs.Durable
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

/-! A box with several data disks is several places, one a disk (core/storage/core/src/disks.rs).
Proved here: disk 0's place is the box's own, so holder records from before stay valid; a box's
disks are distinct places; a place maps back to its box and disk; a box from before disks were
places is one disk; and one failed disk loses at most one piece of a stripe, which stays
rebuildable. -/

theorem u64_eq_of_bv (x y : U64) (h : x.bv = y.bv) : x = y := by
  cases x; cases y; simp_all

/-- A disk's place as bits: the box's own id plus the disk number times an odd constant. -/
def dp (base d : U64) : BitVec 64 := base.bv + d.bv * disks.STEP.bv

@[step]
theorem disks.disk_place_spec (base d : U64) :
    disks.disk_place base d ⦃ r => r.bv = dp base d ⦄ := by
  unfold disks.disk_place dp
  split
  · rename_i h; subst h; simp
  · simp [lift]

/-- Item 2, compatibility: disk 0 of a box is the place the box was before disks were places. -/
theorem disks.disk_place_zero (base : U64) : disks.disk_place base 0#u64 = ok base := by
  unfold disks.disk_place; simp

theorem step_inj_fin : ∀ x y : Fin 16,
    BitVec.ofNat 64 x.val * 11400714819323198485#64 = BitVec.ofNat 64 y.val * 11400714819323198485#64 →
      x = y := by
  decide

theorem dp_inj_bv (a b : BitVec 64) (ha : a < 16#64) (hb : b < 16#64)
    (h : a * 11400714819323198485#64 = b * 11400714819323198485#64) : a = b := by
  have ha' : a.toNat < 16 := by simpa [BitVec.lt_def] using ha
  have hb' : b.toNat < 16 := by simpa [BitVec.lt_def] using hb
  have := step_inj_fin ⟨a.toNat, ha'⟩ ⟨b.toNat, hb'⟩ (by simpa using h)
  apply BitVec.eq_of_toNat_eq
  simpa using congrArg Fin.val this

/-- Item 2, distinct: a box's disks below MAX_DISKS are distinct places. -/
theorem dp_inj (base a b : U64) (ha : a.val < 16) (hb : b.val < 16) (h : dp base a = dp base b) :
    a = b := by
  unfold dp at h
  have h' : a.bv * disks.STEP.bv = b.bv * disks.STEP.bv := by
    have := congrArg (fun x => x - base.bv) h
    simpa using this
  have hs : disks.STEP.bv = 11400714819323198485#64 := by simp [disks.STEP]
  rw [hs] at h'
  apply UScalar.eq_of_val_eq
  have hab := dp_inj_bv a.bv b.bv (by simpa [BitVec.lt_def] using ha) (by simpa [BitVec.lt_def] using hb) h'
  have := congrArg BitVec.toNat hab
  simpa using this

@[step]
theorem disks.disk_of_loop_spec (base id d : U64) (hd : d.val ≤ 16) :
    disks.disk_of_loop base id d ⦃ r =>
      (∀ e, r = some e → d.val ≤ e.val ∧ e.val < 16 ∧ dp base e = id.bv) ∧
      (r = none → ∀ e : U64, d.val ≤ e.val → e.val < 16 → dp base e ≠ id.bv) ⦄ := by
  unfold disks.disk_of_loop
  simp only [disks.MAX_DISKS]
  split
  · step as ⟨ p, hp ⟩
    split
    · rename_i hpid
      simp only [WP.spec_ok]
      refine ⟨fun e he => ?_, fun h => by simp at h⟩
      simp at he; subst he
      refine ⟨le_refl _, by scalar_tac, ?_⟩
      rw [← hp, hpid]
    · rename_i hpid
      step as ⟨ d1, hd1 ⟩
      step as ⟨ r, h1, h2 ⟩
      refine ⟨fun e he => ?_, fun hn e he1 he2 => ?_⟩
      · obtain ⟨a, b, c⟩ := h1 e he; exact ⟨by omega, b, c⟩
      · rcases Nat.lt_or_ge e.val d1.val with hlt | hge
        · have : e = d := UScalar.eq_of_val_eq (by omega)
          subst this
          intro heq; apply hpid
          apply u64_eq_of_bv
          rw [hp, heq]
        · exact h2 hn e hge he2
  · simp only [WP.spec_ok]
    refine ⟨fun e he => by simp at he, fun _ e he1 he2 => by scalar_tac⟩
termination_by 16 - d.val
decreasing_by scalar_decr_tac

/-- Which of a box's disks a place is, if any. -/
@[step]
theorem disks.disk_of_spec (base id : U64) :
    disks.disk_of base id ⦃ r =>
      (∀ e, r = some e → e.val < 16 ∧ dp base e = id.bv) ∧
      (r = none → ∀ e : U64, e.val < 16 → dp base e ≠ id.bv) ⦄ := by
  unfold disks.disk_of
  step as ⟨ r, h1, h2 ⟩
  exact ⟨fun e he => (h1 e he).2, fun hn e he => h2 hn e (by scalar_tac) he⟩

@[step]
theorem disks.box_of_place_loop_spec (bases : Slice U64) (id : U64) (i : Usize)
    (hi : i.val ≤ bases.length) :
    disks.box_of_place_loop bases id i ⦃ r =>
      (∀ j e, r = some (j, e) → ∃ hj : j.val < bases.length, i.val ≤ j.val ∧ e.val < 16 ∧
        dp bases.val[j.val] e = id.bv) ∧
      (r = none → ∀ j (hj : j < bases.length), i.val ≤ j → ∀ e : U64, e.val < 16 →
        dp bases.val[j] e ≠ id.bv) ⦄ := by
  unfold disks.box_of_place_loop
  simp only []
  split
  · step as ⟨ b, hb ⟩
    step as ⟨ o, ho1, ho2 ⟩
    cases o with
    | none =>
      step as ⟨ i3, hi3 ⟩
      step as ⟨ r, h1, h2 ⟩
      refine ⟨fun j e he => ?_, fun hn j hj hij e he => ?_⟩
      · obtain ⟨hj, a, c, d⟩ := h1 j e he; exact ⟨hj, by omega, c, d⟩
      · rcases Nat.lt_or_ge j i3.val with hlt | hge
        · have : j = i.val := by omega
          subst this; rw [← hb]; exact ho2 rfl e he
        · exact h2 hn j hj hge e he
    | some e =>
      simp only [WP.spec_ok]
      refine ⟨fun j e' he => ?_, fun h => by simp at h⟩
      simp only [Option.some.injEq, Prod.mk.injEq] at he
      obtain ⟨rfl, rfl⟩ := he
      obtain ⟨he16, hdp⟩ := ho1 e rfl
      exact ⟨by scalar_tac, le_refl _, he16, by rw [← hb]; exact hdp⟩
  · simp only [WP.spec_ok]
    refine ⟨fun j e he => by simp at he, fun _ j hj hij => by scalar_tac⟩
termination_by bases.length - i.val
decreasing_by scalar_decr_tac

@[step]
theorem disks.is_taken_loop_spec (taken : Slice U64) (id : U64) (i : Usize)
    (hi : i.val ≤ taken.length) :
    disks.is_taken_loop taken id i ⦃ b =>
      (b = true → ∃ j, i.val ≤ j ∧ j < taken.length ∧ taken.val[j]! = id) ∧
      (b = false → ∀ j, i.val ≤ j → j < taken.length → taken.val[j]! ≠ id) ⦄ := by
  unfold disks.is_taken_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    split
    · rename_i hxid
      simp only [WP.spec_ok]
      refine ⟨fun _ => ⟨i.val, le_refl _, by scalar_tac, ?_⟩, fun h => by simp at h⟩
      have hlt : i.val < taken.val.length := by scalar_tac
      simp only [getElem!_def, List.getElem?_eq_getElem hlt, Option.getD_some]
      simp_all
    · rename_i hxid
      step as ⟨ i3, hi3 ⟩
      step as ⟨ r, h1, h2 ⟩
      refine ⟨fun hb => ?_, fun hb j hij hj => ?_⟩
      · obtain ⟨j, a, c, d⟩ := h1 hb; exact ⟨j, by omega, c, d⟩
      · rcases Nat.lt_or_ge j i3.val with hlt | hge
        · have : j = i.val := by omega
          subst this
          intro heq; apply hxid; simp_all
        · exact h2 hb j hge hj
  · simp only [WP.spec_ok]
    refine ⟨fun h => by simp at h, fun _ j hij hj => by scalar_tac⟩
termination_by taken.length - i.val
decreasing_by scalar_decr_tac

/-- Item 2 against a box that says what it likes: a disk is taken as a place only when its
number is 1..MAX_DISKS, its place is that disk's, and no place in use (`taken`: every box's and
disk's already known) is it. So no report can put a disk on another box's or disk's place, or
take one place twice: each place taken is added to `taken` before the next is asked. -/
theorem disks.admit_disk_safe (taken : Slice U64) (base disk : U64) :
    disks.admit_disk taken base disk ⦃ r => ∀ id, r = some id →
      1 ≤ disk.val ∧ disk.val < 16 ∧ id.bv = dp base disk ∧
      ∀ j, j < taken.length → taken.val[j]! ≠ id ⦄ := by
  unfold disks.admit_disk disks.is_taken
  simp only [disks.MAX_DISKS]
  split
  · simp
  · split
    · simp
    · rename_i h0 h16
      step as ⟨ p, hp ⟩
      step as ⟨ b, hb1, hb2 ⟩
      split
      · simp
      · rename_i hbf
        simp only [WP.spec_ok, Option.some.injEq]
        intro id hid
        subst hid
        have h0' : disk.val ≠ 0 := by intro h; apply h0; scalar_tac
        refine ⟨by omega, by scalar_tac, hp, ?_⟩
        intro j hj
        exact hb2 (by simpa using hbf) j (by simp) hj

/-- Item 2, back to its box: a place that is disk `d` (below MAX_DISKS) of box `k`, and of no
other box's disk, maps back to exactly that box and disk. -/
theorem disks.box_of_place_finds (bases : Slice U64) (k : ℕ) (hk : k < bases.length) (d : U64)
    (hd : d.val < 16)
    (honly : ∀ j (hj : j < bases.length) (e : U64), e.val < 16 →
      dp bases.val[j] e = dp bases.val[k] d → j = k) :
    disks.box_of_place bases (UScalar.mk (dp bases.val[k] d)) ⦃ r =>
      ∃ j : Usize, j.val = k ∧ r = some (j, d) ⦄ := by
  unfold disks.box_of_place
  step as ⟨ r, h1, h2 ⟩
  match r with
  | none =>
    exfalso
    exact h2 rfl k hk (by simp) d hd rfl
  | some (j, e) =>
    obtain ⟨hj, _, he16, hdp⟩ := h1 j e rfl
    have hjk := honly j.val hj e he16 hdp
    subst hjk
    have : e = d := dp_inj bases.val[j.val] e d he16 hd hdp
    exact ⟨j, rfl, by rw [this]⟩

/-- Item 4: a box from before disks were places (it does not answer the disks question) is one
disk, number 0, with the space it says it has. -/
theorem disks.disks_or_one_old_box (free total : U64) :
    disks.disks_or_one none free total ⦃ r =>
      r.val = [({ disk := 0#u64, free, total, up := true } : disks.DiskSpace)] ⦄ := by
  unfold disks.disks_or_one
  step*

/-- Item 3, one disk failing: pieces of a stripe on distinct places (as `choose` leaves them) lose
at most one piece to one failed place, and a stripe with at least one piece to spare stays
rebuildable. -/
theorem disks.one_disk_failure_rebuildable (holders : Slice durable.Holder) (k m : U64)
    (gone : U64) (failed : Slice U64) (hfailed : failed.val = [gone])
    (hvalid : ValidRatio k.val m.val) (hm : 1 ≤ m.val)
    (hlen : holders.length = k.val + m.val)
    (hpieces : (holders.val.map (·.piece)).Nodup)
    (hlt : ∀ h ∈ holders.val, h.piece.val < k.val + m.val)
    (hplaces : (holders.val.map (·.place)).Nodup) :
    holders.length - 1 ≤ (survSet holders.val (k.val + m.val) failed.val).card ∧
    durable.rebuildable holders k m failed ⦃ b => b = true ⦄ := by
  have hcard : failed.val.toFinset.card = 1 := by rw [hfailed]; simp
  refine ⟨?_, durable.rebuildable_of_distinct holders k m failed hvalid hlen hpieces hlt hplaces
    (by omega)⟩
  have := survSet_card_ge holders.val (k.val + m.val) failed.val hpieces hlt hplaces
  rw [hcard] at this
  exact this

end StorageCore
