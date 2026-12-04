import AccountsProofs.LogDerives
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

/-!
`hold.rs`, name holds at sign-up (the model is `proofs/model/Accounts/Holds.lean`; the Rust
holds only `until`, the model also when the hold was placed).

* `hold.held_by_other_spec`, `hold.may_claim_spec`: a claim through an invite is allowed exactly
  when no other invite's hold on the name is live (`OtherLive`, the model's `OtherHold`).
* `hold.check_hold_spec`: exactly the model's `HoldOK`.
* `hold.release_spec`: the live holds of other invites, in order (the model's `released`).
* `hold.place_spec`: refused as `check_hold` refuses (or at the clock's end); otherwise every
  hold kept is a live one of another invite, or the invite's live hold on this very name kept as
  it was, or a new one ending at `now + HOLD_SECS`.
* `hold.place_exclusive`: after a hold, every hold on that name is the invite's.
* `hold.place_short`: if every hold ended by `now + HOLD_SECS`, every hold after does too.
* `hold.place_no_extension`: holding the same name again keeps the hold, unchanged.
-/

namespace AccountsCore

/-- A hold live at `t`, on the name `n`, of another invite than `i`. -/
def OtherLive (h : hold.Hold) (n : List U8) (i : Key) (t : U64) : Prop :=
  t.val < h.until.val ∧ h.name.bytes.val = n ∧ h.invite ≠ i

@[step]
theorem hold.live_spec (h : hold.Hold) (t : U64) :
    hold.live h t ⦃ b => b = true ↔ t.val < h.until.val ⦄ := by
  unfold hold.live; simp

@[step]
theorem hold.by_spec (h : hold.Hold) (i : Key) : hold.by h i ⦃ b => b = true ↔ h.invite = i ⦄ := by
  unfold hold.by; step*

@[step]
theorem hold.on_spec (h : hold.Hold) (n : Slice U8) :
    hold.on h n ⦃ b => b = true ↔ h.name.bytes.val = n.val ⦄ := by
  unfold hold.on
  step as ⟨ s, hs ⟩
  step as ⟨ b, hb ⟩
  rw [hs] at hb; exact hb

@[step]
theorem hold.other_live_on_spec (h : hold.Hold) (n : Slice U8) (i : Key) (t : U64) :
    hold.other_live_on h n i t ⦃ b => b = true ↔ OtherLive h n.val i t ⦄ := by
  unfold hold.other_live_on OtherLive
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ c, hc ⟩
    split
    · step as ⟨ d, hd ⟩
      simp only [decide_eq_true_eq]
      exact ⟨fun h1 => ⟨hb.1 ‹_›, hc.1 ‹_›, fun e => h1 (hd.2 e)⟩, fun h1 h2 => h1.2.2 (hd.1 h2)⟩
    · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
      exact fun _ h2 => absurd (hc.2 h2) ‹_›
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_and]
    exact fun h1 => absurd (hb.2 h1) ‹_›

@[step]
theorem hold.held_by_other_loop_spec (l : Slice hold.Hold) (n : Slice U8) (k : Key) (t : U64)
    (i : Usize) (hi : i.val ≤ l.length) :
    hold.held_by_other_loop l n k t i ⦃ b => b = true ↔ ∃ h ∈ l.val.drop i.val, OtherLive h n.val k t ⦄ := by
  unfold hold.held_by_other_loop
  simp only []
  split
  · step as ⟨ y, hy ⟩
    have hd : l.val.drop i.val = y :: l.val.drop (i.val + 1) := by
      rw [hy]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok, hd]; simp only [true_iff, List.mem_cons]; exact ⟨y, Or.inl rfl, hb.1 ‹_›⟩
    · step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi3]
      simp only [List.mem_cons]
      constructor
      · rintro ⟨h, hh, ho⟩; exact ⟨h, Or.inr hh, ho⟩
      · rintro ⟨h, hh | hh, ho⟩
        · subst hh; exact absurd (hb.2 ho) ‹_›
        · exact ⟨h, hh, ho⟩
  · have : l.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by l.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem hold.held_by_other_spec (l : Slice hold.Hold) (n : Slice U8) (k : Key) (t : U64) :
    hold.held_by_other l n k t ⦃ b => b = true ↔ ∃ h ∈ l.val, OtherLive h n.val k t ⦄ := by
  unfold hold.held_by_other
  step*
  simp_all

