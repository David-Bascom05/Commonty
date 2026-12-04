import AccountsProofs.Org
import AccountsProofs.Succession
open Aeneas Aeneas.Std Result
open Accounts.Succession

set_option linter.deprecated false

namespace AccountsCore

/-! `org::succeed` and its helpers: the code computes the model's `successor`
(`Accounts.Succession`, copied from `proofs/storage/Accounts/Succession.lean`). -/

/-- The members as the model's candidates: rank, since, last heartbeat (none past `seen`). -/
def cands (ms : List org.Member) (seen : List U64) : List Cand :=
  ms.mapIdx fun i m => ⟨rankN m.role, m.since.val, seen[i]?.map (·.val)⟩

@[simp] theorem cands_length (ms : List org.Member) (seen : List U64) :
    (cands ms seen).length = ms.length := by simp [cands]

theorem cands_get (ms : List org.Member) (seen : List U64) (i : ℕ) (h : i < ms.length) :
    (cands ms seen)[i]'(by simpa using h) = ⟨rankN ms[i].role, ms[i].since.val, seen[i]?.map (·.val)⟩ := by
  simp [cands]

/-- Active in the code's terms. -/
def ActiveAt (seen : List U64) (now : U64) (i : ℕ) : Prop :=
  ∃ h : i < seen.length, now.val < seen[i].val + activeFor

instance (seen : List U64) (now : U64) (i : ℕ) : Decidable (ActiveAt seen now i) := by
  unfold ActiveAt; infer_instance

theorem eligible_iff (ms : List org.Member) (seen : List U64) (now : U64) (want i : ℕ) :
    Eligible (cands ms seen) now.val want i ↔
      ∃ h : i < ms.length, rankN ms[i].role = want ∧ ActiveAt seen now i := by
  unfold Eligible ActiveAt
  constructor
  · rintro ⟨h, hr, ha⟩
    have h' : i < ms.length := by simpa using h
    rw [cands_get _ _ _ h'] at hr ha
    refine ⟨h', hr, ?_⟩
    unfold Active at ha
    simp only at ha
    split at ha
    · rename_i t ht
      simp only [Option.map_eq_some_iff] at ht
      obtain ⟨u, hu, rfl⟩ := ht
      obtain ⟨hl, rfl⟩ := List.getElem?_eq_some_iff.1 hu
      exact ⟨hl, ha⟩
    · exact ha.elim
  · rintro ⟨h, hr, hl, ha⟩
    refine ⟨by simpa using h, ?_⟩
    rw [cands_get _ _ _ h]
    refine ⟨hr, ?_⟩
    unfold Active
    simp only [List.getElem?_eq_getElem hl, Option.map_some]
    exact ha

theorem sinceOf_cands (ms : List org.Member) (seen : List U64) (i : ℕ) (h : i < ms.length) :
    sinceOf (cands ms seen) i = ms[i].since.val := by
  unfold sinceOf
  rw [List.getElem?_eq_getElem (by simpa using h), cands_get _ _ _ h]
  rfl

@[step]
theorem org.ACTIVE_FOR_spec : org.ACTIVE_FOR ⦃ r => r.val = activeFor ⦄ := by
  unfold org.ACTIVE_FOR activeFor
  step*

/-- `active`: seen within the last year. -/
@[step]
theorem org.active_spec (seen now : U64) :
    org.active seen now ⦃ b => b = true ↔ now.val < seen.val + activeFor ⦄ := by
  unfold org.active
  step as ⟨ g, hg ⟩
  simp only [lift, bind_ok]
  have h := U64.checked_add_bv_spec seen g
  split at h <;> rename_i heq <;> rw [heq] <;> simp only [bind_ok, WP.spec_ok]
  · simp only [gt_iff_lt, decide_eq_true_eq]; scalar_tac
  · simp only [true_iff]; have := now.hBounds; scalar_tac

@[step]
theorem org.active_at_spec (seen : Slice U64) (i : Usize) (now : U64) :
    org.active_at seen i now ⦃ b => b = true ↔ ActiveAt seen.val now i.val ⦄ := by
  unfold org.active_at ActiveAt
  simp only []
  split
  · step as ⟨ x, hx ⟩
    step as ⟨ b, hb ⟩
    rw [hb, hx]
    exact ⟨fun h => ⟨by scalar_tac, h⟩, fun ⟨_, h⟩ => h⟩
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists]
    intro h; scalar_tac

