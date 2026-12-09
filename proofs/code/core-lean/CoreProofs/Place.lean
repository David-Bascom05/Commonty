import CoreProofs.Order
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace StorageCore

@[step]
theorem order.count_u64_loop_spec (list : Slice U64) (x n : U64) (i : Usize)
    (hi : i.val ≤ list.length) (hn : n.val ≤ i.val) :
    order.count_u64_loop list x n i ⦃ r => r.val = n.val + (list.val.drop i.val).count x ⦄ := by
  unfold order.count_u64_loop
  simp only []
  have hmax : list.length ≤ U64.max := by have := list.property; have := Usize.bounds_eq; scalar_tac
  split
  · step as ⟨ y, hy ⟩
    have hd : list.val.drop i.val = y :: list.val.drop (i.val + 1) := by
      rw [hy]; exact List.drop_eq_getElem_cons (by scalar_tac)
    split
    · rename_i hyx
      step as ⟨ n1, hn1 ⟩
      step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hn1, hi3, List.count_cons]; simp only [hyx, beq_self_eq_true, ite_true]; omega
    · rename_i hyx
      step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi3, List.count_cons]; simp [hyx]
  · have : list.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by list.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `count_u64` counts the occurrences of `x`. -/
@[step]
theorem order.count_u64_spec (list : Slice U64) (x : U64) :
    order.count_u64 list x ⦃ r => r.val = list.val.count x ⦄ := by
  unfold order.count_u64
  step*
  simp_all

/-- A place has room for one more piece of `size` bytes after `taken` already chosen. -/
def RoomP (free taken size : ℕ) : Prop := size = 0 ∨ taken < free / size

@[step]
theorem place.has_room_spec (free taken size : U64) :
    place.has_room free taken size ⦃ b => b = true ↔ RoomP free.val taken.val size.val ⦄ := by
  unfold place.has_room RoomP
  split
  · simp_all
  · step*