/-- `may_claim`: true exactly when no other invite's hold on the name is live. -/
@[step]
theorem hold.may_claim_spec (l : Slice hold.Hold) (k : Key) (n : Slice U8) (t : U64) :
    hold.may_claim l k n t ⦃ b => b = true ↔ ¬ ∃ h ∈ l.val, OtherLive h n.val k t ⦄ := by
  unfold hold.may_claim
  step as ⟨ b, hb ⟩
  rw [← hb]; simp

@[step]
theorem hold.hold_of_loop_spec (l : Slice hold.Hold) (k : Key) (t : U64) (i : Usize)
    (hi : i.val ≤ l.length) :
    hold.hold_of_loop l k t i ⦃ r => match r with
      | none => ∀ j (h : j < l.length), i.val ≤ j → ¬ (l.val[j].invite = k ∧ t.val < l.val[j].until.val)
      | some x => i.val ≤ x.val ∧ ∃ h : x.val < l.length, l.val[x.val].invite = k ∧
          t.val < l.val[x.val].until.val ⦄ := by
  unfold hold.hold_of_loop
  simp only []
  split
  · step as ⟨ a, ha ⟩
    step as ⟨ b, hb ⟩
    split
    · step as ⟨ c, hc ⟩
      split
      · rw [WP.spec_ok]; simp only [le_refl, true_and]
        exact ⟨by scalar_tac, by rw [← ha]; exact hb.1 ‹_›, by rw [← ha]; exact hc.1 ‹_›⟩
      · step as ⟨ i3, hi3 ⟩
        step as ⟨ r, hr ⟩
        rcases r with _ | x
        · intro j hj hij
          rcases Nat.lt_or_ge j (i.val + 1) with h | h
          · have : j = i.val := by omega
            subst this; rw [← ha]; exact fun h => ‹¬ c = true› (hc.2 h.2)
          · exact hr j hj (by omega)
        · exact ⟨by omega, hr.2⟩
    · step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rcases r with _ | x
      · intro j hj hij
        rcases Nat.lt_or_ge j (i.val + 1) with h | h
        · have : j = i.val := by omega
          subst this; rw [← ha]; exact fun h => ‹¬ b = true› (hb.2 h.1)
        · exact hr j hj (by omega)
      · exact ⟨by omega, hr.2⟩
  · rw [WP.spec_ok]; intro j hj hij; scalar_tac
termination_by l.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `hold_of`: the invite's first live hold, or none when it has none. -/
@[step]
theorem hold.hold_of_spec (l : Slice hold.Hold) (k : Key) (t : U64) :
    hold.hold_of l k t ⦃ r => match r with
      | none => ∀ h ∈ l.val, ¬ (h.invite = k ∧ t.val < h.until.val)
      | some x => ∃ h : x.val < l.length, l.val[x.val].invite = k ∧ t.val < l.val[x.val].until.val ⦄ := by
  unfold hold.hold_of
  step as ⟨ r, hr ⟩
  rcases r with _ | x
  · intro h hh
    obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hh
    exact hr j hj (by simp)
  · exact hr.2

@[step]
theorem hold.may_hold_spec (s : log.Names) (k : Key) :
    hold.may_hold s k ⦃ b => b = true ↔ (s.owner = k ∨ k ∈ s.invited.val) ⦄ := by
  unfold hold.may_hold
  step as ⟨ b, hb ⟩
  split
  · rw [WP.spec_ok]; simp only [true_iff]; exact Or.inl (hb.1 ‹_›)
  · step as ⟨ c, hc ⟩
    simp only [Vec.deref_val] at hc
    rw [hc]
    constructor
    · exact Or.inr
    · rintro (h | h)
      · exact absurd (hb.2 h) ‹_›
      · exact h