@[step]
theorem org.oldest_active_loop_spec (ms : Slice org.Member) (seen : Slice U64) (want : org.Role)
    (now : U64) (best : Option Usize) (i : Usize) (hi : i.val ≤ ms.length)
    (hb : best.map (·.val) = oldestUpTo (cands ms.val seen.val) now.val (rankN want) i.val)
    (hbl : ∀ b ∈ best, b.val < i.val) :
    org.oldest_active_loop ms seen want now best i ⦃ r =>
      r.map (·.val) = oldest (cands ms.val seen.val) now.val (rankN want) ⦄ := by
  unfold org.oldest_active_loop
  simp only []
  split
  · have hil : i.val < ms.val.length := by scalar_tac
    step as ⟨ m, hm ⟩
    step as ⟨ r1, hr1 ⟩
    step as ⟨ r2, hr2 ⟩
    have hnext : oldestUpTo (cands ms.val seen.val) now.val (rankN want) (i.val + 1) =
        let b := oldestUpTo (cands ms.val seen.val) now.val (rankN want) i.val
        if Eligible (cands ms.val seen.val) now.val (rankN want) i.val then
          match b with
          | none => some i.val
          | some b => if sinceOf (cands ms.val seen.val) i.val < sinceOf (cands ms.val seen.val) b
              then some i.val else some b
        else b := rfl
    refine WP.spec_bind (Pₘ := fun best1 => best1.map (·.val) =
        oldestUpTo (cands ms.val seen.val) now.val (rankN want) (i.val + 1) ∧
        ∀ b ∈ best1, b.val < i.val + 1) ?_ ?_
    · rw [hnext]
      dsimp only
      split
      · rename_i hreq
        step as ⟨ a, ha ⟩
        split
        · rename_i hat
          have he : Eligible (cands ms.val seen.val) now.val (rankN want) i.val :=
            (eligible_iff _ _ _ _ _).2 ⟨hil, by rw [← hm, ← hr1, hreq, hr2], ha.1 hat⟩
          rw [if_pos he, ← hb]
          cases best with
          | none =>
            simp only [bind_ok, WP.spec_ok, Option.map_none, Option.map_some, Option.mem_def,
              Option.some.injEq, forall_eq']
            exact ⟨by simp, by omega⟩
          | some b1 =>
            have hb1 : b1.val < i.val := hbl b1 rfl
            simp only [Option.map_some]
            split
            · step as ⟨ m1, hm1 ⟩
              have hs1 : sinceOf (cands ms.val seen.val) i.val = m.since.val := by
                rw [sinceOf_cands _ _ _ hil, hm]
              have hs2 : sinceOf (cands ms.val seen.val) b1.val = m1.since.val := by
                rw [sinceOf_cands _ _ _ (by omega), hm1]
              rw [hs1, hs2]
              split
              · simp only [bind_ok, WP.spec_ok, Option.map_some, Option.mem_def,
                  Option.some.injEq, forall_eq']
                rw [if_pos (by scalar_tac)]; exact ⟨by simp, by omega⟩
              · simp only [bind_ok, WP.spec_ok, Option.map_some, Option.mem_def,
                  Option.some.injEq, forall_eq']
                rw [if_neg (by scalar_tac)]; exact ⟨by simp, by omega⟩
            · exfalso; scalar_tac
        · rename_i hat
          have he : ¬ Eligible (cands ms.val seen.val) now.val (rankN want) i.val := by
            rw [eligible_iff]; rintro ⟨-, -, h⟩; exact hat (ha.2 h)
          rw [if_neg he, WP.spec_ok]
          exact ⟨hb, fun b hb' => by have := hbl b hb'; omega⟩
      · rename_i hrne
        have he : ¬ Eligible (cands ms.val seen.val) now.val (rankN want) i.val := by
          rw [eligible_iff]; rintro ⟨_, hr, -⟩; apply hrne
          have : r1.val = r2.val := by rw [hr1, hr2, ← hr, hm]
          scalar_tac
        rw [if_neg he, WP.spec_ok]
        exact ⟨hb, fun b hb' => by have := hbl b hb'; omega⟩
    · rintro best1 ⟨hb1, hbl1⟩
      step as ⟨ i4, hi4 ⟩
      step
      all_goals first | scalar_tac | (rw [hi4]; exact hb1) | (rw [hi4]; exact hbl1)
  · rw [WP.spec_ok]
    have : i.val = ms.val.length := by scalar_tac
    unfold oldest; rw [hb, this, cands_length]
termination_by ms.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem org.oldest_active_spec (ms : Slice org.Member) (seen : Slice U64) (want : org.Role)
    (now : U64) :
    org.oldest_active ms seen want now ⦃ r =>
      r.map (·.val) = oldest (cands ms.val seen.val) now.val (rankN want) ⦄ := by
  unfold org.oldest_active
  exact org.oldest_active_loop_spec ms seen want now none 0#usize (by simp) rfl (by simp)

/-- `successor` computes the model's successor of the members' candidates. -/
@[step]
theorem org.successor_spec (ms : Slice org.Member) (seen : Slice U64) (now : U64) :
    org.successor ms seen now ⦃ r =>
      r.map (·.val) = Accounts.Succession.successor (cands ms.val seen.val) now.val ⦄ := by
  unfold org.successor Accounts.Succession.successor
  step as ⟨ o, ho ⟩
  simp only [rankN] at ho
  rcases o with _ | x
  · simp only [Option.map_none] at ho
    rw [← ho]; dsimp only
    step as ⟨ r, hr ⟩
    simpa [rankN] using hr
  · simp only [Option.map_some] at ho
    rw [← ho]; dsimp only; rw [WP.spec_ok]; rfl

/-- The code's successor has every property the model proves: unique, never a guest or an
owner, never inactive, an admin while one is active. -/
theorem org.successor_correct (ms : Slice org.Member) (seen : Slice U64) (now : U64) :
    org.successor ms seen now ⦃ r => (∀ i, r = some i → IsSuccessor (cands ms.val seen.val)
      now.val i.val) ∧ (r = none → ∀ j, ¬ Eligible (cands ms.val seen.val) now.val 2 j ∧
        ¬ Eligible (cands ms.val seen.val) now.val 1 j) ⦄ := by
  apply WP.spec_mono (org.successor_spec ms seen now)
  intro r hr
  have h := Accounts.Succession.successor_spec (cands ms.val seen.val) now.val
  constructor
  · rintro i rfl
    simp only [Option.map_some] at hr
    rw [← hr] at h; exact h
  · rintro rfl
    simp only [Option.map_none] at hr
    rw [← hr] at h; exact h

@[step]
theorem org.has_active_owner_loop_spec (ms : Slice org.Member) (seen : Slice U64) (now : U64)
    (i : Usize) (hi : i.val ≤ ms.length)
    (hpre : ∀ j < i.val, ¬ Eligible (cands ms.val seen.val) now.val 3 j) :
    org.has_active_owner_loop ms seen now i ⦃ b =>
      b = true ↔ ∃ j, Eligible (cands ms.val seen.val) now.val 3 j ⦄ := by
  unfold org.has_active_owner_loop
  simp only []
  split
  · have hil : i.val < ms.val.length := by scalar_tac
    step as ⟨ m, hm ⟩
    step as ⟨ b, hb ⟩
    have hown : roleOwner m.role = true ↔ rankN ms.val[i.val].role = 3 := by
      rw [← hm]; cases m.role <;> simp [roleOwner, rankN]
    split
    · step as ⟨ c, hc ⟩
      split
      · rw [WP.spec_ok]; simp only [true_iff]
        exact ⟨i.val, (eligible_iff _ _ _ _ _).2 ⟨hil, hown.1 (hb ▸ ‹b = true›), hc.1 ‹_›⟩⟩
      · step as ⟨ i2, hi2 ⟩
        have hpre' : ∀ j < i2.val, ¬ Eligible (cands ms.val seen.val) now.val 3 j := by
          intro j hj he
          rcases Nat.lt_or_ge j i.val with h | h
          · exact hpre j h he
          · have : j = i.val := by scalar_tac
            subst this
            obtain ⟨-, -, ha⟩ := (eligible_iff _ _ _ _ _).1 he
            exact ‹¬ c = true› (hc.2 ha)
        step
        all_goals first | scalar_tac | exact hpre'
    · step as ⟨ i2, hi2 ⟩
      have hpre' : ∀ j < i2.val, ¬ Eligible (cands ms.val seen.val) now.val 3 j := by
        intro j hj he
        rcases Nat.lt_or_ge j i.val with h | h
        · exact hpre j h he
        · have : j = i.val := by scalar_tac
          subst this
          obtain ⟨_, hr, -⟩ := (eligible_iff _ _ _ _ _).1 he
          exact ‹¬ b = true› (hb ▸ hown.2 hr)
      step
      all_goals first | scalar_tac | exact hpre'
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists]
    intro j he
    exact hpre j (by have := eligible_lt he; simp at this; scalar_tac) he
termination_by ms.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `has_active_owner`: some owner is active. -/
@[step]
theorem org.has_active_owner_spec (ms : Slice org.Member) (seen : Slice U64) (now : U64) :
    org.has_active_owner ms seen now ⦃ b =>
      b = true ↔ ∃ j, Eligible (cands ms.val seen.val) now.val 3 j ⦄ := by
  unfold org.has_active_owner
  exact org.has_active_owner_loop_spec ms seen now 0#usize (by simp) (by intro j h; simp at h)

/-- An inactive owner steps down to member. -/
def retired (seen : List U64) (now : U64) (j : ℕ) (m : org.Member) : org.Member :=
  if roleOwner m.role = true ∧ ¬ ActiveAt seen now j then { m with role := .Member, since := now }
  else m

def RetiredUpTo (seen : List U64) (now : U64) (orig l : List org.Member) (n : ℕ) : Prop :=
  l.length = orig.length ∧ ∀ j (h : j < orig.length) (h' : j < l.length),
    l[j] = if j < n then retired seen now j orig[j] else orig[j]

@[step]
theorem org.retire_owners_loop_spec (ms : alloc.vec.Vec org.Member) (seen : Slice U64) (now : U64)
    (i : Usize) (orig : List org.Member) (hi : i.val ≤ orig.length)
    (hv : RetiredUpTo seen.val now orig ms.val i.val) :
    org.retire_owners_loop ms seen now i ⦃ r => r.val = orig.mapIdx (retired seen.val now) ⦄ := by
  obtain ⟨hlen, hv⟩ := hv
  unfold org.retire_owners_loop
  simp only [alloc.vec.Vec.len]
  split
  · have hil : i.val < orig.length := by scalar_tac
    step as ⟨ m, hm ⟩
    have hmo : m = orig[i.val] := by
      rw [hm, hv i.val hil (by omega)]; simp
    step as ⟨ b, hb ⟩
    have hret : retired seen.val now i.val orig[i.val] =
        if roleOwner m.role = true ∧ ¬ ActiveAt seen.val now i.val then
          { m with role := .Member, since := now } else m := by
      rw [hmo]; rfl
    refine WP.spec_bind (Pₘ := fun ms1 => RetiredUpTo seen.val now orig ms1.val (i.val + 1)) ?_ ?_
    · split
      · step as ⟨ c, hc ⟩
        split
        · rw [WP.spec_ok]
          refine ⟨hlen, fun j h h' => ?_⟩
          rw [hv j h h']
          by_cases hj : j < i.val
          · rw [if_pos hj, if_pos (by omega)]
          · by_cases hji : j = i.val
            · subst hji
              rw [if_neg hj, if_pos (by omega), hret, if_neg, hmo]
              rintro ⟨-, h2⟩; exact h2 (hc.1 ‹_›)
            · rw [if_neg hj, if_neg (by omega)]
        · step as ⟨ m1, back, hm1, hback ⟩
          subst hback
          step as ⟨ m2, back1, hm2, hback1 ⟩
          subst hback1
          refine ⟨by simp [hlen], fun j h h' => ?_⟩
          simp only [alloc.vec.Vec.set_val_eq, List.getElem_set]
          by_cases hji : i.val = j
          · subst hji
            have hcond : roleOwner m.role = true ∧ ¬ ActiveAt seen.val now i.val :=
              ⟨hb ▸ ‹b = true›, fun h => ‹¬ c = true› (hc.2 h)⟩
            rw [if_pos (show i.val < i.val + 1 by omega), hret, if_pos hcond]
            simp [hm2, hm1, ← hm]
          · rw [if_neg hji]
            simp only [alloc.vec.Vec.set_val_eq, List.getElem_set, if_neg hji]
            rw [hv j h (by simpa using h')]
            by_cases hj : j < i.val
            · rw [if_pos hj, if_pos (by omega)]
            · rw [if_neg hj, if_neg (by omega)]
      · rw [WP.spec_ok]
        refine ⟨hlen, fun j h h' => ?_⟩
        rw [hv j h h']
        by_cases hj : j < i.val
        · rw [if_pos hj, if_pos (by omega)]
        · by_cases hji : j = i.val
          · subst hji
            rw [if_neg hj, if_pos (by omega), hret, if_neg, hmo]
            rintro ⟨h1, -⟩; exact ‹¬ b = true› (hb ▸ h1)
          · rw [if_neg hj, if_neg (by omega)]
    · intro ms1 hms1
      step as ⟨ i2, hi2 ⟩
      step with org.retire_owners_loop_spec ms1 seen now i2 orig (by scalar_tac)
        (by rw [hi2]; exact hms1) as ⟨ r, hr ⟩
      exact hr
  · rw [WP.spec_ok]
    apply List.ext_getElem (by simp [hlen])
    intro j h1 h2
    rw [hv j (by simpa using h2) h1, if_pos (by scalar_tac)]
    simp
termination_by orig.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem org.retire_owners_spec (ms : alloc.vec.Vec org.Member) (seen : Slice U64) (now : U64) :
    org.retire_owners ms seen now ⦃ r => r.val = ms.val.mapIdx (retired seen.val now) ⦄ := by
  unfold org.retire_owners
  exact org.retire_owners_loop_spec ms seen now 0#usize ms.val (by simp)
    ⟨rfl, fun j h h' => by simp⟩

theorem retired_key (seen : List U64) (now : U64) (j : ℕ) (m : org.Member) :
    (retired seen now j m).key = m.key := by
  unfold retired; split <;> rfl

theorem retired_not_owner {seen : List U64} {now : U64} {j : ℕ} {m : org.Member}
    (h : roleOwner m.role = true → ¬ ActiveAt seen now j) : (retired seen now j m).role ≠ .Owner := by
  unfold retired; split
  · simp
  · rename_i hc
    intro hown
    apply hc
    have ho : roleOwner m.role = true := by simp [hown, roleOwner]
    exact ⟨ho, h ho⟩

/-- `succeed`: refused while an owner is active; `NoSuccessor` when no admin or member is
active (the organisation closes); otherwise the model's successor becomes the one owner,
inactive owners become members, keys, epoch and settings unchanged. -/
theorem org.succeed_spec (o : org.Org) (seen : Slice U64) (now : U64) :
    org.succeed o seen now ⦃ p =>
      ((∃ j, Eligible (cands o.members.val seen.val) now.val 3 j) →
        p = (.Err .NotAllowed, o)) ∧
      ((¬ ∃ j, Eligible (cands o.members.val seen.val) now.val 3 j) →
        Accounts.Succession.successor (cands o.members.val seen.val) now.val = none →
        p = (.Err .NoSuccessor, o)) ∧
      (∀ i, p.1 = .Ok i → IsSuccessor (cands o.members.val seen.val) now.val i.val ∧
        p.2.epoch = o.epoch ∧ p.2.settings = o.settings ∧
        p.2.members.val.length = o.members.val.length ∧
        (∀ j (h : j < p.2.members.val.length) (h' : j < o.members.val.length),
          p.2.members.val[j].key = o.members.val[j].key) ∧
        ∀ j (h : j < p.2.members.val.length), p.2.members.val[j].role = .Owner ↔ j = i.val) ⦄ := by
  unfold org.succeed
  step as ⟨ b, hb ⟩
  simp only [Vec.deref_val] at hb
  split
  · rw [WP.spec_ok]
    refine ⟨by intros; rfl, by intro hno; exfalso; exact hno (hb.1 ‹_›), by intro i h; simp at h⟩
  · have hno : ¬ ∃ j, Eligible (cands o.members.val seen.val) now.val 3 j :=
      fun h => ‹¬ b = true› (hb.2 h)
    step with org.successor_correct as ⟨ r, hr1, hr2 ⟩
    simp only [Vec.deref_val] at hr1 hr2
    split
    · rw [WP.spec_ok]
      refine ⟨by intros; exfalso; exact hno ⟨_, ‹_›⟩, by intros; rfl, by intro i h; simp at h⟩
    · rename_i i
      have hsucc := hr1 i rfl
      obtain ⟨hil, hrank⟩ := Accounts.Succession.successor_not_guest hsucc
      have hil' : i.val < o.members.val.length := by simpa using hil
      step as ⟨ v, hv ⟩
      have hvl : v.val.length = o.members.val.length := by simp [hv]
      have hvj : ∀ j (h : j < v.val.length) (h' : j < o.members.val.length),
          v.val[j] = retired seen.val now j o.members.val[j] := by
        intro j h h'; simp [hv]
      have hsl : ∀ j (h : j < o.members.val.length), roleOwner o.members.val[j].role = true →
          ¬ ActiveAt seen.val now j := by
        intro j h hj ha
        apply hno
        refine ⟨j, (eligible_iff _ _ _ _ _).2 ⟨h, ?_, ha⟩⟩
        revert hj; cases o.members.val[j].role <;> simp [roleOwner, rankN]
      split
      · step as ⟨ m, back, hm, hback ⟩
        subst hback
        step as ⟨ m1, back1, hm1, hback1 ⟩
        subst hback1
        refine ⟨by intros; exfalso; exact hno ⟨_, ‹_›⟩, fun _ hn => ?_, fun i' h => ?_⟩
        · exfalso; rw [← Accounts.Succession.successor_eq_iff] at hsucc; rw [hsucc] at hn; cases hn
        · simp only [core.result.Result.Ok.injEq] at h; subst h
          have hiv : i.val < v.val.length := by rw [hvl]; exact hil'
          have hkey : ∀ j (h1 : j < v.val.length) (h2 : j < o.members.val.length),
              (v.val[j]).key = o.members.val[j].key := by
            intro j h1 h2; rw [hvj j h1 h2, retired_key]
          have hrole : ∀ j (h1 : j < v.val.length) (h2 : j < o.members.val.length),
              (v.val[j]).role ≠ .Owner := by
            intro j h1 h2; rw [hvj j h1 h2]; exact retired_not_owner (hsl j h2)
          refine ⟨hsucc, ?_⟩
          try simp only [true_and, and_true]
          refine ⟨by simp [hvl], fun j h h' => ?_, fun j h => ?_⟩
          · simp only [alloc.vec.Vec.set_val_eq, List.getElem_set, hm1, hm]
            by_cases hij : i.val = j
            · subst hij; simp only [↓reduceIte]; exact hkey _ hiv hil'
            · simp only [hij, ↓reduceIte]; exact hkey j (by simpa using h) h'
          · have hj : j < o.members.val.length := by simpa [hvl] using h
            simp only [alloc.vec.Vec.set_val_eq, List.getElem_set]
            by_cases hij : i.val = j
            · subst hij; simp [hm1]
            · simp only [hij, ↓reduceIte]
              constructor
              · intro h2; exact absurd h2 (hrole j (by simpa using h) hj)
              · intro h2; exact absurd h2.symm hij
      · exfalso; scalar_tac

end AccountsCore