theorem inc_spec (c : U64) (cond : Prop) [Decidable cond] (h : c.val < U64.max) :
    (if cond then c + 1#u64 else ok c) ⦃ c' => c'.val = c.val + (if cond then 1 else 0) ⦄ := by
  split
  · step*
  · simp_all

/-- Pieces of the stripe already in region `r`. -/
def regionCount (used : List place.Place) (r : U64) : ℕ := used.countP (fun u => u.region = r)

/-- Pieces of the stripe already in home `h`. -/
def homeCount (used : List place.Place) (h : U64) : ℕ := used.countP (fun u => u.home = h)

/-- Pieces of the stripe already on box `b`. -/
def boxCount (used : List place.Place) (b : U64) : ℕ := used.countP (fun u => u.box_id = b)

/-- 1 when a count is above zero, else 0. -/
def u01 (n : ℕ) : ℕ := if 0 < n then 1 else 0

/-- The layer a candidate is in, as one number compared first: 0 a region holding no piece of
the stripe, below 4 a home holding none, an even number a box holding none, 7 all held. -/
def layer (used : List place.Place) (p : place.Place) : ℕ :=
  4 * u01 (regionCount used p.region) + 2 * u01 (homeCount used p.home) + u01 (boxCount used p.box_id)

/-- The same read off a crowding. -/
def keyC (c : place.Crowding) : ℕ := 4 * c.region_used.val + 2 * c.home_used.val + c.box_used.val

def Bounded (c : place.Crowding) : Prop :=
  c.region_used.val ≤ 1 ∧ c.home_used.val ≤ 1 ∧ c.box_used.val ≤ 1

@[step]
theorem place.crowding_loop_spec (used : Slice place.Place) (id r h b c0 c1 c2 c3 : U64)
    (k : Usize) (hk : k.val ≤ used.length) (hc : c0.val ≤ k.val ∧ c1.val ≤ k.val ∧ c2.val ≤ k.val ∧ c3.val ≤ k.val) :
    place.crowding_loop used id r h b c0 c1 c2 c3 k ⦃ _ x y z =>
      x.val = c1.val + regionCount (used.val.drop k.val) r ∧
      y.val = c2.val + homeCount (used.val.drop k.val) h ∧
      z.val = c3.val + boxCount (used.val.drop k.val) b ⦄ := by
  unfold place.crowding_loop
  simp only []
  have hmax : used.length ≤ U64.max := by have := used.property; have := Usize.bounds_eq; scalar_tac
  split
  · step as ⟨ u, hu ⟩
    have hd : used.val.drop k.val = u :: used.val.drop (k.val + 1) := by
      rw [hu]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step with inc_spec c0 (u.id = id) (by scalar_tac) as ⟨ d0, hd0 ⟩
    step with inc_spec c1 (u.region = r) (by scalar_tac) as ⟨ x1, hx1 ⟩
    step with inc_spec c2 (u.home = h) (by scalar_tac) as ⟨ x2, hx2 ⟩
    step with inc_spec c3 (u.box_id = b) (by scalar_tac) as ⟨ x3, hx3 ⟩
    step as ⟨ k1, hk1 ⟩
    step as ⟨ _, x, y, z, hr1, hr2, hr3 ⟩
    · refine ⟨?_, ?_, ?_, ?_⟩ <;> split_ifs at * <;> scalar_tac
    · refine ⟨?_, ?_, ?_⟩
      · rw [hr1, hx1, hd, hk1, regionCount, regionCount, List.countP_cons]
        split <;> simp_all <;> omega
      · rw [hr2, hx2, hd, hk1, homeCount, homeCount, List.countP_cons]
        split <;> simp_all <;> omega
      · rw [hr3, hx3, hd, hk1, boxCount, boxCount, List.countP_cons]
        split <;> simp_all <;> omega
  · have : used.val.drop k.val = [] := by simp; scalar_tac
    simp [this, regionCount, homeCount, boxCount]
termination_by used.length - k.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem place.crowding_spec (used : Slice place.Place) (p : place.Place) (taken size : U64)
    (hroom : RoomP p.free.val taken.val size.val) :
    place.crowding used p taken size ⦃ c => keyC c = layer used.val p ∧ Bounded c ⦄ := by
  unfold place.crowding
  have hfree : size.val ≠ 0 → taken.val * size.val ≤ p.free.val := by
    intro hs
    rcases hroom with h | h
    · exact absurd h hs
    · have h1 := Nat.div_mul_le_self p.free.val size.val
      have h2 : taken.val + 1 ≤ p.free.val / size.val := h
      have h3 := Nat.mul_le_mul_right size.val h2
      rw [Nat.add_mul] at h3
      omega
  split
  · step*
    all_goals (simp only [keyC, layer, u01, Bounded, List.drop_zero, Nat.zero_add] at *; split_ifs <;> simp <;> scalar_tac)
  · have hs : size.val ≠ 0 := by scalar_tac
    have := hfree hs
    step*
    all_goals (simp only [keyC, layer, u01, Bounded, List.drop_zero, Nat.zero_add] at *; split_ifs <;> simp <;> scalar_tac)

/-- Crowding is compared first by its layer: a fresh region, else a fresh home, else a fresh box. -/
@[step]
theorem place.less_crowded_spec (a b : place.Crowding) (ha : Bounded a) (hb : Bounded b) :
    place.less_crowded a b ⦃ r =>
      (keyC a < keyC b → r = true) ∧ (keyC b < keyC a → r = false) ⦄ := by
  obtain ⟨ha1, ha2, ha3⟩ := ha
  obtain ⟨hb1, hb2, hb3⟩ := hb
  unfold place.less_crowded keyC
  split
  · rename_i h
    have hne : a.region_used ≠ b.region_used := by simpa using h
    have : a.region_used.val ≠ b.region_used.val := fun e => hne (UScalar.eq_of_val_eq e)
    simp only [WP.spec_ok]
    refine ⟨fun _ => ?_, fun _ => ?_⟩ <;> simp <;> omega
  · rename_i h1
    have e1' : a.region_used.val = b.region_used.val := by simpa using h1
    split
    · rename_i h
      have hne : a.home_used ≠ b.home_used := by simpa using h
      have : a.home_used.val ≠ b.home_used.val := fun e => hne (UScalar.eq_of_val_eq e)
      simp only [WP.spec_ok]
      refine ⟨fun _ => ?_, fun _ => ?_⟩ <;> simp <;> omega
    · rename_i h2
      have e2' : a.home_used.val = b.home_used.val := by simpa using h2
      split
      · rename_i h
        have hne : a.box_used ≠ b.box_used := by simpa using h
        have : a.box_used.val ≠ b.box_used.val := fun e => hne (UScalar.eq_of_val_eq e)
        simp only [WP.spec_ok]
        refine ⟨fun _ => ?_, fun _ => ?_⟩ <;> simp <;> omega
      · rename_i h3
        have e3' : a.box_used.val = b.box_used.val := by simpa using h3
        split <;> (try split) <;> (try split) <;> (try split) <;> (try split) <;>
          simp only [WP.spec_ok] <;> refine ⟨fun h => by omega, fun h => by omega⟩

/-- The disk already holds a piece of the stripe: stored, or chosen in this call. -/
@[step]
theorem place.disk_used_spec (existing : Slice U64) (taken id : U64) :
    place.disk_used existing taken id ⦃ u => u = true ↔ (id ∈ existing.val ∨ taken.val ≠ 0) ⦄ := by
  unfold place.disk_used
  step as ⟨ b, hb ⟩
  split
  · simp_all
  · rename_i hbf
    have : id ∉ existing.val := fun h => hbf (hb.mpr h)
    simp [this]; scalar_tac

/-- A place can take the next piece: up, on a disk holding no piece of the stripe (neither a
stored one nor one chosen in this call), and with room. -/
def Cand (existing : List U64) (chosen : List U64) (size : ℕ) (p : place.Place) : Prop :=
  p.up = true ∧ p.id ∉ existing ∧ chosen.count p.id = 0 ∧ RoomP p.free.val 0 size

/-- The selection loop's invariant after looking at the first `j` places. -/
def SelInv (places used : List place.Place) (existing chosen : List U64) (size : ℕ)
    (best : Option Usize) (bc : place.Crowding) (j : ℕ) : Prop :=
  match best with
  | none => ∀ k (hk : k < places.length), k < j → ¬ Cand existing chosen size places[k]
  | some b => ∃ hb : b.val < places.length, b.val < j ∧ Cand existing chosen size places[b.val] ∧
      keyC bc = layer used places[b.val] ∧ Bounded bc ∧
      ∀ k (hk : k < places.length), k < j → Cand existing chosen size places[k] →
        keyC bc ≤ layer used places[k]

section
variable {places used : List place.Place} {existing chosen : List U64} {size : ℕ}

theorem selInv_skip {best : Option Usize} {bc : place.Crowding} {j : ℕ} (hj : j < places.length)
    (hinv : SelInv places used existing chosen size best bc j)
    (hne : ¬ Cand existing chosen size places[j]) :
    SelInv places used existing chosen size best bc (j + 1) := by
  cases best with
  | none =>
    intro k hk hkj
    rcases Nat.lt_or_ge k j with h | h
    · exact hinv k hk h
    · have : k = j := by omega
      subst this; exact hne
  | some b =>
    obtain ⟨hb, hbj, he, hd, hbd, hall⟩ := hinv
    refine ⟨hb, by omega, he, hd, hbd, fun k hk hkj hek => ?_⟩
    rcases Nat.lt_or_ge k j with h | h
    · exact hall k hk h hek
    · have : k = j := by omega
      subst this; exact absurd hek hne

theorem selInv_take {best : Option Usize} {bc c : place.Crowding} {j : Usize}
    (hj : j.val < places.length)
    (hinv : SelInv places used existing chosen size best bc j.val)
    (he : Cand existing chosen size places[j.val])
    (hc : keyC c = layer used places[j.val]) (hcb : Bounded c)
    (hle : ∀ b, best = some b → keyC c ≤ keyC bc) :
    SelInv places used existing chosen size (some j) c (j.val + 1) := by
  refine ⟨hj, by omega, he, hc, hcb, fun k hk hkj hek => ?_⟩
  rcases Nat.lt_or_ge k j.val with h | h
  · cases best with
    | none => exact absurd hek (hinv k hk h)
    | some b =>
      obtain ⟨_, _, _, _, _, hall⟩ := hinv
      exact le_trans (hle b rfl) (hall k hk h hek)
  · have : k = j.val := by omega
    subst this; exact le_of_eq hc

theorem selInv_keep {b : Usize} {bc c : place.Crowding} {j : ℕ} (hj : j < places.length)
    (hinv : SelInv places used existing chosen size (some b) bc j)
    (hc : keyC c = layer used places[j]) (hge : keyC bc ≤ keyC c) :
    SelInv places used existing chosen size (some b) bc (j + 1) := by
  obtain ⟨hb, hbj, he, hd, hbd, hall⟩ := hinv
  refine ⟨hb, by omega, he, hd, hbd, fun k hk hkj hek => ?_⟩
  rcases Nat.lt_or_ge k j with h | h
  · exact hall k hk h hek
  · have : k = j := by omega
    subst this; rw [← hc]; exact hge
end

/-- The selection loop returns no place only when none can take the piece, and otherwise a
fresh place that can, on a box holding no piece of the stripe whenever any place that can is. -/
@[step]
theorem place.choose_loop1_loop0_spec (places : Slice place.Place) (existing : Slice U64)
    (size : U64) (used : alloc.vec.Vec place.Place) (chosen : alloc.vec.Vec U64)
    (best : Option Usize) (bc : place.Crowding) (j : Usize) (hj : j.val ≤ places.length)
    (hinv : SelInv places.val used.val existing.val chosen.val size.val best bc j.val) :
    place.choose_loop1_loop0 places existing size used chosen best bc j ⦃ r =>
      ∃ c, SelInv places.val used.val existing.val chosen.val size.val r c places.length ⦄ := by
  unfold place.choose_loop1_loop0
  simp only []
  split
  · have hjl : j.val < places.val.length := by scalar_tac
    step as ⟨ p, hp ⟩
    step as ⟨ taken, htaken ⟩
    simp only [Vec.deref_val] at htaken
    have hskip : ∀ (hne : ¬ Cand existing.val chosen.val size.val places.val[j.val]),
        (do
          let (best1, best_crowding1) ← (ok (best, bc) : Result (Option Usize × place.Crowding))
          let j1 ← j + 1#usize
          place.choose_loop1_loop0 places existing size used chosen best1 best_crowding1 j1) ⦃ r =>
          ∃ c, SelInv places.val used.val existing.val chosen.val size.val r c places.length ⦄ := by
      intro hne
      step as ⟨ j1, hj1 ⟩
      step
      · rw [hj1]; exact selInv_skip hjl hinv hne
      · exact ⟨_, by assumption⟩
    split
    · rename_i hup
      step with place.disk_used_spec existing taken p.id as ⟨ uh, huh' ⟩
      rw [htaken] at huh'
      split
      · rename_i huht
        apply hskip
        rw [← hp]; intro ⟨_, hne, hc0, _⟩
        rcases huh'.mp huht with h | h
        · exact hne h
        · exact h hc0
      · rename_i huhf
        have hfresh : p.id ∉ existing.val ∧ chosen.val.count p.id = 0 := by
          constructor
          · intro h; exact huhf (huh'.mpr (Or.inl h))
          · by_contra h; exact huhf (huh'.mpr (Or.inr h))
        have ht0 : taken.val = 0 := by rw [htaken]; exact hfresh.2
        step as ⟨ b1, hb1 ⟩
        split
        · rename_i hbt
          have hroom : RoomP p.free.val taken.val size.val := hb1.mp hbt
          have hcand : Cand existing.val chosen.val size.val places.val[j.val] := by
            rw [← hp]; exact ⟨hup, hfresh.1, hfresh.2, by rw [← ht0]; exact hroom⟩
          step as ⟨ c, hc, hcb ⟩
          simp only [Vec.deref_val] at hc
          rw [hp] at hc
          cases best with
          | none =>
            simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok, ↓reduceIte]
            step as ⟨ j1, hj1 ⟩
            step
            · rw [hj1]; exact selInv_take hjl hinv hcand hc hcb (by simp)
            · exact ⟨_, by assumption⟩
          | some bb =>
            simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok, Bool.false_eq_true, ↓reduceIte]
            have hbcb : Bounded bc := hinv.2.2.2.2.1
            step with place.less_crowded_spec c bc hcb hbcb as ⟨ lc, hlc1, hlc2 ⟩
            split
            · step as ⟨ j1, hj1 ⟩
              step
              · rw [hj1]
                refine selInv_take hjl hinv hcand hc hcb (fun b _ => ?_)
                by_contra hgt
                have := hlc2 (by omega)
                simp_all
              · exact ⟨_, by assumption⟩
            · step as ⟨ j1, hj1 ⟩
              step
              · rw [hj1]
                refine selInv_keep hjl hinv hc ?_
                by_contra hlt
                have := hlc1 (by omega)
                simp_all
              · exact ⟨_, by assumption⟩
        · rename_i hbf
          apply hskip
          rw [← hp]; intro ⟨_, _, _, h⟩
          rw [← ht0] at h; exact hbf (hb1.mpr h)
    · rename_i hup
      apply hskip
      rw [← hp]; intro ⟨h, _⟩; exact hup h
  · have : j.val = places.length := by scalar_tac
    simp only [this] at hinv
    apply (WP.spec_ok _).mpr
    exact ⟨bc, hinv⟩
termination_by places.length - j.val
decreasing_by all_goals scalar_decr_tac

/-- The place a stored piece sits on: the first place with that id. -/
def lookup (places : List place.Place) (e : U64) : Option place.Place :=
  places.find? (fun p => p.id == e)

@[step]
theorem place.find_place_loop_spec (places : Slice place.Place) (id : U64) (i : Usize)
    (hi : i.val ≤ places.length) :
    place.find_place_loop places id i ⦃ r =>
      match r with
      | none => lookup (places.val.drop i.val) id = none
      | some j => ∃ h : j.val < places.length,
          lookup (places.val.drop i.val) id = some places.val[j.val] ⦄ := by
  unfold place.find_place_loop
  simp only []
  split
  · step as ⟨ p, hp ⟩
    have hd : places.val.drop i.val = p :: places.val.drop (i.val + 1) := by
      rw [hp]; exact List.drop_eq_getElem_cons (by scalar_tac)
    split
    · rename_i hid
      apply (WP.spec_ok _).mpr
      refine ⟨by scalar_tac, ?_⟩
      rw [hd, lookup, List.find?_cons]
      have : (p.id == id) = true := by simp [hid]
      rw [this, ← hp]
    · rename_i hid
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      have hl : lookup (places.val.drop i.val) id = lookup (places.val.drop (i.val + 1)) id := by
        rw [hd, lookup, lookup, List.find?_cons]
        have : (p.id == id) = false := by simpa using hid
        rw [this]
      rw [hl, ← hi2]; exact hr
  · have : places.val.drop i.val = [] := by simp; scalar_tac
    simp [this, lookup]
termination_by places.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem place.choose_loop0_spec (places : Slice place.Place) (existing : Slice U64)
    (used : alloc.vec.Vec place.Place) (i : Usize) (hi : i.val ≤ existing.length)
    (hcap : used.length + (existing.length - i.val) ≤ Usize.max) :
    place.choose_loop0 places existing used i ⦃ r =>
      r.val = used.val ++ (existing.val.drop i.val).filterMap (lookup places.val) ⦄ := by
  unfold place.choose_loop0
  simp only []
  split
  · step as ⟨ e, he ⟩
    have hd : existing.val.drop i.val = e :: existing.val.drop (i.val + 1) := by
      rw [he]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ o, ho ⟩
    simp only [List.drop_zero] at ho
    split
    · simp only [] at ho
      step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi3, List.filterMap_cons, ho]
    · rename_i _ j
      simp only [] at ho
      obtain ⟨hjl, hlk⟩ := ho
      step as ⟨ p, hp ⟩
      step as ⟨ used1, hused1 ⟩
      step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      · simp [alloc.vec.Vec.length, hused1] at *; scalar_tac
      · rw [hr, hused1, hd, hi3, List.filterMap_cons, hlk, hp]; simp
  · have : existing.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by existing.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- Each pick, in order: a fresh place that can take the piece (up, a disk with no piece of the
stripe, room), on a box holding no piece of the stripe whenever any candidate is. -/
def PicksGood (places : List place.Place) (existing : List U64) (size : ℕ) :
    List place.Place → List U64 → List place.Place → Prop
  | _, _, [] => True
  | used, chosen, p :: ps =>
    (p ∈ places ∧ Cand existing chosen size p ∧
      ∀ q ∈ places, Cand existing chosen size q → layer used p ≤ layer used q) ∧
    PicksGood places existing size (used ++ [p]) (chosen ++ [p.id]) ps