/-- `check_hold`, as the model's `HoldOK`: a valid name, an invite (or the owner) with no
account, a name no account holds, and no other invite's live hold on it. -/
def HoldOK (s : log.Names) (l : List hold.Hold) (k : Key) (n : username.Name) (t : U64) : Prop :=
  Accounts.ValidName (n.bytes.val.map (·.val)) ∧ (s.owner = k ∨ k ∈ s.invited.val) ∧
    (∀ a ∈ s.accounts.val, a.key ≠ k) ∧ (∀ a ∈ s.accounts.val, ¬ Holds a n.bytes.val) ∧
    ¬ ∃ h ∈ l, OtherLive h n.bytes.val k t

@[step]
theorem hold.check_hold_spec (s : log.Names) (l : Slice hold.Hold) (k : Key) (n : username.Name)
    (t : U64) :
    hold.check_hold s l k n t ⦃ r => r = .Ok () ↔ HoldOK s l.val k n t ⦄ := by
  unfold hold.check_hold HoldOK
  step as ⟨ s1, hs1 ⟩
  step as ⟨ b, hb ⟩
  have hbv : bv s1 = n.bytes.val.map (·.val) := by simp [bv, hs1]
  rw [hbv] at hb
  split
  · step as ⟨ b1, hb1 ⟩
    split
    · step as ⟨ o, ho ⟩
      rcases o with _ | x
      · simp only [Vec.deref_val] at ho
        dsimp only; try simp only [bind_ok, bind_tc_ok, ↓reduceIte]
        step as ⟨ o1, ho1 ⟩
        rcases o1 with _ | y
        · simp only [Vec.deref_val, hs1] at ho1
          dsimp only; try simp only [bind_ok, bind_tc_ok, ↓reduceIte]
          step as ⟨ b4, hb4 ⟩
          rw [hs1] at hb4
          split
          · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and, not_not]
            exact fun _ _ _ _ => hb4.1 ‹_›
          · rw [WP.spec_ok]; simp only [true_iff]
            exact ⟨hb.1 ‹_›, hb1.1 ‹_›, ho, ho1, fun h => ‹¬ b4 = true› (hb4.2 h)⟩
        · obtain ⟨hy, hh⟩ := ho1
          dsimp only; try simp only [bind_ok, bind_tc_ok, Bool.false_eq_true, ↓reduceIte]
          rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
          intro _ _ _ hn
          exact (hn (s.accounts.val[y.val]'(by simpa using hy)) (List.getElem_mem _)
            (by simpa [hs1] using hh)).elim
      · obtain ⟨hx, hxk, -⟩ := ho
        dsimp only; try simp only [bind_ok, bind_tc_ok, Bool.false_eq_true, ↓reduceIte]
        rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
        intro _ _ ha
        exact (ha _ (by simpa using List.getElem_mem hx) hxk).elim
    · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
      exact fun _ h => absurd (hb1.2 h) ‹_›
  · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff, not_and]
    exact fun h => absurd (hb.2 h) ‹_›

theorem hold_clone (h : hold.Hold) : hold.Hold.Insts.CoreCloneClone.clone h = ok h := by
  unfold hold.Hold.Insts.CoreCloneClone.clone
  rcases h with ⟨i, n, u⟩
  simp [key_clone, name_clone, lift]

/-- The model's `released`: live holds of other invites. -/
def Kept (k : Key) (t : U64) (h : hold.Hold) : Bool :=
  decide (t.val < h.until.val) && decide (h.invite ≠ k)

