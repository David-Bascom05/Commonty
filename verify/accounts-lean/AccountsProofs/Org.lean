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
  obtain ⟨s1, l1, r1⟩ := a
  obtain ⟨s2, l2, r2⟩ := b
  step with org.StorageMode.Insts.CoreCmpPartialEqStorageMode.eq_spec as ⟨ x, hx ⟩
  split
  · step with org.Leaving.Insts.CoreCmpPartialEqLeaving.eq_spec as ⟨ y, hy ⟩
    split
    · step with org.Removers.Insts.CoreCmpPartialEqRemovers.eq_spec as ⟨ z, hz ⟩
      simp_all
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
    org.family ⦃ s => s = ⟨.Shared, .Go, .Owners⟩ ⦄ := by
  unfold org.family; simp

theorem org.work_spec :
    org.work ⦃ s => s = ⟨.Owners, .Stay, .OwnersAndAdmins⟩ ⦄ := by
  unfold org.work; simp

theorem org.new_org_spec (k : Key) (st : org.Settings) :
    org.new_org k st ⦃ o => o.members.val = [⟨k, .Owner⟩] ∧ o.epoch.val = 0 ∧ o.settings = st ⦄ := by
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

/-- What an accepted request does, per request. -/
def OkClause (o : org.Org) (actor : Key) (op : org.Op) (o' : org.Org) : Prop :=
  match op with
  | .Write => o' = o
  | .Delete => o' = o
  | .Add k r => (∀ m ∈ o.members.val, m.key ≠ k) ∧
      o'.members.val = o.members.val ++ [(⟨k, r⟩ : org.Member)] ∧ o'.epoch = o.epoch ∧
      o'.settings = o.settings
  | .SetRole _ _ => o'.members.val.map (fun m : org.Member => m.key) =
      o.members.val.map (fun m : org.Member => m.key) ∧ o'.epoch = o.epoch ∧ o'.settings = o.settings
  | .Remove k => o'.members.val = o.members.val.filter (keep k) ∧
      o'.epoch.val = o.epoch.val + 1 ∧ o'.settings = o.settings
  | .Leave => o'.members.val = o.members.val.filter (keep actor) ∧
      o'.epoch.val = o.epoch.val + 1 ∧ o'.settings = o.settings
  | .Configure st => o'.members = o.members ∧ o'.epoch = o.epoch ∧ o'.settings = st

/-- What `act` did. -/
def ActPost (o : org.Org) (actor : Key) (op : org.Op)
    (p : core.result.Result Unit org.Refused × org.Org) : Prop :=
  -- a refused request changes nothing
  (p.1 ≠ .Ok () → p.2 = o) ∧
  -- only members act
  ((∀ m ∈ o.members.val, m.key ≠ actor) → p.1 = .Err .NotMember) ∧
  -- and only as their role allows
  (∀ a (h : a < o.members.val.length), o.members.val[a].key = actor →
    (∀ j (hj : j < a), (o.members.val[j]'(by omega)).key ≠ actor) →
    mayB o.members.val[a].role op o.settings = false → p.1 = .Err .NotAllowed) ∧
  -- what an accepted request does
  (p.1 = .Ok () → OkClause o actor op p.2) ∧
  -- the epoch counter runs out only at `u64::MAX`
  (p.1 = .Err .Exhausted → U64.max ≤ o.epoch.val)

theorem refuse_post {o : org.Org} {actor : Key} {op : org.Op} (e : org.Refused)
    (hmem : ¬ ∀ m ∈ o.members.val, m.key ≠ actor)
    (h3 : ∀ a' (h : a' < o.members.val.length), o.members.val[a'].key = actor →
      (∀ j (hj : j < a'), (o.members.val[j]'(by omega)).key ≠ actor) →
      mayB o.members.val[a'].role op o.settings = false → False)
    (he : e ≠ .Exhausted) : ActPost o actor op (.Err e, o) := by
  unfold ActPost
  refine ⟨fun _ => rfl, fun h => absurd h hmem, fun a' h hk hf hf2 => (h3 a' h hk hf hf2).elim,
    ?_, ?_⟩
  · simp
  · simp only [core.result.Result.Err.injEq]; exact fun h => absurd h he

theorem ok_post {o o' : org.Org} {actor : Key} {op : org.Op}
    (hmem : ¬ ∀ m ∈ o.members.val, m.key ≠ actor)
    (h3 : ∀ a' (h : a' < o.members.val.length), o.members.val[a'].key = actor →
      (∀ j (hj : j < a'), (o.members.val[j]'(by omega)).key ≠ actor) →
      mayB o.members.val[a'].role op o.settings = false → False)
    (hc : OkClause o actor op o') :
    ActPost o actor op (.Ok (), o') := by
  unfold ActPost
  refine ⟨fun h => absurd rfl h, fun h => absurd h hmem,
    fun a' h hk hf hf2 => (h3 a' h hk hf hf2).elim, fun _ => hc, ?_⟩
  simp

theorem first_unique {l : List org.Member} {k : Key} {a b : ℕ} (ha : a < l.length)
    (hb : b < l.length) (hka : l[a].key = k) (hkb : l[b].key = k)
    (hfa : ∀ j (hj : j < a), (l[j]'(by omega)).key ≠ k)
    (hfb : ∀ j (hj : j < b), (l[j]'(by omega)).key ≠ k) : a = b := by
  rcases Nat.lt_trichotomy a b with h | h | h
  · exact absurd hka (hfb a h)
  · exact h
  · exact absurd hkb (hfa b h)

/-- `act` never panics, and does what `ActPost` says. -/
@[step]
theorem org.act_spec (o : org.Org) (actor : Key) (op : org.Op)
    (hlen : o.members.length < Usize.max) :
    org.act o actor op ⦃ p => ActPost o actor op p ⦄ := by
  unfold org.act
  step as ⟨ r, hr ⟩
  simp only [Vec.deref_val] at hr
  split
  · rw [WP.spec_ok]
    have hn : ∀ m ∈ o.members.val, m.key ≠ actor := hr
    unfold ActPost
    refine ⟨fun _ => rfl, fun _ => rfl, fun a h hk _ _ => absurd hk (hn _ (List.getElem_mem h)), ?_,
      ?_⟩ <;> simp
  · rename_i a
    obtain ⟨ha, hka, hfa⟩ := hr
    step as ⟨ m, hm ⟩
    step as ⟨ b, hb ⟩
    have hmem : ¬ ∀ m ∈ o.members.val, m.key ≠ actor :=
      fun h => h _ (List.getElem_mem ha) hka
    have hmay : ∀ a' (h : a' < o.members.val.length), o.members.val[a'].key = actor →
        (∀ j (hj : j < a'), (o.members.val[j]'(by omega)).key ≠ actor) →
        mayB o.members.val[a'].role op o.settings = b := by
      intro a' h hk hf
      have := first_unique h ha hk hka hf hfa
      subst this; rw [hb, hm]
    split
    · rename_i hbt
      have h3 : ∀ a' (h : a' < o.members.val.length), o.members.val[a'].key = actor →
          (∀ j (hj : j < a'), (o.members.val[j]'(by omega)).key ≠ actor) →
          mayB o.members.val[a'].role op o.settings = false → False := by
        intro a' h hk hf hf2; rw [hmay a' h hk hf, hbt] at hf2; cases hf2
      have hsetrole : ∀ (t : Usize) (ht : t.val < o.members.val.length) (r : org.Role),
          ((o.members.set t { key := o.members.val[t.val].key, role := r }).val.map
            (fun m : org.Member => m.key)) = o.members.val.map (fun m : org.Member => m.key) := by
        intro t ht r
        rw [alloc.vec.Vec.set_val_eq]
        apply List.ext_getElem (by simp)
        intro n h1 h2
        simp only [List.getElem_map, List.getElem_set]
        split <;> simp_all
      split
      · rw [WP.spec_ok]; exact ok_post hmem h3 (hc := rfl)
      · rename_i k r
        step as ⟨ r2, hr2 ⟩
        simp only [Vec.deref_val] at hr2
        split
        · simp only [Aeneas.Std.bind_ok, ↓reduceIte]
          step as ⟨ v, hv ⟩
          exact ok_post hmem h3 (hc := ⟨hr2, hv, rfl, rfl⟩)
        · simp only [Aeneas.Std.bind_ok, Bool.false_eq_true, ↓reduceIte]
          rw [WP.spec_ok]; exact refuse_post _ hmem h3 (by simp)
      · rename_i k r
        step as ⟨ r2, hr2 ⟩
        simp only [Vec.deref_val] at hr2
        split
        · rw [WP.spec_ok]; exact refuse_post _ hmem h3 (by simp)
        · rename_i t
          obtain ⟨ht, -, -⟩ := hr2
          step as ⟨ b1, hb1 ⟩
          split
          · step as ⟨ m1, back, hm1, hback ⟩
            refine ok_post hmem h3 (hc := ⟨?_, rfl, rfl⟩)
            rw [hback, hm1]; exact hsetrole t ht r
          · step as ⟨ b2, hb2 ⟩
            split
            · rw [WP.spec_ok]; exact refuse_post _ hmem h3 (by simp)
            · step as ⟨ m1, back, hm1, hback ⟩
              refine ok_post hmem h3 (hc := ⟨?_, rfl, rfl⟩)
              rw [hback, hm1]; exact hsetrole t ht r
      · rename_i k
        step as ⟨ r2, hr2 ⟩
        simp only [Vec.deref_val] at hr2
        split
        · rw [WP.spec_ok]; exact refuse_post _ hmem h3 (by simp)
        · step as ⟨ b2, hb2 ⟩
          split
          · rw [WP.spec_ok]; exact refuse_post _ hmem h3 (by simp)
          · step with org.drop_member_spec as ⟨ q, hq1, hq2 ⟩
            rcases Nat.lt_or_ge o.epoch.val U64.max with he | he
            · obtain ⟨hok, h1, h2, h3'⟩ := hq1 he
              obtain ⟨q1, q2⟩ := q
              simp only at hok h1 h2 h3'; subst hok
              exact ok_post hmem h3 (hc := ⟨h1, h2, h3'⟩)
            · rw [hq2 he]
              unfold ActPost
              refine ⟨fun _ => rfl, fun h => absurd h hmem,
                fun a' h hk hf hf2 => (h3 a' h hk hf hf2).elim, ?_, fun _ => he⟩
              simp
      · step as ⟨ b2, hb2 ⟩
        split
        · rw [WP.spec_ok]; exact refuse_post _ hmem h3 (by simp)
        · step with org.drop_member_spec as ⟨ q, hq1, hq2 ⟩
          rcases Nat.lt_or_ge o.epoch.val U64.max with he | he
          · obtain ⟨hok, h1, h2, h3'⟩ := hq1 he
            obtain ⟨q1, q2⟩ := q
            simp only at hok h1 h2 h3'; subst hok
            exact ok_post hmem h3 (hc := ⟨h1, h2, h3'⟩)
          · rw [hq2 he]
            unfold ActPost
            refine ⟨fun _ => rfl, fun h => absurd h hmem,
              fun a' h hk hf hf2 => (h3 a' h hk hf hf2).elim, ?_, fun _ => he⟩
            simp
      · rename_i st
        rw [WP.spec_ok]; exact ok_post hmem h3 (hc := ⟨rfl, rfl, rfl⟩)
      · rw [WP.spec_ok]; exact ok_post hmem h3 (hc := rfl)
    · rename_i hbf
      rw [WP.spec_ok]
      unfold ActPost
      refine ⟨fun _ => rfl, fun h => absurd h hmem, fun _ _ _ _ _ => rfl, ?_, ?_⟩ <;> simp

/-- Item 8: a request from a guest, other than leaving, is refused and changes nothing
(as from anyone who is not a member). -/
theorem org.act_guest (o : org.Org) (actor : Key) (op : org.Op)
    (hlen : o.members.length < Usize.max)
    (hg : ∀ m ∈ o.members.val, m.key = actor → m.role = .Guest) (hop : op ≠ .Leave) :
    org.act o actor op ⦃ p => p.1 ≠ .Ok () ∧ p.2 = o ⦄ := by
  apply WP.spec_mono (org.act_spec o actor op hlen)
  rintro ⟨r, o'⟩ ⟨h1, h2, h3, -, -⟩
  by_cases hm : ∀ m ∈ o.members.val, m.key ≠ actor
  · have := h2 hm; simp only at this; subst this
    exact ⟨by simp, h1 (by simp)⟩
  · -- the first entry with the actor's key is a guest's
    simp only [not_forall, not_not] at hm
    obtain ⟨m, hmem, hk⟩ := hm
    obtain ⟨a, ha, rfl⟩ := List.getElem_of_mem hmem
    have : ∃ a, ∃ h : a < o.members.val.length, o.members.val[a].key = actor ∧
        ∀ j (hj : j < a), (o.members.val[j]'(by omega)).key ≠ actor := by
      classical
      let n := Nat.find (p := fun i => ∃ h : i < o.members.val.length, o.members.val[i].key = actor)
        ⟨a, ha, hk⟩
      obtain ⟨hn, hkn⟩ := Nat.find_spec (p := fun i => ∃ h : i < o.members.val.length,
        o.members.val[i].key = actor) ⟨a, ha, hk⟩
      refine ⟨_, hn, hkn, fun j hj hkj => ?_⟩
      exact Nat.find_min (p := fun i => ∃ h : i < o.members.val.length,
        o.members.val[i].key = actor) ⟨a, ha, hk⟩ hj ⟨by omega, hkj⟩
    obtain ⟨b, hb, hkb, hfb⟩ := this
    have hrole := hg _ (List.getElem_mem hb) hkb
    have hmay : mayB o.members.val[b].role op o.settings = false := by
      rw [hrole]
      cases h : mayB .Guest op o.settings
      · rfl
      · exact absurd (mayB_guest op o.settings h) hop
    have := h3 b hb hkb hfb hmay; simp only at this; subst this
    exact ⟨by simp, h1 (by simp)⟩

end AccountsCore
