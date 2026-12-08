import Control.Funs
open Aeneas Aeneas.Std Result
set_option linter.deprecated false
set_option autoImplicit false
set_option relaxedAutoImplicit false
namespace ControlCore

/-- Actual extracted all-or-none CPU, memory and scratch admission cannot panic
    or overcommit. Failure identifies an insufficient resource. -/
@[step] theorem resources_spec (free need : Resources) :
    reserve_resources free need ⦃ out => match out with
      | none => need.cpu_millis.val > free.cpu_millis.val ∨
          need.memory_bytes.val > free.memory_bytes.val ∨ need.scratch_bytes.val > free.scratch_bytes.val
      | some left => left.cpu_millis.val + need.cpu_millis.val = free.cpu_millis.val ∧
          left.memory_bytes.val + need.memory_bytes.val = free.memory_bytes.val ∧
          left.scratch_bytes.val + need.scratch_bytes.val = free.scratch_bytes.val ⦄ := by
  unfold reserve_resources
  split
  · simp only [WP.spec_ok]; left; scalar_tac
  · split
    · simp only [WP.spec_ok]; right; left; scalar_tac
    · split
      · simp only [WP.spec_ok]; right; right; scalar_tac
      · step as ⟨ cpu, hc ⟩
        step as ⟨ memory, hm ⟩
        step as ⟨ scratch, hs ⟩
        constructor
        · scalar_tac
        · constructor <;> scalar_tac

@[step] theorem units_spec (free need : U64) :
    reserve_units free need ⦃ out => match out with
      | none => free.val < need.val
      | some left => left.val + need.val = free.val ⦄ := by
  unfold reserve_units
  simp only [WP.spec_ok]
  have h := U64.checked_sub_bv_spec free need
  cases he : U64.checked_sub free need <;> simp_all

@[step] theorem minutes_spec (spent held request limit : U64) :
    reserve_minutes spent held request limit ⦃ out => match out with
      | none => limit.val < spent.val + held.val + request.val
      | some next => next.val = held.val + request.val ∧ spent.val + next.val ≤ limit.val ⦄ := by
  unfold reserve_minutes
  split
  · simp only [WP.spec_ok]; scalar_tac
  · step as ⟨ remaining, hr ⟩
    split
    · simp only [WP.spec_ok]; scalar_tac
    · step as ⟨ free, hf ⟩
      split
      · simp only [WP.spec_ok]; scalar_tac
      · step as ⟨ next, hn ⟩
        constructor <;> scalar_tac

@[step] theorem scale_down_spec (since now : U64) :
    scale_down_ready since now ⦃ yes => yes = true ↔ since.val + 300 ≤ now.val ⦄ := by
  unfold scale_down_ready
  split
  · step as ⟨ elapsed, he ⟩
    constructor <;> intro h <;> simp_all <;> scalar_tac
  · simp only [WP.spec_ok]; constructor <;> intro h <;> simp_all <;> scalar_tac

theorem routine_preserves_job (alternatives : Bool) :
    may_interrupt_job false false false alternatives = ok false := by simp [may_interrupt_job]

theorem exhausted_before_interrupt :
    may_interrupt_job false false true false = ok false := rfl

@[step] theorem exact_fence (epoch generation grantEpoch grantGeneration : U64) :
    fence_matches epoch generation grantEpoch grantGeneration ⦃ yes => yes = true ↔
      epoch = grantEpoch ∧ generation = grantGeneration ⦄ := by
  unfold fence_matches
  split <;> simp_all [WP.spec_ok]

@[step] theorem fence_order (epoch generation nextEpoch nextGeneration : U64) :
    advance_fence epoch generation nextEpoch nextGeneration ⦃ yes => yes = true ↔
      epoch.val < nextEpoch.val ∨ (epoch = nextEpoch ∧ generation.val ≤ nextGeneration.val) ⦄ := by
  unfold advance_fence
  split
  · simp only [WP.spec_ok]; constructor <;> intro h <;> simp_all <;> scalar_tac
  · split <;> simp only [WP.spec_ok] <;> constructor <;> intro h <;> simp_all <;> scalar_tac

@[step] theorem live_grant (now expires : U64) (revoked job recipient : Bool) :
    grant_live now expires revoked job recipient ⦃ yes => yes = true ↔
      revoked = false ∧ now.val < expires.val ∧ job = true ∧ recipient = true ⦄ := by
  unfold grant_live
  cases revoked <;> cases job <;> cases recipient <;> simp_all [WP.spec_ok]
  split <;> simp_all [WP.spec_ok]