@[step]
theorem place.choose_loop1_spec (places : Slice place.Place) (existing : Slice U64) (count size : U64)
    (used : alloc.vec.Vec place.Place) (chosen : alloc.vec.Vec U64)
    (hc : chosen.length ≤ count.val) (hcount : count.val ≤ 255)
    (hcap : used.length + (count.val - chosen.length) ≤ Usize.max) :
    place.choose_loop1 places existing count size used chosen ⦃ r => ∀ res, r = some res →
      ∃ picks, res.val = chosen.val ++ picks.map (·.id) ∧
        PicksGood places.val existing.val size.val used.val chosen.val picks ⦄ := by
  unfold place.choose_loop1
  have hcast : (UScalar.cast .U64 chosen.len).val = chosen.length := by
    rw [UScalar.cast_val_mod_pow_of_inBounds_eq] <;> simp <;> scalar_tac
  step as ⟨ i1, hi1 ⟩
  split
  · rename_i hlt
    have hlt' : chosen.length < count.val := by rw [← hcast, ← hi1]; scalar_tac
    step as ⟨ best, c, hsel ⟩
    · intro k _ hk; simp at hk
    split
    · simp
    · rename_i j
      obtain ⟨hj, _, hcand, hcd, _, hmin⟩ := hsel
      step as ⟨ p, hp ⟩
      step as ⟨ chosen1, hch1 ⟩
      step as ⟨ used1, hus1 ⟩
      step as ⟨ r, hr ⟩
      · simp [alloc.vec.Vec.length, hch1]; omega
      · simp [alloc.vec.Vec.length, hch1, hus1] at *; omega
      · rename_i res hres
        obtain ⟨picks, h1, h2⟩ := hr res hres
        refine ⟨p :: picks, ?_, ?_, ?_⟩
        · rw [h1, hch1]; simp
        · rw [hp]
          refine ⟨List.getElem_mem _, hcand, fun q hq hqe => ?_⟩
          obtain ⟨k, hk, rfl⟩ := List.getElem_of_mem hq
          rw [← hcd]; exact hmin k hk (by omega) hqe
        · rw [← hus1, ← hch1]; exact h2
  · apply (WP.spec_ok _).mpr
    intro res hres
    simp at hres
    exact ⟨[], by simp [hres], trivial⟩
