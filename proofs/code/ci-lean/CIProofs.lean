import CI.Funs
open Aeneas Aeneas.Std Result
set_option linter.deprecated false
set_option linter.unusedSimpArgs false
namespace CICore

/-- Actual private placement rule rejects every unowned device. -/
theorem private_requires_owner (deployment fork unrestricted : Bool) (material : Material) :
    allowed ⟨Visibility.Private, false, deployment, fork, material, unrestricted⟩ = ok false := by
  cases deployment <;> cases fork <;> cases unrestricted <;> cases material <;> simp [allowed, Visibility.Insts.CoreCmpPartialEqVisibility.eq, read_discriminant, Visibility.read_discriminant]

/-- Deployment authority always requires the owner's device, even for public code. -/
theorem deployment_requires_owner (visibility : Visibility) (fork unrestricted : Bool) (material : Material) :
    allowed ⟨visibility, false, true, fork, material, unrestricted⟩ = ok false := by
  cases visibility <;> cases fork <;> cases unrestricted <;> cases material <;> simp [allowed, Visibility.Insts.CoreCmpPartialEqVisibility.eq, read_discriminant, Visibility.read_discriminant]

/-- Forks receive no protected material, including a purported broker grant. -/
theorem fork_no_material (visibility : Visibility) (owner deployment unrestricted : Bool)
    (material : Material) (h : material ≠ Material.None) :
    allowed ⟨visibility, owner, deployment, true, material, unrestricted⟩ = ok false := by
  cases visibility <;> cases owner <;> cases deployment <;> cases unrestricted <;> cases material <;> simp_all [allowed,
    Visibility.Insts.CoreCmpPartialEqVisibility.eq, Material.Insts.CoreCmpPartialEqMaterial.eq,
    core.cmp.PartialEq.ne.trait_default, core.cmp.PartialEq.ne.default, read_discriminant, Visibility.read_discriminant, Material.read_discriminant]

/-- A lost running attempt becomes unknown rather than silently retryable. -/
theorem running_loss : transition Phase.Running Event.Lost = ok (some Phase.Unknown) := rfl

theorem unknown_terminal (event : Event) : transition Phase.Unknown event = ok none := by
  cases event <;> rfl

theorem accepted_terminal (event : Event) : transition Phase.Accepted event = ok none := by
  cases event <;> rfl

theorem no_second_execution (phase : Phase) (h : phase ≠ Phase.Prepared) :
    transition phase Event.Start = ok none := by cases phase <;> simp_all [transition]

/-- A current accepted result cannot be published again, even if verified. -/
theorem no_second_acceptance (current result : Attempt) (verified : Bool) :
    accept current result true verified = ok false := rfl

theorem unverified_not_accepted (current result : Attempt) :
    accept current result false false = ok false := rfl

/-- The overflow-checked reservation preserves the full running budget. -/
@[step] theorem reserve_minutes_spec (used reserved request limit : U64) :
    reserve_minutes used reserved request limit ⦃ out => match out with
      | none => limit.val < used.val + reserved.val + request.val
      | some next => next.val = reserved.val + request.val ∧ used.val + next.val ≤ limit.val ⦄ := by
  unfold reserve_minutes
  split
  · simp only [WP.spec_ok]; scalar_tac
  · step as ⟨remaining, hr⟩
    split
    · simp only [WP.spec_ok]; scalar_tac
    · step as ⟨available, ha⟩
      split
      · simp only [WP.spec_ok]; scalar_tac
      · step as ⟨next, hn⟩
        constructor <;> scalar_tac

/-- Array equality is the actual extracted Rust full 32-byte comparison. -/
@[step] theorem job_equal_spec (a b : Array U8 32#usize) :
    core.array.equality.PartialEqArray.eq core.cmp.PartialEqU8 a b ⦃ r => r = true ↔ a = b ⦄ := by
  have h := core.slice.cmp.PartialEqSlice.eq_homo_spec core.cmp.PartialEqU8 a.to_slice b.to_slice
    (by intro x y; simp [core.cmp.PartialEqU8, core.cmp.PartialEq.ne.trait_default, WP.spec_ok])
  simpa [core.array.equality.PartialEqArray.eq, core.slice.cmp.PartialEqSlice.eq,
    Array.to_slice, Slice.eq_iff, Slice.from_val, Array.eq_iff] using h

@[step] theorem same_attempt_spec (a b : Attempt) :
    same_attempt a b ⦃ r => r = true ↔ a.job = b.job ∧ a.assignment = b.assignment ∧
      a.attempt = b.attempt ∧ a.generation = b.generation ∧ a.box_epoch = b.box_epoch ⦄ := by
  unfold same_attempt
  step as ⟨same, hs⟩
  cases same <;> simp_all [WP.spec_ok]
  split <;> simp_all [WP.spec_ok]
  split <;> simp_all [WP.spec_ok]
  split <;> simp_all [WP.spec_ok]

theorem fork_cannot_publish_cache (default_branch trusted : Bool) :
    publish_protected_cache true default_branch trusted = ok false := rfl

end CICore
