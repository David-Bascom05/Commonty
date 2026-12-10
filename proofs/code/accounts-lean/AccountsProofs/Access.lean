import AccountsProofs.LogDerives
import AccountsProofs.Org
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace AccountsCore

/-! `access.rs` on the Rust: what `act` checks before it takes a grant or a join, and the
ladder's arithmetic. The rest of item 9 to 12 is proved on the model
(`proofs/model/Accounts/Access.lean`). -/

theorem ok_of_spec {α : Type} {f : Result α} {P : α → Prop} (h : f ⦃ P ⦄) :
    ∃ x, f = ok x ∧ P x := by
  cases f with
  | ret r => exact ⟨r, rfl, (WP.spec_ok r).1 h⟩
  | vis e k => exact absurd h (by simp [WP.spec_vis])
  | div => exact absurd h (by simp [WP.spec_div])

theorem bind_eq_ok_inv {α β : Type} {x : Result α} {f : α → Result β} {y : β}
    (h : (x >>= f) = ok y) : ∃ a, x = ok a ∧ f a = ok y := by
  rw [bind_tc_eq] at h
  cases x with
  | ret r => exact ⟨r, rfl, by simpa using h⟩
  | vis e k => simp at h
  | div => simp at h

/-! ## The ladder -/

def Lvl : access.Rung → ℕ
  | .Read => 1
  | .Comment => 2
  | .Write => 3
  | .Manage => 4
  | .Owner => 5

@[step]
theorem access.level_spec (r : access.Rung) : access.level r ⦃ x => x.val = Lvl r ⦄ := by
  unfold access.level; cases r <;> simp [Lvl]

theorem access.level_eq (r : access.Rung) : ∃ x, access.level r = ok x ∧ x.val = Lvl r :=
  ok_of_spec (access.level_spec r)

/-- `may_grant` allows a grant only to someone with Manage there, never above Manage and never
above the actor's own rung there. -/
theorem access.may_grant_sound {a : access.Access} {actor : Key} {w : access.Where}
    {r : access.Rung} (h : access.may_grant a actor w r = ok true) :
    ∃ mine, access.rung_level a actor w = ok mine ∧ 4 ≤ mine.val ∧ Lvl r ≤ mine.val ∧
      Lvl r ≤ 4 := by
  unfold access.may_grant at h
  obtain ⟨mine, hm, h⟩ := bind_eq_ok_inv h
  obtain ⟨i, hi, h⟩ := bind_eq_ok_inv h
  obtain ⟨_, hi', hiv⟩ := access.level_eq access.Rung.Manage
  rw [hi] at hi'; cases (Result.ok_injective hi'); simp only [Lvl] at hiv
  refine ⟨mine, hm, ?_⟩
  split at h
  · rename_i hge
    obtain ⟨i1, hi1, h⟩ := bind_eq_ok_inv h
    obtain ⟨_, hi1', hi1v⟩ := access.level_eq r
    rw [hi1] at hi1'; cases (Result.ok_injective hi1')
    split at h
    · rename_i hle
      have h' := Result.ok_injective h
      simp only [decide_eq_true_eq] at h'
      refine ⟨by scalar_tac, by rw [← hi1v]; scalar_tac, by rw [← hi1v]; scalar_tac⟩
    · simp at h
  · simp at h

/-! ## `act` goes through `change` -/