termination_by count.val - chosen.length
decreasing_by all_goals (simp_all [alloc.vec.Vec.length]; scalar_tac)

/-- `choose` picks, for each new piece, a fresh disk that can take it, spreading boxes first. -/
theorem place.choose_spec (places : Slice place.Place) (existing : Slice U64) (count size : U64)
    (hcap : existing.length + count.val ≤ Usize.max) :
    place.choose places existing count size ⦃ r => ∀ res, r = some res →
      ∃ picks, res.val = picks.map (·.id) ∧
        PicksGood places.val existing.val size.val (existing.val.filterMap (lookup places.val)) []
          picks ⦄ := by
  unfold place.choose
  split
  · simp
  · have hc : count.val ≤ 255 := by simp [ratio.MAX_PIECES] at *; scalar_tac
    step as ⟨ used, hused ⟩
    have hul : used.val.length ≤ existing.val.length := by
      rw [hused]; simp
      exact (List.length_filterMap_le _ _)
    step as ⟨ r, hr ⟩
    · simp only [alloc.vec.Vec.length, Slice.length] at *; simp; omega
    rename_i res hres
    obtain ⟨picks, h1, h2⟩ := hr res hres
    refine ⟨picks, by simpa using h1, ?_⟩
    simpa [hused] using h2