@[step]
theorem hold.kept_spec (h : hold.Hold) (k : Key) (t : U64) :
    hold.kept h k t ⦃ b => b = Kept k t h ⦄ := by
  unfold hold.kept Kept
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ c, hc ⟩
    have : t.val < h.until.val := hb.1 ‹_›
    by_cases hh : h.invite = k
    · simp [hh, hc.2 hh, this]
    · have : ¬ c = true := fun e => hh (hc.1 e)
      simp_all
  · rw [WP.spec_ok]
    have : ¬ t.val < h.until.val := fun e => ‹¬ b = true› (hb.2 e)
    simp [this]

@[step]
theorem hold.release_loop_spec (l : Slice hold.Hold) (k : Key) (t : U64)
    (out : alloc.vec.Vec hold.Hold) (i : Usize) (hi : i.val ≤ l.length)
    (hout : out.val = (l.val.take i.val).filter (Kept k t)) :
    hold.release_loop l k t out i ⦃ r => r.val = l.val.filter (Kept k t) ⦄ := by
  unfold hold.release_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have ht : l.val.take (i.val + 1) = l.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hle : out.length ≤ i.val := by
      simp only [alloc.vec.Vec.length, hout]; exact (List.length_filter_le _ _).trans (by simp)
    step as ⟨ b, hb ⟩
    have hb2 : (if b = true then (hold.Hold.Insts.CoreCloneClone.clone x >>= fun h1 =>
        alloc.vec.Vec.push out h1) else ok out) ⦃ o1 =>
        o1.val = (l.val.take (i.val + 1)).filter (Kept k t) ⦄ := by
      rw [ht, List.filter_append]
      split
      · rw [hold_clone]; simp only [bind_tc_ok]
        step as ⟨ o1, ho1 ⟩
        all_goals first | scalar_tac | (rw [ho1, hout]; subst hx; simp [List.filter_append, List.filter_cons, ← hb, ‹b = true›])
      · rw [WP.spec_ok, hout]; simp_all
    step with hb2 as ⟨ o1, ho1 ⟩
    step as ⟨ i3, hi3 ⟩
    step
    all_goals first | scalar_tac | (rw [hi3]; exact ho1)
  · rw [WP.spec_ok, hout]
    have : l.val.take i.val = l.val := by simp; scalar_tac
    rw [this]
termination_by l.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `release`: exactly the live holds of other invites, in order. -/
@[step]
theorem hold.release_spec (l : Slice hold.Hold) (k : Key) (t : U64) :
    hold.release l k t ⦃ r => r.val = l.val.filter (Kept k t) ⦄ := by
  unfold hold.release
  exact hold.release_loop_spec l k t _ 0#usize (by simp) (by simp)

@[step]
theorem hold.HOLD_SECS_spec : hold.HOLD_SECS ⦃ r => r.val = 30 * 60 ⦄ := by
  unfold hold.HOLD_SECS
  step*

theorem from_residual_err_any {α E : Type} (e : E) :
    core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual α
      (core.convert.FromSame E) (core.result.Result.Err e) = ok (core.result.Result.Err e) := by
  unfold core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual
  simp [core.convert.FromSame, core.convert.FromSame.from]

