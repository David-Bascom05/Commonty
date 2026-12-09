import AccountsProofs.Keys
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace AccountsCore

/-! ## Derived impls -/

theorem org.Role.Insts.CoreCmpPartialEqRole.eq_spec (a b : org.Role) :
    org.Role.Insts.CoreCmpPartialEqRole.eq a b ⦃ r => r = true ↔ a = b ⦄ := by
  unfold org.Role.Insts.CoreCmpPartialEqRole.eq
  cases a <;> cases b <;> simp [read_discriminant, org.Role.read_discriminant, org.StorageMode.read_discriminant] <;> scalar_tac

theorem org.StorageMode.Insts.CoreCmpPartialEqStorageMode.eq_spec (a b : org.StorageMode) :
    org.StorageMode.Insts.CoreCmpPartialEqStorageMode.eq a b ⦃ r => r = true ↔ a = b ⦄ := by
  unfold org.StorageMode.Insts.CoreCmpPartialEqStorageMode.eq
  cases a <;> cases b <;> simp [read_discriminant, org.Role.read_discriminant, org.StorageMode.read_discriminant] <;> scalar_tac

theorem org.Leaving.Insts.CoreCmpPartialEqLeaving.eq_spec (a b : org.Leaving) :
    org.Leaving.Insts.CoreCmpPartialEqLeaving.eq a b ⦃ r => r = true ↔ a = b ⦄ := by
  unfold org.Leaving.Insts.CoreCmpPartialEqLeaving.eq
  cases a <;> cases b <;> simp [read_discriminant, org.Leaving.read_discriminant] <;> scalar_tac

theorem org.Removers.Insts.CoreCmpPartialEqRemovers.eq_spec (a b : org.Removers) :
    org.Removers.Insts.CoreCmpPartialEqRemovers.eq a b ⦃ r => r = true ↔ a = b ⦄ := by
  unfold org.Removers.Insts.CoreCmpPartialEqRemovers.eq
  cases a <;> cases b <;> simp [read_discriminant, org.Removers.read_discriminant] <;> scalar_tac

theorem org.Refused.Insts.CoreCmpPartialEqRefused.eq_spec (a b : org.Refused) :
    org.Refused.Insts.CoreCmpPartialEqRefused.eq a b ⦃ r => r = true ↔ a = b ⦄ := by
  unfold org.Refused.Insts.CoreCmpPartialEqRefused.eq
  cases a <;> cases b <;> simp [read_discriminant, org.Refused.read_discriminant] <;> scalar_tac

theorem org.Settings.Insts.CoreCmpPartialEqSettings.eq_spec (a b : org.Settings) :
    org.Settings.Insts.CoreCmpPartialEqSettings.eq a b ⦃ r => r = true ↔ a = b ⦄ := by
  unfold org.Settings.Insts.CoreCmpPartialEqSettings.eq
  obtain ⟨s1, l1, r1, h1⟩ := a
  obtain ⟨s2, l2, r2, h2⟩ := b
  split
  · step with org.StorageMode.Insts.CoreCmpPartialEqStorageMode.eq_spec as ⟨ x, hx ⟩
    split
    · step with org.Leaving.Insts.CoreCmpPartialEqLeaving.eq_spec as ⟨ y, hy ⟩
      split
      · step with org.Removers.Insts.CoreCmpPartialEqRemovers.eq_spec as ⟨ z, hz ⟩
        simp_all
      · simp_all
    · simp_all
  · simp_all

theorem org.Settings.Insts.CoreCmpEq.assert_fields_are_eq_spec (a : org.Settings) :
    org.Settings.Insts.CoreCmpEq.assert_fields_are_eq a ⦃ _ => True ⦄ := by
  unfold org.Settings.Insts.CoreCmpEq.assert_fields_are_eq; simp

theorem org.Role.Insts.CoreCloneClone.clone_spec (a : org.Role) :
    org.Role.Insts.CoreCloneClone.clone a ⦃ r => r = a ⦄ := by
  unfold org.Role.Insts.CoreCloneClone.clone; simp

theorem org.StorageMode.Insts.CoreCloneClone.clone_spec (a : org.StorageMode) :
    org.StorageMode.Insts.CoreCloneClone.clone a ⦃ r => r = a ⦄ := by
  unfold org.StorageMode.Insts.CoreCloneClone.clone; simp

theorem org.Leaving.Insts.CoreCloneClone.clone_spec (a : org.Leaving) :
    org.Leaving.Insts.CoreCloneClone.clone a ⦃ r => r = a ⦄ := by
  unfold org.Leaving.Insts.CoreCloneClone.clone; simp

theorem org.Removers.Insts.CoreCloneClone.clone_spec (a : org.Removers) :
    org.Removers.Insts.CoreCloneClone.clone a ⦃ r => r = a ⦄ := by
  unfold org.Removers.Insts.CoreCloneClone.clone; simp

theorem org.Settings.Insts.CoreCloneClone.clone_spec (a : org.Settings) :
    org.Settings.Insts.CoreCloneClone.clone a ⦃ r => r = a ⦄ := by
  unfold org.Settings.Insts.CoreCloneClone.clone; simp

theorem org.Member.Insts.CoreCloneClone.clone_spec (a : org.Member) :
    org.Member.Insts.CoreCloneClone.clone a ⦃ r => r = a ⦄ := by
  unfold org.Member.Insts.CoreCloneClone.clone; simp

theorem org.Op.Insts.CoreCloneClone.clone_spec (a : org.Op) :
    org.Op.Insts.CoreCloneClone.clone a ⦃ r => r = a ⦄ := by
  unfold org.Op.Insts.CoreCloneClone.clone; simp

theorem org.Refused.Insts.CoreCloneClone.clone_spec (a : org.Refused) :
    org.Refused.Insts.CoreCloneClone.clone a ⦃ r => r = a ⦄ := by
  unfold org.Refused.Insts.CoreCloneClone.clone; simp

theorem org.Org.Insts.CoreCloneClone.clone_spec (o : org.Org) :
    org.Org.Insts.CoreCloneClone.clone o ⦃ r => r = o ⦄ := by
  unfold org.Org.Insts.CoreCloneClone.clone
  have hc : alloc.vec.CloneVec.clone org.Member.Insts.CoreCloneClone o.members
      ⦃ w => w = o.members ⦄ := by
    unfold alloc.vec.CloneVec.clone
    apply WP.spec_bind (Slice.clone_spec (fun x _ => rfl))
    intro s hs; simp [← hs]
  simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
  step with hc as ⟨ v, hv ⟩
  simp [hv, core.clone.impls.CloneU64.clone, org.Settings.Insts.CoreCloneClone.clone]

/-! ## Roles and permissions -/

def roleOwner : org.Role → Bool
  | .Owner => true
  | _ => false

def roleManager : org.Role → Bool
  | .Owner => true
  | .Admin => true
  | _ => false

def roleWrites : org.Role → Bool
  | .Guest => false
  | _ => true

def removerB (r : org.Role) (s : org.Settings) : Bool :=
  match s.removers with
  | .Owners => roleOwner r
  | .OwnersAndAdmins => roleManager r