theorem pair_claim (code unexpired unclaimed member : Bool) :
    pair_claim_allowed code unexpired unclaimed member =
      ok (code && unexpired && unclaimed && member) := by
  cases code <;> cases unexpired <;> cases unclaimed <;> cases member <;> rfl

/-- Demand clamping is total and cannot escape the signed replica limits. -/
@[step] theorem replica_bounds (minimum maximum demand per : U64)
    (bounds : minimum.val ≤ maximum.val) :
    desired_replicas minimum maximum demand per ⦃ count =>
      minimum.val ≤ count.val ∧ count.val ≤ maximum.val ⦄ := by
  unfold desired_replicas
  split
  · simp only [WP.spec_ok]; scalar_tac
  · split
    · simp [WP.spec_ok]; scalar_tac
    · step as ⟨ whole, hw ⟩
      step as ⟨ remainder, hr ⟩
      split <;> step* <;> scalar_tac

/-- The real Rust terminal charge is total, rejects rollback/zero budgets, and
    charges between one minute and the exact admitted reservation. -/
@[step] theorem charge_bounds (start now reserved : U64) :
    wall_minutes start now reserved ⦃ out => match out with
      | none => now.val < start.val ∨ reserved.val = 0
      | some charge => 1 ≤ charge.val ∧ charge.val ≤ reserved.val ⦄ := by
  unfold wall_minutes
  split
  · simp only [WP.spec_ok]; left; scalar_tac
  · split
    · simp only [WP.spec_ok]; right; scalar_tac
    · step as ⟨ seconds, hs ⟩
      step as ⟨ whole, hw ⟩
      step as ⟨ remainder, hr ⟩
      split <;> step*

/-- The admin bridge's gate: an order is taken only when the names log was
    read, the signer is a current admin with a device that still speaks, the
    order is fresh and for this action, and its sequence is above the floor. -/
theorem admin_gate (l c sp f sc : Bool) (floor sequence : Std.U64) :
    admin_admits l c sp f sc floor sequence =
      ok (l && c && sp && f && sc && decide (floor < sequence)) := by
  unfold admin_admits
  cases l <;> cases c <;> cases sp <;> cases f <;> cases sc <;> simp

/-- A taken order lifts the floor past itself: the same or an older order of
    that admin is never taken again, and nothing is taken with the log away. -/
theorem admin_once (l c sp f sc : Bool) (floor sequence : Std.U64)
    (h : admin_admits l c sp f sc floor sequence = ok true) :
    l = true ∧ c = true ∧ sp = true ∧ f = true ∧ sc = true ∧ floor < sequence := by
  rw [admin_gate] at h
  simpa [and_assoc] using h

theorem admin_replay_refused (l c sp f sc : Bool) (floor sequence : Std.U64)
    (h : ¬ floor < sequence) : admin_admits l c sp f sc floor sequence = ok false := by
  rw [admin_gate]
  simp [h]

/-- Owner standing is checked fresh at every request: the per-box key alone,
    a device that no longer speaks, an account out of standing or another
    account's tag, or the names log away, are each refused. -/
theorem owner_gate (l b p s a t : Bool) :
    owner_admits l b p s a t = ok (l && b && p && s && a && t) := by
  cases l <;> cases b <;> cases p <;> cases s <;> cases a <;> cases t <;> rfl

/-- A placed use of a named resource is granted to the job, or the box's own
    observed device or slot added for a typed requirement. -/
theorem use_gate (g o b n : Bool) : use_allowed g o b n = ok (g || (o && b && n)) := by
  cases g <;> cases o <;> cases b <;> cases n <;> rfl

/-- A pinned box is claimed only by the fleet owner's own speaking device,
    with a current record, and only while nobody owns it. -/
theorem pin_claim_gate (a b c d e : Bool) :
    pin_claim_allowed a b c d e = ok (a && b && c && d && e) := by
  cases a <;> cases b <;> cases c <;> cases d <;> cases e <;> rfl

/-- A box's ticket is taken only when signed, by a member's device,
    unexpired, never offered before, and the box nobody's. -/
theorem ticket_offer_gate (a b c d e : Bool) :
    ticket_offer_allowed a b c d e = ok (a && b && c && d && e) := by
  cases a <;> cases b <;> cases c <;> cases d <;> cases e <;> rfl

/-- A claim completes only for the pending ticket, by the device and for the
    account it names, with a current record, before it expires. -/
theorem ticket_complete_gate (a b c d e f : Bool) :
    ticket_complete_allowed a b c d e f = ok (a && b && c && d && e && f) := by
  cases a <;> cases b <;> cases c <;> cases d <;> cases e <;> cases f <;> rfl

end ControlCore