/-- `place`: refused when `check_hold` refuses; otherwise (unless the clock is at its end) the
holds are the released ones and one more, the invite's, on this name: its live hold kept as it
was, or a new one ending `HOLD_SECS` after now when it had no live hold on this name first. -/
@[step]
theorem hold.place_spec (s : log.Names) (l : Slice hold.Hold) (k : Key) (n : username.Name)
    (t : U64) (hl : l.length < Usize.max) :
    hold.place s l k n t ⦃ r =>
      (¬ HoldOK s l.val k n t → ∃ e, r = .Err e) ∧
      ∀ out, r = .Ok out → HoldOK s l.val k n t ∧
        ∃ x, out.val = l.val.filter (Kept k t) ++ [x] ∧ x.invite = k ∧
          x.name.bytes.val = n.bytes.val ∧
          ((x ∈ l.val ∧ t.val < x.until.val) ∨
           (x.until.val = t.val + 30 * 60 ∧
             ((∀ h ∈ l.val, h.invite = k → t.val < h.until.val → False) ∨
              ∃ h ∈ l.val, h.invite = k ∧ t.val < h.until.val ∧ h.name.bytes.val ≠ n.bytes.val))) ⦄ := by
  unfold hold.place
  step as ⟨ r, hr ⟩
  rcases r with ⟨⟩ | e
  · step as ⟨ cf, hcf ⟩
    rw [hcf]; dsimp only
    have hok : HoldOK s l.val k n t := hr.1 rfl
    step as ⟨ out, hout ⟩
    have hlen : out.length < Usize.max := by
      simp only [alloc.vec.Vec.length, hout]
      exact lt_of_le_of_lt (List.length_filter_le _ _) (by simpa using hl)
    step as ⟨ o, ho ⟩
    rcases o with _ | i
    · step as ⟨ i1, hi1 ⟩
      simp only [lift, bind_ok]
      have hca := U64.checked_add_bv_spec t i1
      rcases ho1 : U64.checked_add t i1 with _ | u <;> rw [ho1] at hca <;> dsimp only
      · rw [WP.spec_ok]; exact ⟨fun _ => ⟨_, rfl⟩, fun o he => by simp at he⟩
      · rw [name_clone]; simp only [bind_ok]
        step as ⟨ out1, hout1 ⟩
        try rw [WP.spec_ok]
        refine ⟨fun h => absurd hok h, fun o he => ?_⟩
        simp only [core.result.Result.Ok.injEq] at he; subst he
        refine ⟨hok, _, by rw [hout1, hout], rfl, rfl, Or.inr ⟨?_, Or.inl fun h hh hk hu => ho h hh ⟨hk, hu⟩⟩⟩
        have := hca; have := hi1; scalar_tac
    · obtain ⟨hi, hik, hil⟩ := ho
      step as ⟨ h, hh ⟩
      step as ⟨ s1, hs1 ⟩
      step as ⟨ b, hb ⟩
      rw [hs1] at hb
      split
      · rw [hold_clone]; simp only [bind_ok]
        step as ⟨ out1, hout1 ⟩
        try rw [WP.spec_ok]
        refine ⟨fun h => absurd hok h, fun o he => ?_⟩
        simp only [core.result.Result.Ok.injEq] at he; subst he
        refine ⟨hok, h, by rw [hout1, hout], by rw [hh]; exact hik, hb.1 ‹_›,
          Or.inl ⟨by rw [hh]; exact List.getElem_mem hi, by rw [hh]; exact hil⟩⟩
      · step as ⟨ i1, hi1 ⟩
        simp only [lift, bind_ok]
        have hca := U64.checked_add_bv_spec t i1
        rcases ho1 : U64.checked_add t i1 with _ | u <;> rw [ho1] at hca <;> dsimp only
        · rw [WP.spec_ok]; exact ⟨fun _ => ⟨_, rfl⟩, fun o he => by simp at he⟩
        · rw [name_clone]; simp only [bind_ok]
          step as ⟨ out1, hout1 ⟩
          try rw [WP.spec_ok]
          refine ⟨fun h => absurd hok h, fun o he => ?_⟩
          simp only [core.result.Result.Ok.injEq] at he; subst he
          refine ⟨hok, _, by rw [hout1, hout], rfl, rfl, Or.inr ⟨?_, Or.inr ⟨h, ?_, ?_, ?_, ?_⟩⟩⟩
          · have := hca; have := hi1; scalar_tac
          · rw [hh]; exact List.getElem_mem hi
          · rw [hh]; exact hik
          · rw [hh]; exact hil
          · exact fun e => ‹¬ b = true› (hb.2 e)
  · step as ⟨ cf, hcf ⟩
    rw [hcf]; dsimp only
    rw [from_residual_err_any]
    rw [WP.spec_ok]
    exact ⟨fun _ => ⟨e, rfl⟩, fun o he => by simp at he⟩