/-- The permission table of `org::may`. -/
def mayB (r : org.Role) (op : org.Op) (s : org.Settings) : Bool :=
  match op with
  | .Write => roleWrites r
  | .Add _ _ => roleManager r
  | .SetRole _ _ => roleManager r
  | .Remove _ => removerB r s
  | .Leave => true
  | .Configure _ => roleManager r
  | .Delete => roleOwner r

@[step]
theorem org.is_owner_spec (r : org.Role) : org.is_owner r ⦃ b => b = roleOwner r ⦄ := by
  unfold org.is_owner; cases r <;> simp [roleOwner]

@[step]
theorem org.is_manager_spec (r : org.Role) : org.is_manager r ⦃ b => b = roleManager r ⦄ := by
  unfold org.is_manager; cases r <;> simp [roleManager]

@[step]
theorem org.may_write_spec (r : org.Role) : org.may_write r ⦃ b => b = roleWrites r ⦄ := by
  unfold org.may_write; cases r <;> simp [roleWrites]

@[step]
theorem org.may_remove_spec (r : org.Role) (s : org.Settings) :
    org.may_remove r s ⦃ b => b = removerB r s ⦄ := by
  unfold org.may_remove removerB
  split <;> rename_i h <;> rw [h] <;> step* <;> simp_all

/-- `may` is exactly the permission table `mayB`. -/
@[step]
theorem org.may_spec (r : org.Role) (op : org.Op) (s : org.Settings) :
    org.may r op s ⦃ b => b = mayB r op s ⦄ := by
  unfold org.may mayB
  split <;> step* <;> simp_all

/-- A guest may do nothing but leave. -/
theorem mayB_guest (op : org.Op) (s : org.Settings) (h : mayB .Guest op s = true) :
    op = .Leave := by
  cases op <;> simp_all [mayB, roleWrites, roleManager, roleOwner, removerB]
  split at h <;> simp_all

/-- Only owners delete. -/
theorem mayB_delete (r : org.Role) (s : org.Settings) : mayB r .Delete s = true ↔ r = .Owner := by
  cases r <;> simp [mayB, roleOwner]

@[step]
theorem org.things_leave_spec (s : org.Settings) :
    org.things_leave s ⦃ b => b = true ↔ s.leaving = .Go ⦄ := by
  unfold org.things_leave; split <;> simp_all

theorem org.family_spec :
    org.family ⦃ s => s = ⟨.Shared, .Go, .Owners, 0#u8⟩ ⦄ := by
  unfold org.family; simp

theorem org.work_spec :
    org.work ⦃ s => s = ⟨.Owners, .Stay, .OwnersAndAdmins, 0#u8⟩ ⦄ := by
  unfold org.work; simp

theorem org.new_org_spec (k : Key) (st : org.Settings) (now : U64) :
    org.new_org k st now ⦃ o => o.members.val = [⟨k, .Owner, now⟩] ∧ o.epoch.val = 0 ∧
      o.settings = st ⦄ := by
  unfold org.new_org
  step as ⟨ v, hv ⟩
  simp_all

/-! ## Lookups -/

/-- `r` is the first index of a member with key `k`, or none if no member has it. -/
def FirstMember (l : List org.Member) (k : Key) (r : Option Usize) : Prop :=
  match r with
  | none => ∀ m ∈ l, m.key ≠ k
  | some x => ∃ h : x.val < l.length, l[x.val].key = k ∧ ∀ j (hj : j < x.val), (l[j]'(by omega)).key ≠ k

@[step]
theorem org.member_of_loop_spec (ms : Slice org.Member) (k : Key) (i : Usize)
    (hi : i.val ≤ ms.length) (hpre : ∀ j (hj : j < ms.length), j < i.val → ms.val[j].key ≠ k) :
    org.member_of_loop ms k i ⦃ r => FirstMember ms.val k r ⦄ := by
  unfold org.member_of_loop
  simp only []
  split
  · step as ⟨ m, hm ⟩
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      rw [WP.spec_ok]
      refine ⟨by scalar_tac, ?_, fun j hj => hpre j (by scalar_tac) hj⟩
      rw [← hm]; exact hb.1 hbt
    · rename_i hbf
      step as ⟨ i2, hi2 ⟩
      have hpre' : ∀ j (hj : j < ms.length), j < i2.val → ms.val[j].key ≠ k := by
        intro j hj hji
        rcases Nat.lt_or_ge j i.val with h | h
        · exact hpre j hj h
        · have : j = i.val := by scalar_tac
          subst this; rw [← hm]; exact fun h => hbf (hb.2 h)
      step
      all_goals first | scalar_tac | exact hpre'
  · rw [WP.spec_ok]
    intro m hmem
    obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hmem
    exact hpre j hj (by scalar_tac)
termination_by ms.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem org.member_of_spec (ms : Slice org.Member) (k : Key) :
    org.member_of ms k ⦃ r => FirstMember ms.val k r ⦄ := by
  unfold org.member_of
  step <;> first | scalar_tac | (intro j _ h; simp at h)

theorem FirstMember_none_iff {l : List org.Member} {k : Key} {r : Option Usize}
    (h : FirstMember l k r) : r = none ↔ ∀ m ∈ l, m.key ≠ k := by
  cases r with
  | none => simpa [FirstMember] using h
  | some x =>
    obtain ⟨hx, hk, -⟩ := h
    simp only [reduceCtorEq, false_iff, not_forall, not_not]
    exact ⟨_, List.getElem_mem hx, hk⟩

def ownerCount (l : List org.Member) : ℕ := l.countP fun m => roleOwner m.role

@[step]
theorem org.owners_loop_spec (ms : Slice org.Member) (n i : Usize)
    (hi : i.val ≤ ms.length) (hn : n.val = ownerCount (ms.val.take i.val)) :
    org.owners_loop ms n i ⦃ r => r.val = ownerCount ms.val ⦄ := by
  unfold org.owners_loop
  simp only []
  split
  · step as ⟨ m, hm ⟩
    step as ⟨ b, hb ⟩
    have htake : ms.val.take (i.val + 1) = ms.val.take i.val ++ [m] := by
      rw [hm]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hle : ownerCount (ms.val.take i.val) ≤ i.val := by
      unfold ownerCount
      exact (List.countP_le_length).trans (by simp)
    have hb' : (if b = true then n + 1#usize else ok n) ⦃ n1 =>
        n1.val = ownerCount (ms.val.take (i.val + 1)) ⦄ := by
      rw [htake]; unfold ownerCount; rw [List.countP_append]
      split
      · rename_i hbt
        step as ⟨ n1, hn1 ⟩
        · rw [hn1, hn]; unfold ownerCount; simp [← hb, hbt]
      · rename_i hbf
        rw [WP.spec_ok, hn]; unfold ownerCount
        simp only [Bool.not_eq_true] at hbf
        simp [← hb, hbf]
    step with hb' as ⟨ n1, hn1 ⟩
    step as ⟨ i2, hi2 ⟩
    step
    all_goals first | scalar_tac | (rw [hi2]; exact hn1)
  · rw [WP.spec_ok, hn]
    have : ms.val.take i.val = ms.val := by simp; scalar_tac
    rw [this]
termination_by ms.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `owners` counts the owners. -/
@[step]
theorem org.owners_spec (ms : Slice org.Member) :
    org.owners ms ⦃ r => r.val = ownerCount ms.val ⦄ := by
  unfold org.owners
  step <;> first | scalar_tac | simp [ownerCount]

@[step]
theorem org.member_is_spec (m : org.Member) (k : Key) :
    org.member_is m k ⦃ b => b = true ↔ m.key = k ⦄ := by
  unfold org.member_is; step*

def keep (k : Key) (m : org.Member) : Bool := !decide (m.key = k)

@[step]
theorem org.without_loop_spec (ms : Slice org.Member) (k : Key) (v : alloc.vec.Vec org.Member)
    (i : Usize) (hi : i.val ≤ ms.length) (hv : v.val = (ms.val.take i.val).filter (keep k)) :
    org.without_loop ms k v i ⦃ r => r.val = ms.val.filter (keep k) ⦄ := by
  unfold org.without_loop
  simp only []
  split
  · step as ⟨ m, hm ⟩
    step as ⟨ b, hb ⟩
    have htake : ms.val.take (i.val + 1) = ms.val.take i.val ++ [m] := by
      rw [hm]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hvl : v.length ≤ i.val := by
      simp only [alloc.vec.Vec.length, hv]
      exact (List.length_filter_le _ _).trans (by simp)
    have hb' : (if b = true then ok v else alloc.vec.Vec.push v m) ⦃ v1 =>
        v1.val = (ms.val.take (i.val + 1)).filter (keep k) ⦄ := by
      rw [htake, List.filter_append]
      split
      · rename_i hbt
        rw [WP.spec_ok, hv]; simp [keep, hb.1 hbt]
      · rename_i hbf
        step as ⟨ v1, hv1 ⟩
        rw [hv1, hv]
        have : m.key ≠ k := fun h => hbf (hb.2 h)
        simp [keep, this]
    step with hb' as ⟨ v1, hv1 ⟩
    step as ⟨ i2, hi2 ⟩
    step
    all_goals first | scalar_tac | (rw [hi2]; exact hv1)
  · rw [WP.spec_ok, hv]
    have : ms.val.take i.val = ms.val := by simp; scalar_tac
    rw [this]
termination_by ms.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `without` keeps the members whose key is not `k`, in order. -/
@[step]
theorem org.without_spec (ms : Slice org.Member) (k : Key) :
    org.without ms k ⦃ r => r.val = ms.val.filter (keep k) ⦄ := by
  unfold org.without
  step <;> first | scalar_tac | simp

/-- `last_owner`: member `i` is an owner and the only one. -/
@[step]
theorem org.last_owner_spec (ms : Slice org.Member) (i : Usize) :
    org.last_owner ms i ⦃ b => b = true ↔
      ∃ h : i.val < ms.length, roleOwner ms.val[i.val].role = true ∧ ownerCount ms.val ≤ 1 ⦄ := by
  unfold org.last_owner
  simp only []
  split
  · step as ⟨ m, hm ⟩
    step as ⟨ b, hb ⟩
    split
    · step as ⟨ n, hn ⟩
      simp only [decide_eq_true_eq]
      constructor
      · intro h; exact ⟨by scalar_tac, by rw [← hm, ← hb]; assumption, by scalar_tac⟩
      · rintro ⟨-, -, h⟩; scalar_tac
    · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists, not_and]
      intro _ h; rw [← hm, ← hb] at h; simp_all
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists]
    intro h; scalar_tac

