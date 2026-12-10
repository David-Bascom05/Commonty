import AccountsProofs.LogMain
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace AccountsCore

/-! The derived `Clone` and `PartialEq` of the log's types: clone is the identity, `==` is
equality. (`Debug` is formatting only and has no model in Aeneas.) -/

theorem eq_ok_of_spec {α : Type} {f : Result α} {x : α} (h : f ⦃ r => r = x ⦄) : f = ok x := by
  cases f with
  | ret r => have := (WP.spec_ok r).1 h; rw [this]
  | vis e k => exact absurd h (by simp [WP.spec_vis])
  | div => exact absurd h (by simp [WP.spec_div])

theorem key_clone (k : Key) : core.array.CloneArray.clone core.clone.CloneU8 k = ok k := by
  have := core.array.CloneArray.clone_spec core.clone.CloneU8 k (fun x _ => rfl)
  exact eq_ok_of_spec (WP.spec_mono this fun a h => h.symm)

theorem name_clone (n : username.Name) : username.Name.Insts.CoreCloneClone.clone n = ok n :=
  eq_ok_of_spec (username.Name.Insts.CoreCloneClone.clone_spec n)

theorem log.Account.Insts.CoreCloneClone.clone_spec (a : log.Account) :
    log.Account.Insts.CoreCloneClone.clone a ⦃ r => r = a ⦄ := by
  unfold log.Account.Insts.CoreCloneClone.clone
  have hc : alloc.vec.CloneVec.clone username.Name.Insts.CoreCloneClone a.old ⦃ w => w = a.old ⦄ := by
    unfold alloc.vec.CloneVec.clone
    apply WP.spec_bind (Slice.clone_spec (fun x _ => name_clone x))
    intro s hs; simp [← hs]
  simp only [key_clone, log.Kind.Insts.CoreCloneClone.clone, name_clone, bind_ok, lift]
  step with hc as ⟨ v, hv ⟩
  simp [hv, core.clone.impls.CloneU64.clone]

theorem account_clone (a : log.Account) : log.Account.Insts.CoreCloneClone.clone a = ok a :=
  eq_ok_of_spec (log.Account.Insts.CoreCloneClone.clone_spec a)

theorem log.Counter.Insts.CoreCloneClone.clone_spec (c : log.Counter) :
    log.Counter.Insts.CoreCloneClone.clone c ⦃ r => r = c ⦄ := by
  unfold log.Counter.Insts.CoreCloneClone.clone; simp

theorem log.Request.Insts.CoreCloneClone.clone_spec (c : log.Request) :
    log.Request.Insts.CoreCloneClone.clone c ⦃ r => r = c ⦄ := by
  unfold log.Request.Insts.CoreCloneClone.clone; simp

theorem log.Refused.Insts.CoreCloneClone.clone_spec (c : log.Refused) :
    log.Refused.Insts.CoreCloneClone.clone c ⦃ r => r = c ⦄ := by
  unfold log.Refused.Insts.CoreCloneClone.clone; simp

theorem log.Refused.Insts.CoreCmpPartialEqRefused.eq_spec (a b : log.Refused) :
    log.Refused.Insts.CoreCmpPartialEqRefused.eq a b ⦃ r => r = true ↔ a = b ⦄ := by
  unfold log.Refused.Insts.CoreCmpPartialEqRefused.eq
  cases a <;> cases b <;> simp [read_discriminant, log.Refused.read_discriminant]

theorem log.Action.Insts.CoreCloneClone.clone_spec (a : log.Action) :
    log.Action.Insts.CoreCloneClone.clone a ⦃ r => r = a ⦄ := by
  unfold log.Action.Insts.CoreCloneClone.clone
  cases a <;> simp [key_clone, name_clone]

theorem log.Entry.Insts.CoreCloneClone.clone_spec (e : log.Entry) :
    log.Entry.Insts.CoreCloneClone.clone e ⦃ r => r = e ⦄ := by
  unfold log.Entry.Insts.CoreCloneClone.clone
  have := eq_ok_of_spec (log.Action.Insts.CoreCloneClone.clone_spec e.action)
  simp [key_clone, this, lift, core.clone.impls.CloneU64.clone]

theorem log.Names.Insts.CoreCloneClone.clone_spec (s : log.Names) :
    log.Names.Insts.CoreCloneClone.clone s ⦃ r => r = s ⦄ := by
  unfold log.Names.Insts.CoreCloneClone.clone
  have vc : ∀ {T : Type} (inst : core.clone.Clone T) (v : alloc.vec.Vec T),
      (∀ x, inst.clone x = ok x) → alloc.vec.CloneVec.clone inst v = ok v := by
    intro T inst v h
    apply eq_ok_of_spec
    unfold alloc.vec.CloneVec.clone
    apply WP.spec_bind (Slice.clone_spec (fun x _ => h x))
    intro s hs; simp [← hs]
  rw [key_clone, bind_ok, vc _ _ account_clone, bind_ok, vc _ _ key_clone, bind_ok,
    vc _ _ (fun x => rfl), bind_ok, vc _ _ key_clone, bind_ok, vc _ _ key_clone, bind_ok,
    vc _ _ (fun x => rfl), bind_ok, vc _ _ (fun x => rfl), bind_ok]
  simp [lift, core.clone.impls.CloneU64.clone]

end AccountsCore
