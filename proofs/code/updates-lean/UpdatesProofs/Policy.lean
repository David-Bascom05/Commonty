import Updates.Funs
import Fleet.Policy

open Aeneas Aeneas.Std Result

set_option linter.unusedSimpArgs false
set_option linter.unusedTactic false

/-! Correspondence for all four functions of `core/updates/core`. These theorems
are about the unmodified Aeneas extraction used by the CLI, not a second Rust
implementation. The model is imported directly from `proofs/model/Fleet/Policy`.
Signature verification, metadata/hash correctness and durable IO remain outside
this pure policy boundary. -/
namespace UpdatesCore

def natOption (counter : Option U64) : Option Nat := counter.map (·.val)

def modelDecision : Decision → Fleet.Policy.Decision
  | .Try => .tryRelease
  | .Old => .old
  | .Failed => .failed

@[step]
theorem plan_spec (kept authorized : Option U64) (candidate : U64) (failed withdrawn : Bool) :
    plan kept authorized candidate failed withdrawn ⦃ r =>
      modelDecision r = Fleet.Policy.plan (natOption kept) (natOption authorized)
        candidate.val failed withdrawn ⦄ := by
  cases kept <;> cases authorized <;> cases failed <;> cases withdrawn <;>
    simp [plan, Fleet.Policy.plan, Fleet.Policy.obsolete, natOption, modelDecision]
  all_goals
    try split_ifs
    all_goals simp_all [WP.spec_ok, modelDecision] <;> omega

@[step]
theorem authorize_spec (authorized : Option U64) (candidate : U64) :
    authorize authorized candidate ⦃ r =>
      r.val = Fleet.Policy.authorize (natOption authorized) candidate.val ⦄ := by
  cases authorized with
  | none => simp [authorize, Fleet.Policy.authorize, natOption, WP.spec_ok]
  | some old =>
    simp only [authorize]
    split_ifs <;> simp_all [WP.spec_ok, Fleet.Policy.authorize, natOption, Nat.max_def]

@[step]
theorem rollback_allowed_spec (target withdrawn order : U64) (urgent compatible sameSigners : Bool) :
    rollback_allowed target withdrawn order urgent compatible sameSigners ⦃ r =>
      r = true ↔ Fleet.Policy.rollbackAllowed target.val withdrawn.val order.val
        urgent compatible sameSigners ⦄ := by
  cases urgent <;> cases compatible <;> cases sameSigners <;>
    simp [rollback_allowed, Fleet.Policy.rollbackAllowed]
  all_goals split_ifs <;> simp_all [WP.spec_ok]

@[step]
theorem next_counter_spec (current : U64) :
    next_counter current ⦃ r => natOption r = Fleet.Policy.nextCounter current.val U64.max ⦄ := by
  unfold next_counter
  rw [WP.spec_ok]
  have h := U64.checked_add_bv_spec current 1#u64
  split at h
  · rename_i n heq
    rw [heq]
    obtain ⟨bound, equal, _⟩ := h
    have lt : current.val < U64.max := by scalar_tac
    simp [natOption, Fleet.Policy.nextCounter, lt, equal]
  · rename_i heq
    rw [heq]
    have notLt : ¬current.val < U64.max := by scalar_tac
    simp [natOption, Fleet.Policy.nextCounter, notLt]

theorem older_authorization_refused (kept : Option U64) (known candidate : U64)
    (failed withdrawn : Bool) (h : candidate.val < known.val) :
    plan kept (some known) candidate failed withdrawn ⦃ r => r ≠ .Try ⦄ := by
  step as ⟨r, hr⟩
  have obsolete : Fleet.Policy.obsolete (natOption kept) (natOption (some known)) candidate.val :=
    Or.inr ⟨known.val, rfl, h⟩
  simp only [Fleet.Policy.plan, ite_eq_left obsolete] at hr
  intro eq
  subst r
  cases hr

theorem withdrawal_refused (kept authorized : Option U64) (candidate : U64) (failed : Bool) :
    plan kept authorized candidate failed true ⦃ r => r ≠ .Try ⦄ := by
  step as ⟨r, hr⟩
  intro eq
  subst r
  simp only [Fleet.Policy.plan, Bool.or_true, ↓reduceIte] at hr
  split at hr <;> cases hr

theorem authorization_never_decreases (authorized : Option U64) (candidate : U64) :
    authorize authorized candidate ⦃ r => (natOption authorized).getD 0 ≤ r.val ⦄ := by
  step as ⟨r, hr⟩
  rw [hr]
  exact Fleet.Policy.authorize_monotonic _ _

theorem mismatched_signers_refused (target withdrawn order : U64) (urgent compatible : Bool) :
    rollback_allowed target withdrawn order urgent compatible false ⦃ r => r = false ⦄ := by
  step as ⟨r, hr⟩
  cases r <;> simp_all [Fleet.Policy.rollbackAllowed]

theorem incompatible_target_refused (target withdrawn order : U64) (urgent sameSigners : Bool) :
    rollback_allowed target withdrawn order urgent false sameSigners ⦃ r => r = false ⦄ := by
  step as ⟨r, hr⟩
  cases r <;> simp_all [Fleet.Policy.rollbackAllowed]

theorem exhausted_counter_refused (current : U64) (h : current.val = U64.max) :
    next_counter current ⦃ r => r = none ⦄ := by
  step as ⟨r, hr⟩
  cases r <;> simp_all [natOption, Fleet.Policy.nextCounter]

end UpdatesCore