/-! ## Leaving, keys, and `act` -/

/-- `drop_member`: the key's entries go and the epoch moves on; at `u64::MAX` it refuses with
`Exhausted` and changes nothing. -/
@[step]
theorem org.drop_member_spec (o : org.Org) (k : Key) :
    org.drop_member o k ⦃ p =>
      (o.epoch.val < U64.max → p.1 = .Ok () ∧ p.2.members.val = o.members.val.filter (keep k) ∧
        p.2.epoch.val = o.epoch.val + 1 ∧ p.2.settings = o.settings) ∧
      (U64.max ≤ o.epoch.val → p = (.Err .Exhausted, o)) ⦄ := by
  unfold org.drop_member
  simp only [lift, Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
  have h := U64.checked_add_bv_spec o.epoch 1#u64
  split at h <;> rename_i heq <;> rw [heq] <;> simp only [Aeneas.Std.bind_ok, Aeneas.Std.bind_tc_ok]
  · step as ⟨ v, hv ⟩
    simp only [Vec.deref_val] at hv
    refine ⟨fun _ => ?_, fun hm => ?_⟩
    · simp only [hv, true_and]; scalar_tac
    · scalar_tac
  · rw [WP.spec_ok]
    refine ⟨fun hlt => ?_, fun _ => rfl⟩
    scalar_tac

/-- `keys_for`: the current epoch for a member, nothing for anyone else. -/
theorem org.keys_for_spec (o : org.Org) (k : Key) :
    org.keys_for o k ⦃ r => (r = some o.epoch ↔ ∃ m ∈ o.members.val, m.key = k) ∧
      (r = none ↔ ∀ m ∈ o.members.val, m.key ≠ k) ⦄ := by
  unfold org.keys_for
  step as ⟨ r, hr ⟩
  simp only [Vec.deref_val] at hr
  have hn := FirstMember_none_iff hr
  split
  · rw [WP.spec_ok]
    simp only [reduceCtorEq, false_iff, not_exists, not_and, true_iff]
    exact ⟨fun m hm hk => hn.1 rfl m hm hk, hn.1 rfl⟩
  · rw [WP.spec_ok]
    simp only [reduceCtorEq, false_iff, true_iff] at hn ⊢
    simp only [not_forall, not_not] at hn
    obtain ⟨m, hm, hk⟩ := hn
    exact ⟨⟨m, hm, hk⟩, fun h => h m hm hk⟩

/-! ## Ranks and who may assign a role -/

def rankN : org.Role → ℕ
  | .Owner => 3
  | .Admin => 2
  | .Member => 1
  | .Guest => 0

@[step]
theorem org.rank_spec (r : org.Role) : org.rank r ⦃ x => x.val = rankN r ⦄ := by
  unfold org.rank; cases r <;> simp [rankN]

/-- `may_assign`: only an owner gives or takes the owner role; nobody raises their own. -/
def mayAssignB (actor current new : org.Role) (itself : Bool) : Bool :=
  !(roleOwner new && !roleOwner actor) && !(roleOwner current && !roleOwner actor) &&
    !(itself && decide (rankN current < rankN new))

@[step]
theorem org.may_assign_spec (actor current new : org.Role) (itself : Bool) :
    org.may_assign actor current new itself ⦃ b => b = mayAssignB actor current new itself ⦄ := by
  unfold org.may_assign mayAssignB
  cases actor <;> cases current <;> cases new <;> cases itself <;>
    simp [org.is_owner, org.rank, roleOwner, rankN]

/-! ## `act` -/

/-- `a` is the actor's own entry: the first with its key. -/
def ActorAt (o : org.Org) (actor : Key) (a : ℕ) : Prop :=
  ∃ h : a < o.members.val.length, o.members.val[a].key = actor ∧
    ∀ j (hj : j < a), (o.members.val[j]'(by omega)).key ≠ actor

/-- What an accepted request does, per request; `ar` is the actor's role. -/
def OkClause (o : org.Org) (actor : Key) (ar : org.Role) (op : org.Op) (now : U64)
    (o' : org.Org) : Prop :=
  match op with
  | .Write => o' = o
  | .Delete => o' = o
  | .Add k r => (∀ m ∈ o.members.val, m.key ≠ k) ∧ (r = .Owner → ar = .Owner) ∧
      o'.members.val = o.members.val ++ [(⟨k, r, now⟩ : org.Member)] ∧ o'.epoch = o.epoch ∧
      o'.settings = o.settings
  | .SetRole k r => ∃ t, FirstMember o.members.val k (some t) ∧
      ∃ ht : t.val < o.members.val.length,
        mayAssignB ar o.members.val[t.val].role r (decide (k = actor)) = true ∧
        (r ≠ .Owner → ¬ (roleOwner o.members.val[t.val].role = true ∧
          ownerCount o.members.val ≤ 1)) ∧
        ((o'.members.val = o.members.val ∧ rankN o.members.val[t.val].role = rankN r) ∨
          (o'.members.val = o.members.val.set t.val ⟨o.members.val[t.val].key, r, now⟩)) ∧
        o'.epoch = o.epoch ∧ o'.settings = o.settings
  | .Remove k => ∃ t, FirstMember o.members.val k (some t) ∧
      ∃ ht : t.val < o.members.val.length,
        (o.members.val[t.val].role = .Owner → ar = .Owner) ∧
        ¬ (roleOwner o.members.val[t.val].role = true ∧ ownerCount o.members.val ≤ 1) ∧
        o'.members.val = o.members.val.filter (keep k) ∧
        o'.epoch.val = o.epoch.val + 1 ∧ o'.settings = o.settings
  | .Leave => (∀ a (h : ActorAt o actor a), ¬ (roleOwner (o.members.val[a]'h.1).role = true ∧
        ownerCount o.members.val ≤ 1)) ∧
      o'.members.val = o.members.val.filter (keep actor) ∧
      o'.epoch.val = o.epoch.val + 1 ∧ o'.settings = o.settings
  | .Configure st => o'.members = o.members ∧ o'.epoch = o.epoch ∧ o'.settings = st

/-- What `act` did. -/
def ActPost (o : org.Org) (actor : Key) (op : org.Op) (now : U64)
    (p : core.result.Result Unit org.Refused × org.Org) : Prop :=
  -- a refused request changes nothing
  (p.1 ≠ .Ok () → p.2 = o) ∧
  -- only members act
  ((∀ m ∈ o.members.val, m.key ≠ actor) → p.1 = .Err .NotMember) ∧
  -- and only as their role allows
  (∀ a (h : ActorAt o actor a), mayB (o.members.val[a]'h.1).role op o.settings = false →
    p.1 = .Err .NotAllowed) ∧
  -- what an accepted request does
  (p.1 = .Ok () → ∃ a, ∃ h : ActorAt o actor a,
    OkClause o actor (o.members.val[a]'h.1).role op now p.2) ∧
  -- the epoch counter runs out only at `u64::MAX`
  (p.1 = .Err .Exhausted → U64.max ≤ o.epoch.val)

theorem first_unique {l : List org.Member} {k : Key} {a b : ℕ} (ha : a < l.length)
    (hb : b < l.length) (hka : l[a].key = k) (hkb : l[b].key = k)
    (hfa : ∀ j (hj : j < a), (l[j]'(by omega)).key ≠ k)
    (hfb : ∀ j (hj : j < b), (l[j]'(by omega)).key ≠ k) : a = b := by
  rcases Nat.lt_trichotomy a b with h | h | h
  · exact absurd hka (hfb a h)
  · exact h
  · exact absurd hkb (hfa b h)

theorem actorAt_unique {o : org.Org} {actor : Key} {a b : ℕ} (ha : ActorAt o actor a)
    (hb : ActorAt o actor b) : a = b :=
  first_unique ha.1 hb.1 ha.2.1 hb.2.1 ha.2.2 hb.2.2

theorem exhausted_post {o : org.Org} {actor : Key} {op : org.Op} {now : U64}
    {a : ℕ} (ha : ActorAt o actor a)
    (hmay : mayB (o.members.val[a]'ha.1).role op o.settings = true)
    (he : U64.max ≤ o.epoch.val) : ActPost o actor op now (.Err .Exhausted, o) := by
  refine ⟨fun _ => rfl, fun h => absurd ha.2.1 (h _ (List.getElem_mem ha.1)), fun b hb hf => ?_,
    by simp, fun _ => he⟩
  have := actorAt_unique ha hb; subst this; rw [hmay] at hf; cases hf

theorem refuse_post {o : org.Org} {actor : Key} {op : org.Op} {now : U64} (e : org.Refused)
    {a : ℕ} (ha : ActorAt o actor a)
    (hmay : mayB (o.members.val[a]'ha.1).role op o.settings = true)
    (he : e ≠ .Exhausted) : ActPost o actor op now (.Err e, o) := by
  refine ⟨fun _ => rfl, fun h => absurd ha.2.1 (h _ (List.getElem_mem ha.1)), fun b hb hf => ?_,
    by simp, ?_⟩
  · have := actorAt_unique ha hb; subst this; rw [hmay] at hf; cases hf
  · simp only [core.result.Result.Err.injEq]; exact fun h => absurd h he

theorem ok_post {o o' : org.Org} {actor : Key} {op : org.Op} {now : U64}
    {a : ℕ} (ha : ActorAt o actor a)
    (hmay : mayB (o.members.val[a]'ha.1).role op o.settings = true)
    (hc : OkClause o actor (o.members.val[a]'ha.1).role op now o') :
    ActPost o actor op now (.Ok (), o') := by
  refine ⟨fun h => absurd rfl h, fun h => absurd ha.2.1 (h _ (List.getElem_mem ha.1)),
    fun b hb hf => ?_, fun _ => ⟨a, ha, hc⟩, by simp⟩
  have := actorAt_unique ha hb; subst this; rw [hmay] at hf; cases hf

/-- `act` never panics, and does what `ActPost` says. -/
@[step]
theorem org.act_spec (o : org.Org) (actor : Key) (op : org.Op) (now : U64)
    (hlen : o.members.length < Usize.max) :
    org.act o actor op now ⦃ p => ActPost o actor op now p ⦄ := by
  unfold org.act
  step as ⟨ r, hr ⟩
  simp only [Vec.deref_val] at hr
  split
  · rw [WP.spec_ok]
    have hn : ∀ m ∈ o.members.val, m.key ≠ actor := hr
    refine ⟨fun _ => rfl, fun _ => rfl, fun a h _ => absurd h.2.1 (hn _ (List.getElem_mem h.1)),
      by simp, by simp⟩
  · rename_i a
    obtain ⟨ha, hka, hfa⟩ := hr
    have hact : ActorAt o actor a.val := ⟨ha, hka, hfa⟩
    step as ⟨ m, hm ⟩
    step as ⟨ b, hb ⟩
    have hmr : (o.members.val[a.val]'ha).role = m.role := by rw [hm]
    split
    · rename_i hbt
      have hmay : mayB (o.members.val[a.val]'hact.1).role op o.settings = true := by
        rw [hmr, ← hb]; exact hbt
      split
      · rw [WP.spec_ok]; exact ok_post hact hmay rfl
      · rename_i k r
        step as ⟨ r2, hr2 ⟩
        simp only [Vec.deref_val] at hr2
        split
        · simp only [Aeneas.Std.bind_ok, ↓reduceIte]
          step as ⟨ b2, hb2 ⟩
          split
          · step as ⟨ b3, hb3 ⟩
            split
            · step as ⟨ v, hv ⟩
              refine ok_post hact hmay ⟨hr2, fun _ => ?_, hv, rfl, rfl⟩
              have h3 : roleOwner m.role = true := hb3 ▸ ‹b3 = true›
              rw [hmr]; revert h3; cases m.role <;> simp [roleOwner]
            · rw [WP.spec_ok]; exact refuse_post _ hact hmay (by simp)
          · step as ⟨ v, hv ⟩
            refine ok_post hact hmay ⟨hr2, fun hro => ?_, hv, rfl, rfl⟩
            subst hro; simp_all [roleOwner]
        · simp only [Aeneas.Std.bind_ok, Bool.false_eq_true, ↓reduceIte]
          rw [WP.spec_ok]; exact refuse_post _ hact hmay (by simp)
      · rename_i k r
        step as ⟨ r2, hr2 ⟩
        simp only [Vec.deref_val] at hr2
        split
        · rw [WP.spec_ok]; exact refuse_post _ hact hmay (by simp)
        · rename_i t
          have hfm := hr2
          obtain ⟨ht, hkt, -⟩ := hr2
          step as ⟨ m1, hm1 ⟩
          step as ⟨ b1, hb1 ⟩
          step as ⟨ b2, hb2 ⟩
          have hassign : mayAssignB (o.members.val[a.val]'hact.1).role o.members.val[t.val].role r
              (decide (k = actor)) = b2 := by
            rw [hb2, hmr, hm1]; congr 1; cases b1 <;> simp_all
          have hsame : (o.members.val.set t.val ⟨o.members.val[t.val].key, r, now⟩) =
              (o.members.set t ⟨m1.key, r, now⟩).val := by
            rw [alloc.vec.Vec.set_val_eq, hm1]
          split
          · step as ⟨ b3, hb3 ⟩
            split
            · have hlo : r ≠ .Owner → ¬ (roleOwner o.members.val[t.val].role = true ∧
                  ownerCount o.members.val ≤ 1) := by
                intro hro; exfalso; apply hro
                have : roleOwner r = true := hb3 ▸ ‹b3 = true›
                revert this; cases r <;> simp [roleOwner]
              step as ⟨ i, hi ⟩
              step as ⟨ i1, hi1 ⟩
              split
              · rename_i hne
                step as ⟨ m2, back, hm2, hback ⟩
                subst hback
                step as ⟨ m3, back1, hm3, hback1 ⟩
                subst hback1
                refine ok_post hact hmay ⟨t, hfm, ht, by rw [hassign]; assumption, hlo, Or.inr ?_,
                  rfl, rfl⟩
                simp [alloc.vec.Vec.set_val_eq, hm3, hm2]
              · rename_i heq
                rw [WP.spec_ok]
                have e1 : rankN m1.role = rankN r := by rw [← hi, ← hi1]; simpa using heq
                rw [hm1] at e1
                exact ok_post hact hmay ⟨t, hfm, ht, by rw [hassign]; assumption, hlo,
                  Or.inl ⟨rfl, e1⟩, rfl, rfl⟩
            · step as ⟨ b4, hb4 ⟩
              simp only [Vec.deref_val] at hb4
              split
              · rw [WP.spec_ok]; exact refuse_post _ hact hmay (by simp)
              · have hlo : r ≠ .Owner → ¬ (roleOwner o.members.val[t.val].role = true ∧
                    ownerCount o.members.val ≤ 1) := by
                  intro _ h; exact ‹¬ b4 = true› (hb4.2 ⟨by simpa using ht, by simpa using h⟩)
                step as ⟨ i, hi ⟩
                step as ⟨ i1, hi1 ⟩
                split
                · rename_i hne
                  step as ⟨ m2, back, hm2, hback ⟩
                  subst hback
                  step as ⟨ m3, back1, hm3, hback1 ⟩
                  subst hback1
                  refine ok_post hact hmay ⟨t, hfm, ht, by rw [hassign]; assumption, hlo,
                    Or.inr ?_, rfl, rfl⟩
                  simp [alloc.vec.Vec.set_val_eq, hm3, hm2]
                · rename_i heq
                  rw [WP.spec_ok]
                  have e1 : rankN m1.role = rankN r := by rw [← hi, ← hi1]; simpa using heq
                  rw [hm1] at e1
                  exact ok_post hact hmay ⟨t, hfm, ht, by rw [hassign]; assumption, hlo,
                    Or.inl ⟨rfl, e1⟩, rfl, rfl⟩
          · rw [WP.spec_ok]; exact refuse_post _ hact hmay (by simp)
      · rename_i k
        step as ⟨ r2, hr2 ⟩
        simp only [Vec.deref_val] at hr2
        split
        · rw [WP.spec_ok]; exact refuse_post _ hact hmay (by simp)
        · rename_i t
          have hfm := hr2
          obtain ⟨ht, hkt, -⟩ := hr2
          step as ⟨ m1, hm1 ⟩
          step as ⟨ b1, hb1 ⟩
          have finish : ∀ (cond : (o.members.val[t.val]'ht).role = .Owner →
              (o.members.val[a.val]'hact.1).role = .Owner),
              (do let s2 := alloc.vec.Vec.deref o.members
                  let b3 ← org.last_owner s2 t
                  if b3 = true then ok (core.result.Result.Err org.Refused.LastOwner, o)
                  else org.drop_member o k) ⦃ p => ActPost o actor (.Remove k) now p ⦄ := by
            intro cond
            step as ⟨ b3, hb3 ⟩
            simp only [Vec.deref_val] at hb3
            split
            · rw [WP.spec_ok]; exact refuse_post _ hact hmay (by simp)
            · step with org.drop_member_spec as ⟨ q, hq1, hq2 ⟩
              rcases Nat.lt_or_ge o.epoch.val U64.max with he | he
              · obtain ⟨hok, h1, h2, h3'⟩ := hq1 he
                obtain ⟨q1, q2⟩ := q
                simp only at hok h1 h2 h3'; subst hok
                exact ok_post hact hmay ⟨t, hfm, ht, cond,
                  fun h => ‹¬ b3 = true› (hb3.2 ⟨by simpa using ht, by simpa using h⟩), h1, h2, h3'⟩
              · rw [hq2 he]; exact exhausted_post hact hmay he
          split
          · step as ⟨ b2, hb2 ⟩
            split
            · exact finish (fun _ => by
                rw [hmr]; cases hmo : m.role <;> simp_all [roleOwner])
            · rw [WP.spec_ok]; exact refuse_post _ hact hmay (by simp)
          · exact finish (fun h => by
              rw [← hm1] at h; simp [h, roleOwner] at hb1; exact absurd hb1 ‹_›)
      · step as ⟨ b2, hb2 ⟩
        simp only [Vec.deref_val] at hb2
        split
        · rw [WP.spec_ok]; exact refuse_post _ hact hmay (by simp)
        · step with org.drop_member_spec as ⟨ q, hq1, hq2 ⟩
          rcases Nat.lt_or_ge o.epoch.val U64.max with he | he
          · obtain ⟨hok, h1, h2, h3'⟩ := hq1 he
            obtain ⟨q1, q2⟩ := q
            simp only at hok h1 h2 h3'; subst hok
            exact ok_post hact hmay ⟨fun b hb h => by
              have := actorAt_unique hact hb; subst this
              exact ‹¬ b2 = true› (hb2.2 ⟨by simpa using hact.1, by simpa using h⟩), h1, h2, h3'⟩
          · rw [hq2 he]; exact exhausted_post hact hmay he
      · rename_i st
        rw [WP.spec_ok]; exact ok_post hact hmay ⟨rfl, rfl, rfl⟩
      · rw [WP.spec_ok]; exact ok_post hact hmay rfl
    · rename_i hbf
      rw [WP.spec_ok]
      refine ⟨fun _ => rfl, fun h => absurd hka (h _ (List.getElem_mem ha)), fun _ _ _ => rfl,
        by simp, by simp⟩

theorem actorAt_of_mem {o : org.Org} {actor : Key} (h : ∃ m ∈ o.members.val, m.key = actor) :
    ∃ a, ActorAt o actor a := by
  classical
  obtain ⟨m, hmem, hk⟩ := h
  obtain ⟨a, ha, rfl⟩ := List.getElem_of_mem hmem
  let n := Nat.find (p := fun i => ∃ h : i < o.members.val.length, o.members.val[i].key = actor)
    ⟨a, ha, hk⟩
  obtain ⟨hn, hkn⟩ := Nat.find_spec (p := fun i => ∃ h : i < o.members.val.length,
    o.members.val[i].key = actor) ⟨a, ha, hk⟩
  refine ⟨_, hn, hkn, fun j hj hkj => ?_⟩
  exact Nat.find_min (p := fun i => ∃ h : i < o.members.val.length,
    o.members.val[i].key = actor) ⟨a, ha, hk⟩ hj ⟨by omega, hkj⟩

/-- Item 8: a request from a guest, other than leaving, is refused and changes nothing
(as from anyone who is not a member). -/
theorem org.act_guest (o : org.Org) (actor : Key) (op : org.Op) (now : U64)
    (hlen : o.members.length < Usize.max)
    (hg : ∀ m ∈ o.members.val, m.key = actor → m.role = .Guest) (hop : op ≠ .Leave) :
    org.act o actor op now ⦃ p => p.1 ≠ .Ok () ∧ p.2 = o ⦄ := by
  apply WP.spec_mono (org.act_spec o actor op now hlen)
  rintro ⟨r, o'⟩ ⟨h1, h2, h3, -, -⟩
  by_cases hm : ∀ m ∈ o.members.val, m.key ≠ actor
  · have := h2 hm; simp only at this; subst this
    exact ⟨by simp, h1 (by simp)⟩
  · simp only [not_forall, not_not] at hm
    obtain ⟨b, hb⟩ := actorAt_of_mem (by obtain ⟨m, h, k⟩ := hm; exact ⟨m, h, k⟩)
    have hrole := hg _ (List.getElem_mem hb.1) hb.2.1
    have hmay : mayB (o.members.val[b]'hb.1).role op o.settings = false := by
      rw [hrole]
      cases h : mayB .Guest op o.settings
      · rfl
      · exact absurd (mayB_guest op o.settings h) hop
    have := h3 b hb hmay; simp only at this; subst this
    exact ⟨by simp, h1 (by simp)⟩

/-- Only an owner makes an owner, and only an owner demotes or removes one: a request from a
member whose entries are not owners leaves exactly the same owner entries. Assumes each key is
listed once (`act` never adds a listed key). -/
theorem org.act_owners_by_owners (o : org.Org) (actor : Key) (op : org.Op) (now : U64)
    (hlen : o.members.length < Usize.max) (hnd : (o.members.val.map (·.key)).Nodup)
    (hno : ∀ m ∈ o.members.val, m.key = actor → m.role ≠ .Owner) :
    org.act o actor op now ⦃ p => (∀ m ∈ p.2.members.val, m.role = .Owner → m ∈ o.members.val) ∧
      (∀ m ∈ o.members.val, m.role = .Owner → m ∈ p.2.members.val) ⦄ := by
  apply WP.spec_mono (org.act_spec o actor op now hlen)
  rintro ⟨r, o'⟩ ⟨h1, -, -, h4, -⟩
  dsimp only at h1 h4 ⊢
  by_cases hok : r = .Ok ()
  · obtain ⟨a, ha, hc⟩ := h4 hok
    have har : (o.members.val[a]'ha.1).role ≠ .Owner :=
      hno _ (List.getElem_mem ha.1) ha.2.1
    unfold OkClause at hc
    split at hc
    · rw [hc]; exact ⟨fun m h _ => h, fun m h _ => h⟩
    · rw [hc]; exact ⟨fun m h _ => h, fun m h _ => h⟩
    · obtain ⟨-, hown, hv, -, -⟩ := hc
      rw [hv]
      refine ⟨fun m hm hmo => ?_, fun m hm _ => List.mem_append_left _ hm⟩
      simp only [List.mem_append, List.mem_singleton] at hm
      rcases hm with hm | rfl
      · exact hm
      · exact absurd (hown hmo) har
    · obtain ⟨t, -, ht, hassign, -, hv, -, -⟩ := hc
      have hnew : ∀ r' (it : Bool), mayAssignB (o.members.val[a]'ha.1).role
          o.members.val[t.val].role r' it = true → r' ≠ .Owner ∧ o.members.val[t.val].role ≠ .Owner := by
        intro r' it h
        unfold mayAssignB at h
        constructor <;> intro heq <;> subst_vars <;>
          cases hrr : (o.members.val[a]'ha.1).role <;> simp_all [roleOwner]
      obtain ⟨hr1, hr2⟩ := hnew _ _ hassign
      rcases hv with ⟨hv, -⟩ | hv
      · rw [hv]; exact ⟨fun m h _ => h, fun m h _ => h⟩
      · rw [hv]
        refine ⟨fun m hm hmo => ?_, fun m hm hmo => ?_⟩
        · obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hm
          simp only [List.getElem_set] at hmo ⊢
          split at hmo
          · exact absurd hmo hr1
          · rename_i hne
            simp only [List.length_set] at hj
            rw [if_neg hne]; exact List.getElem_mem hj
        · obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hm
          have hjt : j ≠ t.val := by rintro rfl; exact hr2 hmo
          exact List.mem_iff_getElem.2 ⟨j, by simpa using hj, by simp [List.getElem_set, Ne.symm hjt]⟩
    · obtain ⟨t, hfm, ht, hown, -, hv, -, -⟩ := hc
      rw [hv]
      refine ⟨fun m hm _ => List.mem_of_mem_filter hm, fun m hm hmo => ?_⟩
      refine List.mem_filter.2 ⟨hm, ?_⟩
      simp only [keep, Bool.not_eq_true', decide_eq_false_iff_not]
      intro hmk
      dsimp only [FirstMember] at hfm
      obtain ⟨_, hkt, -⟩ := hfm
      have : m = o.members.val[t.val] := by
        obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hm
        have := List.inj_on_of_nodup_map hnd (List.getElem_mem hj) (List.getElem_mem ht)
          (by simp [hmk, hkt])
        rw [this]
      subst this
      exact absurd (hown hmo) har
    · obtain ⟨-, hv, -, -⟩ := hc
      rw [hv]
      refine ⟨fun m hm _ => List.mem_of_mem_filter hm, fun m hm hmo => ?_⟩
      refine List.mem_filter.2 ⟨hm, ?_⟩
      simp only [keep, Bool.not_eq_true', decide_eq_false_iff_not]
      exact fun hmk => hno m hm hmk hmo
    · obtain ⟨hv, -, -⟩ := hc
      rw [hv]; exact ⟨fun m h _ => h, fun m h _ => h⟩
  · rw [h1 hok]; exact ⟨fun m h _ => h, fun m h _ => h⟩

/-- Demoting to guest: from then on the key's entries are a guest's (its writes are refused,
`org.accepts_write_spec`), and the read-key epoch does not move. -/
theorem org.act_demote (o : org.Org) (actor k : Key) (now : U64)
    (hlen : o.members.length < Usize.max) (hnd : (o.members.val.map (·.key)).Nodup) :
    org.act o actor (.SetRole k .Guest) now ⦃ p => p.1 = .Ok () →
      (∀ m ∈ p.2.members.val, m.key = k → m.role = .Guest) ∧ p.2.epoch = o.epoch ⦄ := by
  apply WP.spec_mono (org.act_spec o actor _ now hlen)
  rintro ⟨r, o'⟩ ⟨-, -, -, h4, -⟩ hok
  obtain ⟨a, ha, t, hfm, ht, -, -, hv, hep, -⟩ := h4 hok
  dsimp only [FirstMember] at hfm
  obtain ⟨_, hkt, -⟩ := hfm
  dsimp only at hv hep ⊢
  refine ⟨fun m hm hmk => ?_, hep⟩
  have key_t : ∀ j (hj : j < o.members.val.length), o.members.val[j].key = k → j = t.val := by
    intro j hj hk
    have hj' : j < (o.members.val.map (·.key)).length := by simpa using hj
    have ht' : t.val < (o.members.val.map (·.key)).length := by simpa using ht
    exact (List.Nodup.getElem_inj_iff hnd (i := j) (j := t.val) (hi := hj') (hj := ht')).1
      (by simp [hk, hkt])
  rcases hv with ⟨hv, h⟩ | hv
  · rw [hv] at hm
    obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hm
    have := key_t j hj hmk; subst this
    revert h; cases (o.members.val[t.val]'ht).role <;> simp [rankN]
  · rw [hv] at hm
    obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hm
    simp only [List.length_set] at hj
    by_cases hjt : j = t.val
    · subst hjt; simp
    · have : (o.members.val.set t.val ⟨o.members.val[t.val].key, .Guest, now⟩)[j]'(by simpa using hj)
          = o.members.val[j] := by simp [Ne.symm hjt]
      rw [this] at hmk
      exact absurd (key_t j hj hmk) hjt

theorem key_inj {l : List org.Member} (hnd : (l.map (·.key)).Nodup) {m m' : org.Member}
    (hm : m ∈ l) (hm' : m' ∈ l) (hk : m.key = m'.key) : m = m' :=
  List.inj_on_of_nodup_map hnd hm hm' hk

theorem mem_set_cases {l : List org.Member} {t : ℕ} {x m : org.Member} (hm : m ∈ l.set t x) :
    m = x ∨ ∃ j, ∃ hj : j < l.length, j ≠ t ∧ m = l[j] := by
  obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hm
  simp only [List.length_set] at hj
  by_cases hjt : j = t
  · subst hjt; left; simp
  · right; exact ⟨j, hj, hjt, by simp [Ne.symm hjt]⟩

theorem mem_set_of_ne {l : List org.Member} {t j : ℕ} (x : org.Member) (hj : j < l.length)
    (hjt : j ≠ t) : l[j] ∈ l.set t x :=
  List.mem_iff_getElem.2 ⟨j, by simpa using hj, by simp [Ne.symm hjt]⟩

/-- The last owner stays an owner: no request removes, demotes or makes leave the only owner
(ownership passes otherwise only by `succeed`). Assumes each key is listed once. -/
theorem org.act_last_owner_stays (o : org.Org) (actor : Key) (op : org.Op) (now : U64)
    (hlen : o.members.length < Usize.max) (hnd : (o.members.val.map (·.key)).Nodup)
    (x : ℕ) (hx : x < o.members.val.length) (hown : o.members.val[x].role = .Owner)
    (hcount : ownerCount o.members.val ≤ 1) :
    org.act o actor op now ⦃ p => ∃ m ∈ p.2.members.val, m.key = o.members.val[x].key ∧
      m.role = .Owner ⦄ := by
  apply WP.spec_mono (org.act_spec o actor op now hlen)
  rintro ⟨r, o'⟩ ⟨h1, -, -, h4, -⟩
  dsimp only at h1 h4 ⊢
  have last : roleOwner o.members.val[x].role = true ∧ ownerCount o.members.val ≤ 1 :=
    ⟨by simp [hown, roleOwner], hcount⟩
  have stay : (∀ m ∈ o.members.val, m ∈ o'.members.val) → ∃ m ∈ o'.members.val,
      m.key = o.members.val[x].key ∧ m.role = .Owner :=
    fun h => ⟨_, h _ (List.getElem_mem hx), rfl, hown⟩
  by_cases hok : r = .Ok ()
  · obtain ⟨a, ha, hc⟩ := h4 hok
    unfold OkClause at hc
    split at hc
    · exact stay fun m h => by rw [hc]; exact h
    · exact stay fun m h => by rw [hc]; exact h
    · obtain ⟨-, -, hv, -, -⟩ := hc
      exact stay fun m h => by rw [hv]; exact List.mem_append_left _ h
    · rename_i k r'
      obtain ⟨t, hfm, ht, -, hlo, hv, -, -⟩ := hc
      rcases hv with ⟨hv, -⟩ | hv
      · exact stay fun m h => by rw [hv]; exact h
      · rw [hv]
        by_cases hxt : x = t.val
        · subst hxt
          have hro : r' = .Owner := by
            by_contra hne; exact hlo hne last
          subst hro
          exact ⟨⟨o.members.val[t.val].key, .Owner, now⟩,
            List.mem_iff_getElem.2 ⟨t.val, by simpa using ht, by simp⟩, rfl, rfl⟩
        · exact ⟨_, mem_set_of_ne _ hx hxt, rfl, hown⟩
    · rename_i k
      obtain ⟨t, hfm, ht, -, hlo, hv, -, -⟩ := hc
      dsimp only [FirstMember] at hfm
      obtain ⟨_, hkt, -⟩ := hfm
      rw [hv]
      refine ⟨_, List.mem_filter.2 ⟨List.getElem_mem hx, ?_⟩, rfl, hown⟩
      simp only [keep, Bool.not_eq_true', decide_eq_false_iff_not]
      intro hxk
      have := key_inj hnd (List.getElem_mem hx) (List.getElem_mem ht) (by rw [hxk, hkt])
      exact hlo (by rw [← this]; exact last)
    · obtain ⟨hlo, hv, -, -⟩ := hc
      rw [hv]
      refine ⟨_, List.mem_filter.2 ⟨List.getElem_mem hx, ?_⟩, rfl, hown⟩
      simp only [keep, Bool.not_eq_true', decide_eq_false_iff_not]
      intro hxa
      have hndl : o.members.val.Nodup := List.Nodup.of_map _ hnd
      have hact : ActorAt o actor x := ⟨hx, hxa, fun j hj hjk => by
        have heq : o.members.val[j] = o.members.val[x] :=
          key_inj hnd (List.getElem_mem _) (List.getElem_mem hx) (by rw [hjk, hxa])
        have := (List.Nodup.getElem_inj_iff hndl).1 heq
        omega⟩
      exact hlo x hact last
    · obtain ⟨hv, -, -⟩ := hc
      exact stay fun m h => by rw [hv]; exact h
  · rw [h1 hok]; exact ⟨_, List.getElem_mem hx, rfl, hown⟩

/-- Nobody raises their own rank: after any request, the actor's entry ranks no higher than
before. Assumes each key is listed once. -/
theorem org.act_no_self_raise (o : org.Org) (actor : Key) (op : org.Op) (now : U64)
    (hlen : o.members.length < Usize.max) (hnd : (o.members.val.map (·.key)).Nodup) :
    org.act o actor op now ⦃ p => ∀ m' ∈ p.2.members.val, m'.key = actor →
      ∀ m ∈ o.members.val, m.key = actor → rankN m'.role ≤ rankN m.role ⦄ := by
  apply WP.spec_mono (org.act_spec o actor op now hlen)
  rintro ⟨r, o'⟩ ⟨h1, -, -, h4, -⟩
  dsimp only at h1 h4 ⊢
  have old : ∀ m' ∈ o.members.val, m'.key = actor → ∀ m ∈ o.members.val, m.key = actor →
      rankN m'.role ≤ rankN m.role := fun m' hm' hk m hm hk2 => by
    rw [key_inj hnd hm' hm (hk.trans hk2.symm)]
  have sub : (∀ m ∈ o'.members.val, m ∈ o.members.val) → ∀ m' ∈ o'.members.val, m'.key = actor →
      ∀ m ∈ o.members.val, m.key = actor → rankN m'.role ≤ rankN m.role :=
    fun h m' hm' => old m' (h m' hm')
  by_cases hok : r = .Ok ()
  · obtain ⟨a, ha, hc⟩ := h4 hok
    unfold OkClause at hc
    split at hc
    · rw [hc]; exact old
    · rw [hc]; exact old
    · obtain ⟨hno, -, hv, -, -⟩ := hc
      rw [hv]
      intro m' hm' hk m hm hk2
      simp only [List.mem_append, List.mem_singleton] at hm'
      rcases hm' with hm' | rfl
      · exact old m' hm' hk m hm hk2
      · exact absurd hk (hno _ (List.getElem_mem ha.1) |> fun h => by
          intro hk'; apply h; rw [ha.2.1, ← hk'])
    · rename_i k r'
      obtain ⟨t, hfm, ht, hassign, -, hv, -, -⟩ := hc
      dsimp only [FirstMember] at hfm
      obtain ⟨_, hkt, -⟩ := hfm
      rcases hv with ⟨hv, -⟩ | hv
      · rw [hv]; exact old
      · rw [hv]
        intro m' hm' hk m hm hk2
        rcases mem_set_cases hm' with rfl | ⟨j, hj, hjt, rfl⟩
        · simp only at hk
          have hka : k = actor := hkt ▸ hk
          have hmt : m = o.members.val[t.val] :=
            key_inj hnd hm (List.getElem_mem ht) (by rw [hk2, ← hka, hkt])
          subst hmt
          unfold mayAssignB at hassign
          simp only [hka, decide_true, Bool.true_and, Bool.and_eq_true, Bool.not_eq_true',
            decide_eq_false_iff_not, not_lt] at hassign
          simp only
          exact hassign.2
        · exact old _ (List.getElem_mem hj) hk m hm hk2
    · obtain ⟨t, -, ht, -, -, hv, -, -⟩ := hc
      exact sub fun m h => by rw [hv] at h; exact List.mem_of_mem_filter h
    · obtain ⟨-, hv, -, -⟩ := hc
      exact sub fun m h => by rw [hv] at h; exact List.mem_of_mem_filter h
    · obtain ⟨hv, -, -⟩ := hc
      rw [hv]; exact old
  · rw [h1 hok]; exact old

/-- A write is accepted exactly when the signer's own entry is on the writers list (a role
that writes). -/
@[step]
theorem org.accepts_write_spec (o : org.Org) (k : Key) :
    org.accepts_write o k ⦃ b => b = true ↔ ∃ a, ∃ h : ActorAt o k a,
      roleWrites (o.members.val[a]'h.1).role = true ⦄ := by
  unfold org.accepts_write
  step as ⟨ r, hr ⟩
  simp only [Vec.deref_val] at hr
  split
  · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_exists]
    intro a h _
    exact hr _ (List.getElem_mem h.1) h.2.1
  · rename_i i
    obtain ⟨hi, hki, hfi⟩ := hr
    step as ⟨ m, hm ⟩
    step as ⟨ b, hb ⟩
    rw [hb, hm]
    constructor
    · intro h; exact ⟨i.val, ⟨hi, hki, hfi⟩, h⟩
    · rintro ⟨a, ha, hw⟩
      have := actorAt_unique ha ⟨hi, hki, hfi⟩; subst this
      exact hw

end AccountsCore