theorem picksGood_fresh {places : List place.Place} {existing : List U64} {size : ℕ} :
    ∀ (used : List place.Place) (chosen : List U64) (picks : List place.Place),
      PicksGood places existing size used chosen picks →
      (picks.map (·.id)).Nodup ∧ (∀ p ∈ picks, p.id ∉ existing ∧ p.id ∉ chosen)
  | _, _, [], _ => by simp
  | used, chosen, p :: ps, ⟨⟨_, ⟨_, hne, hc0, _⟩, _⟩, hrest⟩ => by
    obtain ⟨hnd, hall⟩ := picksGood_fresh _ _ ps hrest
    have hpc : p.id ∉ chosen := fun h => by rw [List.count_eq_zero] at hc0; exact hc0 h
    refine ⟨List.nodup_cons.mpr ⟨fun h => ?_, hnd⟩, fun q hq => ?_⟩
    · obtain ⟨q, hq, hqid⟩ := List.mem_map.mp h
      exact (hall q hq).2 (by simp [hqid])
    · rcases List.mem_cons.mp hq with rfl | hq
      · exact ⟨hne, hpc⟩
      · have := hall q hq
        exact ⟨this.1, fun h => this.2 (by simp [h])⟩

/-- Property 1 at the code level, placement: `choose` never reuses a disk. Every disk it returns
is distinct, and none already holds a stored piece of the stripe (`existing`). -/
theorem place.choose_never_reuses_disk (places : Slice place.Place) (existing : Slice U64)
    (count size : U64) (hcap : existing.length + count.val ≤ Usize.max) :
    place.choose places existing count size ⦃ r => ∀ res, r = some res →
      res.val.Nodup ∧ ∀ id ∈ res.val, id ∉ existing.val ⦄ := by
  apply WP.spec_mono (place.choose_spec places existing count size hcap)
  intro r hr res hres
  obtain ⟨picks, h1, h2⟩ := hr res hres
  obtain ⟨hnd, hall⟩ := picksGood_fresh _ _ _ h2
  rw [h1]
  refine ⟨hnd, fun id hid => ?_⟩
  obtain ⟨p, hp, rfl⟩ := List.mem_map.mp hid
  exact (hall p hp).1

