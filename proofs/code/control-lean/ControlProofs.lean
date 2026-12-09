import Control.Funs
import ControlCompletionProofs
open Aeneas Aeneas.Std Result
set_option linter.deprecated false
namespace ControlCore

/-- Successful reservation conserves both resources and cannot overcommit. -/
@[step] theorem reserve_spec (free request : Capacity) :
    reserve free request ⦃ out =>
      match out with
      | none => request.cpu.val > free.cpu.val ∨ request.memory.val > free.memory.val
      | some left => left.cpu.val + request.cpu.val = free.cpu.val ∧
          left.memory.val + request.memory.val = free.memory.val ⦄ := by
  unfold reserve
  split
  · simp only [WP.spec_ok]; left; scalar_tac
  · split
    · simp only [WP.spec_ok]; right; scalar_tac
    · step as ⟨ cpu, hcpu ⟩
      step as ⟨ memory, hmemory ⟩
      constructor <;> scalar_tac

/-- Checked successor is strictly increasing, or explicitly exhausted. -/
@[step] theorem successor_spec (current : U64) :
    successor current ⦃ out => match out with
      | none => current.val = U64.max
      | some next => next.val = current.val + 1 ⦄ := by
  unfold successor
  simp only [WP.spec_ok]
  have h := U64.checked_add_bv_spec current 1#u64
  cases he : U64.checked_add current 1#u64 <;> simp_all <;> scalar_tac

/-- The exact Worker admission transition conserves capacity, requires eligibility,
    and advances generation without overflow whenever it returns a reservation. -/
@[step] theorem issue_spec (free request : Capacity) (generation : U64) (allowed : Bool) :
    issue free request generation allowed ⦃ out => match out with
      | none => True
      | some issued => allowed = true ∧ issued.generation.val = generation.val + 1 ∧
          issued.remaining.cpu.val + request.cpu.val = free.cpu.val ∧
          issued.remaining.memory.val + request.memory.val = free.memory.val ⦄ := by
  unfold issue
  split
  · step as ⟨ reserved, hr ⟩
    cases reserved
    · simp [WP.spec_ok]
    · step as ⟨ next, hn ⟩
      cases next <;> simp_all [WP.spec_ok]
  · simp [WP.spec_ok]

/-- Unknown effects are never authorized by timeout, even with a forged claimed receipt. -/
theorem unknown_no_retry (receipt : Bool) :
    retry_allowed Effect.Unknown receipt = ok false := by simp [retry_allowed]

/-- Reexecution with externally visible effects requires a recipient receipt. -/
theorem fenced_requires_receipt :
    retry_allowed Effect.ReceiverFenced false = ok false := by simp [retry_allowed]

/-- Private eligibility cannot be asserted by a box without the owner adapter. -/
theorem private_requires_grant (admitted active compatible ready : Bool) :
    eligible admitted active compatible ready true false = ok false := by
  cases admitted <;> cases active <;> cases compatible <;> cases ready <;> rfl

/-- A previously accepted logical job remains accepted for every later result. -/
theorem acceptance_sticky (current verified : Bool) :
    accept_result true current verified = ok true := by simp [accept_result]

/-- Publication happens only for the first verified current result. -/
theorem first_acceptance_spec (accepted current verified : Bool) :
    first_acceptance accepted current verified = ok (!accepted && current && verified) := by
  cases accepted <;> cases current <;> cases verified <;> rfl

/-- A second result cannot trigger another publication, regardless of validity. -/
theorem no_second_publication (current verified : Bool) :
    first_acceptance true current verified = ok false := by simp [first_acceptance]

/-- Runtime agent replay gate exactly enforces pinned epoch, scope and high water. -/
@[step] theorem plan_allowed_spec (pinned epoch high generation : U64) (matching : Bool) :
    plan_allowed pinned epoch high generation matching ⦃ b => b = true ↔
      matching = true ∧ pinned = epoch ∧ high.val ≤ generation.val ⦄ := by
  unfold plan_allowed
  cases matching <;> simp only [Bool.false_eq_true, ↓reduceIte, WP.spec_ok]
  · simp
  · split <;> simp_all

/-- Fleet-wide incidents never authorize a timeout replacement. -/
theorem incident_holds (last now recovery : U64) :
    lost last now recovery true = ok false := by simp [lost]

/-- No panics, and a timeout is only true after grace and the failure window. -/
@[step] theorem lost_spec (last now recovery : U64) (incident : Bool) :
    lost last now recovery incident ⦃ b => b = true ↔
      incident = false ∧ recovery.val ≤ now.val ∧ last.val + 360 ≤ now.val ⦄ := by
  unfold lost
  cases incident
  · simp only [Bool.false_eq_true, ↓reduceIte]
    split
    · simp only [WP.spec_ok]; constructor <;> intro h <;> simp_all <;> scalar_tac
    · split
      · simp only [WP.spec_ok]; constructor <;> intro h <;> simp_all <;> scalar_tac
      · step as ⟨ delta, hd ⟩
        constructor <;> intro h <;> simp_all <;> scalar_tac
  · simp [WP.spec_ok]
end ControlCore