/-- After a hold, every live hold on that name is the invite's: nobody else holds it. -/
theorem hold.place_exclusive {s : log.Names} {l : Slice hold.Hold} {k : Key} {n : username.Name}
    {t : U64} {out : alloc.vec.Vec hold.Hold} (hl : l.length < Usize.max)
    (he : hold.place s l k n t = ok (.Ok out)) :
    ∀ y ∈ out.val, y.name.bytes.val = n.bytes.val → y.invite = k := by
  have hs := hold.place_spec s l k n t hl
  rw [he, WP.spec_ok] at hs
  obtain ⟨hok, x, hout, hxk, -, -⟩ := hs.2 out rfl
  intro y hy hyn
  rw [hout] at hy
  rcases List.mem_append.1 hy with hy | hy
  · obtain ⟨hym, hyk⟩ := List.mem_filter.1 hy
    simp only [Kept, Bool.and_eq_true, decide_eq_true_eq] at hyk
    exact absurd ⟨y, hym, hyk.1, hyn, hyk.2⟩ hok.2.2.2.2
  · simp at hy; subst hy; exact hxk

/-- If every hold ended by `now + HOLD_SECS`, every hold after `place` does too: no hold lasts
past 30 minutes. -/
theorem hold.place_short {s : log.Names} {l : Slice hold.Hold} {k : Key} {n : username.Name}
    {t : U64} {out : alloc.vec.Vec hold.Hold} (hl : l.length < Usize.max)
    (hb : ∀ h ∈ l.val, h.until.val ≤ t.val + 30 * 60)
    (he : hold.place s l k n t = ok (.Ok out)) :
    ∀ y ∈ out.val, y.until.val ≤ t.val + 30 * 60 := by
  have hs := hold.place_spec s l k n t hl
  rw [he, WP.spec_ok] at hs
  obtain ⟨-, x, hout, -, -, hx⟩ := hs.2 out rfl
  intro y hy
  rw [hout] at hy
  rcases List.mem_append.1 hy with hy | hy
  · exact hb y (List.mem_filter.1 hy).1
  · simp at hy; subst hy
    rcases hx with ⟨hm, -⟩ | ⟨h, -⟩
    · exact hb y hm
    · omega

/-- Holding the same name again, while the invite's one live hold is on it, keeps that hold
exactly: no extension. -/
theorem hold.place_no_extension {s : log.Names} {l : Slice hold.Hold} {k : Key}
    {n : username.Name} {t : U64} {out : alloc.vec.Vec hold.Hold} (hl : l.length < Usize.max)
    (h0 : hold.Hold) (hm : h0 ∈ l.val) (hk : h0.invite = k) (hlive : t.val < h0.until.val)
    (hn : h0.name.bytes.val = n.bytes.val)
    (huniq : ∀ h ∈ l.val, h.invite = k → t.val < h.until.val → h = h0)
    (he : hold.place s l k n t = ok (.Ok out)) :
    ∀ y ∈ out.val, y.invite = k → y = h0 := by
  have hs := hold.place_spec s l k n t hl
  rw [he, WP.spec_ok] at hs
  obtain ⟨-, x, hout, hxk, -, hx⟩ := hs.2 out rfl
  intro y hy hyk
  rw [hout] at hy
  rcases List.mem_append.1 hy with hy | hy
  · have := (List.mem_filter.1 hy).2
    simp only [Kept, Bool.and_eq_true, decide_eq_true_eq] at this
    exact absurd hyk this.2
  · simp at hy; subst hy
    rcases hx with ⟨hm', hl'⟩ | ⟨-, hno | ⟨h, hh, hhk, hhl, hhn⟩⟩
    · exact huniq y hm' hxk hl'
    · exact (hno h0 hm hk hlive).elim
    · exact absurd (by rw [huniq h hh hhk hhl]; exact hn) hhn

end AccountsCore