/-- Homes sit inside regions and boxes inside homes: two places of one home are in one region,
two places of one box in one home. -/
def Nested (places : List place.Place) : Prop :=
  ∀ x ∈ places, ∀ y ∈ places, (x.home = y.home → x.region = y.region) ∧
    (x.box_id = y.box_id → x.home = y.home)

/-- Each pick, in order, at the most separate place still to be had: in a region holding no
piece of the stripe whenever a candidate is in one, else in a home holding none whenever a
candidate is, else on a box holding none whenever a candidate is. -/
def Layered (places : List place.Place) (existing : List U64) (size : ℕ) :
    List place.Place → List U64 → List place.Place → Prop
  | _, _, [] => True
  | used, chosen, p :: ps =>
    ((∃ q ∈ places, Cand existing chosen size q ∧ regionCount used q.region = 0) →
        regionCount used p.region = 0) ∧
    ((∃ q ∈ places, Cand existing chosen size q ∧ homeCount used q.home = 0) →
        homeCount used p.home = 0) ∧
    ((∃ q ∈ places, Cand existing chosen size q ∧ boxCount used q.box_id = 0) →
        boxCount used p.box_id = 0) ∧
    Layered places existing size (used ++ [p]) (chosen ++ [p.id]) ps

theorem count_pos_of {used : List place.Place} {f : place.Place → U64} {x : U64}
    (h : 0 < used.countP (fun u => f u = x)) : ∃ u ∈ used, f u = x := by
  obtain ⟨u, hu, hux⟩ := List.countP_pos_iff.mp h
  exact ⟨u, hu, by simpa using hux⟩