theorem access.Team.clone_ok (t : access.Team) : access.Team.Insts.CoreCloneClone.clone t = ok t := by
  unfold access.Team.Insts.CoreCloneClone.clone
  have hn : alloc.vec.CloneVec.clone core.clone.CloneU8 t.name ⦃ w => w = t.name ⦄ := by
    unfold alloc.vec.CloneVec.clone
    apply WP.spec_bind (Slice.clone_spec (fun x _ => rfl))
    intro s hs; simp [← hs]
  have hp : alloc.vec.CloneVec.clone (core.clone.CloneArray 32#usize core.clone.CloneU8) t.people
      ⦃ w => w = t.people ⦄ := by
    unfold alloc.vec.CloneVec.clone
    apply WP.spec_bind (Slice.clone_spec (fun x _ => key_clone x))
    intro s hs; simp [← hs]
  rw [eq_ok_of_spec hn, eq_ok_of_spec hp]
  simp [lift, core.clone.impls.CloneU64.clone]

theorem access.Access.clone_ok (a : access.Access) :
    access.Access.Insts.CoreCloneClone.clone a = ok a := by
  unfold access.Access.Insts.CoreCloneClone.clone
  have vec_ok : ∀ {T : Type} (c : core.clone.Clone T) (v : alloc.vec.Vec T),
      (∀ x, c.clone x = ok x) → alloc.vec.CloneVec.clone c v = ok v := by
    intro T c v hc
    apply eq_ok_of_spec
    unfold alloc.vec.CloneVec.clone
    apply WP.spec_bind (Slice.clone_spec (fun x _ => hc x))
    intro s hs; simp [← hs]
  rw [eq_ok_of_spec (org.Org.Insts.CoreCloneClone.clone_spec a.org),
    vec_ok _ a.teams access.Team.clone_ok,
    vec_ok _ a.grants (fun _ => rfl), vec_ok _ a.keys (fun _ => rfl), vec_ok _ a.made (fun _ => rfl)]
  simp [lift, core.clone.impls.CloneU64.clone, core.clone.impls.CloneBool.clone,
    access.Kind.Insts.CoreCloneClone.clone, access.Made.Insts.CoreCloneClone.clone]

/-- A change `act` takes is one `change` takes, on an open record. -/
theorem access.act_ok_change {a : access.Access} {actor : Key} {op : access.Op} {now : U64}
    {seen : Slice U64} {a' : access.Access}
    (h : access.act a actor op now seen = ok (core.result.Result.Ok (), a')) :
    a.closed = false ∧ ∃ a1, access.change a actor op now seen = ok (core.result.Result.Ok (), a1) := by
  unfold access.act at h
  split at h
  · simp at h
  · rename_i hc
    refine ⟨by simpa using hc, ?_⟩
    try dsimp only at h
    obtain ⟨_, -, h⟩ := bind_eq_ok_inv h
    obtain ⟨_, -, h⟩ := bind_eq_ok_inv h
    obtain ⟨_, -, h⟩ := bind_eq_ok_inv h
    obtain ⟨_, -, h⟩ := bind_eq_ok_inv h
    obtain ⟨_, -, h⟩ := bind_eq_ok_inv h
    try dsimp only at h
    split at h
    · simp at h
    · try dsimp only at h
      obtain ⟨_, -, h⟩ := bind_eq_ok_inv h
      obtain ⟨_, -, h⟩ := bind_eq_ok_inv h
      obtain ⟨_, -, h⟩ := bind_eq_ok_inv h
      try dsimp only at h
      obtain ⟨_, -, h⟩ := bind_eq_ok_inv h
      obtain ⟨_, -, h⟩ := bind_eq_ok_inv h
      obtain ⟨⟨r, next⟩, hch, h⟩ := bind_eq_ok_inv h
      cases r with
      | Ok u => exact ⟨next, by cases u; exact hch⟩
      | Err e =>
        simp [core.result.Result.Insts.CoreOpsTry.branch,
          core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual] at h

/-! ## What `change` checks -/

/-- `change` takes a grant only when it does not reach the actor (itself or a team it is in)
and `may_grant` allows it. -/
theorem access.change_grant {a : access.Access} {actor : Key} {g : access.Grant} {now : U64}
    {seen : Slice U64} {a' : access.Access}
    (h : access.change a actor (access.Op.Grant g) now seen = ok (core.result.Result.Ok (), a')) :
    access.reaches_person (alloc.vec.Vec.deref a.teams) g.who actor = ok false ∧
      access.may_grant a actor g.«at» g.rung = ok true := by
  unfold access.change at h
  simp only at h
  obtain ⟨b, hb, h⟩ := bind_eq_ok_inv h
  split at h
  · simp at h
  · rename_i hbf
    refine ⟨by unfold access.reaches_actor at hb; rw [hb]; simpa using hbf, ?_⟩
    obtain ⟨b1, -, h⟩ := bind_eq_ok_inv h
    split at h
    · obtain ⟨b2, hb2, h⟩ := bind_eq_ok_inv h
      split at h
      · rename_i hb2t; rw [hb2]; simpa using hb2t
      · simp at h
    · simp at h

/-- `change` puts nobody in a team by their own signature, and only with Manage everywhere. -/
theorem access.change_join {a : access.Access} {actor : Key} {id : U64} {k : Key} {now : U64}
    {seen : Slice U64} {a' : access.Access}
    (h : access.change a actor (access.Op.Join id k) now seen = ok (core.result.Result.Ok (), a')) :
    k ≠ actor ∧ access.may_manage a actor access.Where.Everything = ok true := by
  unfold access.change at h
  simp only at h
  obtain ⟨b, hb, hsk⟩ := ok_of_spec (log.same_key_spec k actor)
  rw [hb] at h
  try simp only [bind_tc_ok, bind_ok] at h
  split at h
  · simp at h
  · rename_i hbf
    refine ⟨fun e => hbf (hsk.2 e), ?_⟩
    obtain ⟨b1, hb1, h⟩ := bind_eq_ok_inv h
    split at h
    · rename_i hb1t; rw [hb1]; simpa using hb1t
    · simp at h

/-- On the Rust: `act` never takes a grant that would reach its signer, nor one above Manage or
above the signer's own rung there (item 11, for grants). -/
theorem access.act_grant {a : access.Access} {actor : Key} {g : access.Grant} {now : U64}
    {seen : Slice U64} {a' : access.Access}
    (h : access.act a actor (access.Op.Grant g) now seen = ok (core.result.Result.Ok (), a')) :
    access.reaches_person (alloc.vec.Vec.deref a.teams) g.who actor = ok false ∧
      ∃ mine, access.rung_level a actor g.«at» = ok mine ∧ 4 ≤ mine.val ∧
        Lvl g.rung ≤ mine.val ∧ Lvl g.rung ≤ 4 := by
  obtain ⟨-, a1, hc⟩ := access.act_ok_change h
  obtain ⟨h1, h2⟩ := access.change_grant hc
  exact ⟨h1, access.may_grant_sound h2⟩

/-- On the Rust: `act` never puts its signer in a team (item 11, for teams). -/
theorem access.act_join {a : access.Access} {actor : Key} {id : U64} {k : Key} {now : U64}
    {seen : Slice U64} {a' : access.Access}
    (h : access.act a actor (access.Op.Join id k) now seen = ok (core.result.Result.Ok (), a')) :
    k ≠ actor := by
  obtain ⟨-, a1, hc⟩ := access.act_ok_change h
  exact (access.change_join hc).1

/-- `change` takes `Open s` only when the record has no key set for the service `s` yet and the
actor's rung there reaches Write. -/
theorem access.change_open {a : access.Access} {actor : Key} {s : access.Service} {now : U64}
    {seen : Slice U64} {a' : access.Access}
    (h : access.change a actor (access.Op.Open s) now seen = ok (core.result.Result.Ok (), a')) :
    access.keyset_index (alloc.vec.Vec.deref a.keys) (access.Where.Service s) = ok none ∧
      ∃ i, access.rung_level a actor (access.Where.Service s) = ok i ∧ 3 ≤ i.val := by
  unfold access.change at h
  simp only at h
  obtain ⟨o, ho, h⟩ := bind_eq_ok_inv h
  split at h
  · simp at h
  · rename_i hb
    refine ⟨?_, ?_⟩
    · cases o with
      | none => exact ho
      | some _ => simp at hb
    · obtain ⟨i, hi, h⟩ := bind_eq_ok_inv h
      obtain ⟨i1, hi1, h⟩ := bind_eq_ok_inv h
      obtain ⟨_, hi1', hi1v⟩ := access.level_eq access.Rung.Write
      rw [hi1] at hi1'; cases (Result.ok_injective hi1'); simp only [Lvl] at hi1v
      refine ⟨i, hi, ?_⟩
      split at h
      · simp at h
      · rename_i hge; scalar_tac

/-- On the Rust: a service added after records were made (Movies) gets its key set only once,
and only from someone who may write there: a guest or a reader never opens it (item 11, for
key sets). -/
theorem access.act_open {a : access.Access} {actor : Key} {s : access.Service} {now : U64}
    {seen : Slice U64} {a' : access.Access}
    (h : access.act a actor (access.Op.Open s) now seen = ok (core.result.Result.Ok (), a')) :
    access.keyset_index (alloc.vec.Vec.deref a.keys) (access.Where.Service s) = ok none ∧
      ∃ i, access.rung_level a actor (access.Where.Service s) = ok i ∧ 3 ≤ i.val := by
  obtain ⟨-, a1, hc⟩ := access.act_ok_change h
  exact access.change_open hc

/-- On the Rust: a closed record takes nothing. -/
theorem access.act_closed {a : access.Access} {actor : Key} {op : access.Op} {now : U64}
    {seen : Slice U64} (hc : a.closed = true) :
    access.act a actor op now seen = ok (core.result.Result.Err access.Refused.Closed, a) := by
  unfold access.act; simp [hc]

end AccountsCore