theorem count_pos_to {used : List place.Place} {f : place.Place → U64} {x : U64}
    (u : place.Place) (hu : u ∈ used) (hux : f u = x) : 0 < used.countP (fun v => f v = x) :=
  List.countP_pos_iff.mpr ⟨u, hu, by simpa using hux⟩

/-- In nested places, a box holding a piece puts its home and region at a piece too. -/
theorem layer_full_of_box {places used : List place.Place} (hn : Nested places)
    (hu : ∀ u ∈ used, u ∈ places) (p : place.Place) (hp : p ∈ places)
    (hb : 0 < boxCount used p.box_id) : layer used p = 7 := by
  obtain ⟨u, hu1, hu2⟩ := count_pos_of (f := (·.box_id)) hb
  have hh := (hn u (hu u hu1) p hp).2 hu2
  have hr := (hn u (hu u hu1) p hp).1 hh
  have h1 : 0 < homeCount used p.home := count_pos_to (f := (·.home)) u hu1 hh
  have h2 : 0 < regionCount used p.region := count_pos_to (f := (·.region)) u hu1 hr
  simp [layer, u01, h1, h2, hb]

theorem layer_ge_six_of_home {places used : List place.Place} (hn : Nested places)
    (hu : ∀ u ∈ used, u ∈ places) (p : place.Place) (hp : p ∈ places)
    (hh : 0 < homeCount used p.home) : 6 ≤ layer used p := by
  obtain ⟨u, hu1, hu2⟩ := count_pos_of (f := (·.home)) hh
  have hr := (hn u (hu u hu1) p hp).1 hu2
  have h2 : 0 < regionCount used p.region := count_pos_to (f := (·.region)) u hu1 hr
  simp only [layer, u01, hh, h2]; split_ifs <;> omega

theorem layer_lt_of_fresh_box (used : List place.Place) (q : place.Place)
    (h : boxCount used q.box_id = 0) : layer used q ≤ 6 := by
  simp only [layer, u01, h]; split_ifs <;> omega

theorem layer_lt_of_fresh_home (used : List place.Place) (q : place.Place)
    (h : homeCount used q.home = 0) : layer used q ≤ 5 := by
  simp only [layer, u01, h]; split_ifs <;> omega

theorem layer_lt_of_fresh_region (used : List place.Place) (q : place.Place)
    (h : regionCount used q.region = 0) : layer used q ≤ 3 := by
  simp only [layer, u01, h]; split_ifs <;> omega

theorem layer_ge_four_of_region (used : List place.Place) (p : place.Place)
    (h : 0 < regionCount used p.region) : 4 ≤ layer used p := by
  simp only [layer, u01, h]; split_ifs <;> omega

theorem picksGood_layered {places : List place.Place} {existing : List U64} {size : ℕ}
    (hn : Nested places) :
    ∀ (used : List place.Place) (chosen : List U64) (picks : List place.Place),
      (∀ u ∈ used, u ∈ places) →
      PicksGood places existing size used chosen picks →
      Layered places existing size used chosen picks
  | _, _, [], _, _ => trivial
  | used, chosen, p :: ps, hu, ⟨⟨hp, _, hmin⟩, hrest⟩ => by
    refine ⟨fun ⟨q, hq, hqc, hq0⟩ => ?_, fun ⟨q, hq, hqc, hq0⟩ => ?_,
      fun ⟨q, hq, hqc, hq0⟩ => ?_, ?_⟩
    · have h1 := hmin q hq hqc
      have h2 := layer_lt_of_fresh_region used q hq0
      by_contra hne
      have := layer_ge_four_of_region used p (Nat.pos_of_ne_zero hne)
      omega
    · have h1 := hmin q hq hqc
      have h2 := layer_lt_of_fresh_home used q hq0
      by_contra hne
      have := layer_ge_six_of_home hn hu p hp (Nat.pos_of_ne_zero hne)
      omega
    · have h1 := hmin q hq hqc
      have h2 := layer_lt_of_fresh_box used q hq0
      by_contra hne
      have := layer_full_of_box hn hu p hp (Nat.pos_of_ne_zero hne)
      omega
    · exact picksGood_layered hn (used ++ [p]) (chosen ++ [p.id]) ps
        (fun u hu' => by
          rcases List.mem_append.mp hu' with h | h
          · exact hu u h
          · simp at h; rw [h]; exact hp) hrest

theorem lookup_mem {places : List place.Place} {e : U64} {p : place.Place}
    (h : lookup places e = some p) : p ∈ places := List.mem_of_find?_eq_some h

/-- Placement in layers: each piece `choose` adds goes to a region holding no piece of the
stripe whenever any place that could take it is in one; else to a home holding none whenever
any is; else to a box holding none whenever any is. So no box takes a second piece of a stripe
while a box holding none could take it, and the stripe touches as many regions as it can, then
homes, then boxes. -/
theorem place.choose_layered (places : Slice place.Place) (existing : Slice U64)
    (count size : U64) (hcap : existing.length + count.val ≤ Usize.max) (hn : Nested places.val) :
    place.choose places existing count size ⦃ r => ∀ res, r = some res →
      ∃ picks, res.val = picks.map (·.id) ∧
        Layered places.val existing.val size.val (existing.val.filterMap (lookup places.val)) []
          picks ⦄ := by
  apply WP.spec_mono (place.choose_spec places existing count size hcap)
  intro r hr res hres
  obtain ⟨picks, h1, h2⟩ := hr res hres
  refine ⟨picks, h1, picksGood_layered hn _ _ _ (fun u hu => ?_) h2⟩
  obtain ⟨e, _, he⟩ := List.mem_filterMap.mp hu
  exact lookup_mem he

end StorageCore
