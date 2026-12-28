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


/-! Who may trigger (core/ci/core/src/trigger.rs; docs/design/ci.md, Required proofs 3 and 5).
`decide r` is `decide_from (outsider r) r.approved (home r) r.uses_secrets r.mode`. -/

/-- A decision gives no protected material. -/
def noMaterial : trigger.TriggerDecision → Bool
  | trigger.TriggerDecision.Wait => true
  | trigger.TriggerDecision.Run _ trigger.Secrets.None => true
  | _ => false

/-- The decision runs on the owner's hardware, or waits. -/
def ownerOnly : trigger.TriggerDecision → Bool
  | trigger.TriggerDecision.Wait => true
  | trigger.TriggerDecision.Run trigger.RunsOn.OwnerHardware _ => true
  | _ => false

/-- An unapproved stranger's pull request waits. -/
def waits : trigger.TriggerDecision → Bool
  | trigger.TriggerDecision.Wait => true
  | _ => false

theorem outsider_ok (r : trigger.Request) : ∃ b, trigger.outsider r = ok b := by
  rcases r with ⟨v, pr, f, w, a, u, d, m, o, al⟩
  cases pr <;> cases f <;> cases w <;> simp [trigger.outsider]

theorem home_ok (r : trigger.Request) : ∃ b, trigger.home r = ok b := by
  rcases r with ⟨v, pr, f, w, a, u, d, m, o, al⟩
  cases v <;> cases d <;> cases o <;> cases al <;>
    simp [trigger.home, Visibility.Insts.CoreCmpPartialEqVisibility.eq, Visibility.read_discriminant]

theorem home_true (r : trigger.Request)
    (h : r.visibility = Visibility.Private ∨ r.deployment = true ∨ r.own_devices_only = true ∨
      r.allowance_left = false) : trigger.home r = ok true := by
  rcases r with ⟨v, pr, f, w, a, u, d, m, o, al⟩
  cases v <;> cases d <;> cases o <;> cases al <;>
    simp_all [trigger.home, Visibility.Insts.CoreCmpPartialEqVisibility.eq, Visibility.read_discriminant]

theorem decide_eq (r : trigger.Request) (s b : Bool) (hs : trigger.outsider r = ok s)
    (hb : trigger.home r = ok b) :
    trigger.decide r = trigger.decide_from s r.approved b r.uses_secrets r.mode := by
  simp [trigger.decide, hs, hb]

theorem from_stranger (a b u : Bool) (m : trigger.SecretMode) (d : trigger.TriggerDecision)
    (h : trigger.decide_from true a b u m = ok d) : noMaterial d = true := by
  cases a <;> cases b <;> cases u <;> cases m <;> simp [trigger.decide_from] at h <;> subst h <;> simp [noMaterial]

theorem from_stranger_waits (b u : Bool) (m : trigger.SecretMode) (d : trigger.TriggerDecision)
    (h : trigger.decide_from true false b u m = ok d) : waits d = true := by
  cases b <;> cases u <;> cases m <;> simp [trigger.decide_from] at h <;> subst h <;> simp [waits]

theorem from_home (s a u : Bool) (m : trigger.SecretMode) (d : trigger.TriggerDecision)
    (h : trigger.decide_from s a true u m = ok d) : ownerOnly d = true := by
  cases s <;> cases a <;> cases u <;> cases m <;> simp [trigger.decide_from] at h <;> subst h <;> simp [ownerOnly]

theorem from_owner_mode (s a b u : Bool) (p : trigger.RunsOn)
    (h : trigger.decide_from s a b u trigger.SecretMode.OwnerHardware =
      ok (trigger.TriggerDecision.Run p trigger.Secrets.OwnerHardware)) : p = trigger.RunsOn.OwnerHardware := by
  cases s <;> cases a <;> cases b <;> cases u <;> simp_all [trigger.decide_from]

theorem from_broker (s a b u : Bool) (m : trigger.SecretMode) (p : trigger.RunsOn)
    (h : trigger.decide_from s a b u m = ok (trigger.TriggerDecision.Run p trigger.Secrets.Broker)) :
    p = trigger.RunsOn.OwnerHardware := by
  cases s <;> cases a <;> cases b <;> cases u <;> cases m <;> simp_all [trigger.decide_from]

theorem from_unrestricted (s a b u : Bool) (m : trigger.SecretMode) (p : trigger.RunsOn)
    (h : trigger.decide_from s a b u m = ok (trigger.TriggerDecision.Run p trigger.Secrets.Unrestricted)) :
    m = trigger.SecretMode.Unrestricted := by
  cases s <;> cases a <;> cases b <;> cases u <;> cases m <;> simp_all [trigger.decide_from]

/-- Proof 5: a pull request from a fork, or from anyone without Write, never
gets a secret, whatever the mode. -/
theorem outsider_no_secrets (r : trigger.Request) (d : trigger.TriggerDecision)
    (h : trigger.outsider r = ok true) (hd : trigger.decide r = ok d) : noMaterial d = true := by
  obtain ⟨b, hb⟩ := home_ok r
  rw [decide_eq r true b h hb] at hd
  exact from_stranger _ _ _ _ _ hd

/-- An outsider's pull request runs only once approved. -/
theorem outsider_waits (r : trigger.Request) (d : trigger.TriggerDecision) (h : trigger.outsider r = ok true)
    (hn : r.approved = false) (hd : trigger.decide r = ok d) : waits d = true := by
  obtain ⟨b, hb⟩ := home_ok r
  rw [decide_eq r true b h hb, hn] at hd
  exact from_stranger_waits _ _ _ _ hd

/-- A stranger's code runs only after an approval of that exact content
(docs/design/ci.md, Who may trigger): when the trigger rules let a
stranger's revision run, an approving review was given, the revision's
content is the one it was given on, and no other content was posted under
its number; and it runs with no secret. -/
theorem stranger_runs_only_approved_content (r c n a b u : Bool) (m : trigger.SecretMode)
    (p : trigger.RunsOn) (x : trigger.Secrets)
    (ha : trigger.approval_holds r c n = ok a)
    (hd : trigger.decide_from true a b u m = ok (trigger.TriggerDecision.Run p x)) :
    r = true ∧ c = true ∧ n = true ∧ x = trigger.Secrets.None := by
  cases r <;> cases c <;> cases n <;> cases b <;> cases u <;> cases m <;>
    simp_all [trigger.approval_holds, trigger.decide_from]

/-- Proof 3: a private repository, a deploy, a repository kept on its own
devices, or an account past its allowance runs only on the owner's hardware. -/
theorem kept_home (r : trigger.Request) (d : trigger.TriggerDecision)
    (h : r.visibility = Visibility.Private ∨ r.deployment = true ∨ r.own_devices_only = true ∨
      r.allowance_left = false) (hd : trigger.decide r = ok d) : ownerOnly d = true := by
  obtain ⟨s, hs⟩ := outsider_ok r
  rw [decide_eq r s true hs (home_true r h)] at hd
  exact from_home _ _ _ _ _ hd

/-- Owner-hardware mode keeps a job given secrets on the owner's hardware. -/
theorem owner_mode_home (r : trigger.Request) (p : trigger.RunsOn)
    (h : r.mode = trigger.SecretMode.OwnerHardware)
    (hd : trigger.decide r = ok (trigger.TriggerDecision.Run p trigger.Secrets.OwnerHardware)) :
    p = trigger.RunsOn.OwnerHardware := by
  obtain ⟨s, hs⟩ := outsider_ok r
  obtain ⟨b, hb⟩ := home_ok r
  rw [decide_eq r s b hs hb, h] at hd
  exact from_owner_mode _ _ _ _ _ hd

/-- Proof 2: in broker mode a secret never leaves the owner's hardware. The
broker is per job (David, 2026-12-08): a job given brokered secrets runs
whole on the owner's hardware, and the executor admits brokered material
nowhere else. -/
theorem brokered_home (r : trigger.Request) (p : trigger.RunsOn)
    (hd : trigger.decide r = ok (trigger.TriggerDecision.Run p trigger.Secrets.Broker)) :
    p = trigger.RunsOn.OwnerHardware := by
  obtain ⟨s, hs⟩ := outsider_ok r
  obtain ⟨b, hb⟩ := home_ok r
  rw [decide_eq r s b hs hb] at hd
  exact from_broker _ _ _ _ _ _ hd

theorem broker_material_home (visibility : Visibility) (deployment fork unrestricted : Bool) :
    allowed ⟨visibility, false, deployment, fork, Material.Broker, unrestricted⟩ = ok false := by
  cases visibility <;> cases deployment <;> cases fork <;> cases unrestricted <;> simp_all [allowed,
    Visibility.Insts.CoreCmpPartialEqVisibility.eq, Material.Insts.CoreCmpPartialEqMaterial.eq,
    core.cmp.PartialEq.ne.trait_default, core.cmp.PartialEq.ne.default, read_discriminant, Visibility.read_discriminant, Material.read_discriminant]

/-- Secrets go anywhere only in the no-restrictions mode. -/
theorem unrestricted_only_by_mode (r : trigger.Request) (p : trigger.RunsOn)
    (hd : trigger.decide r = ok (trigger.TriggerDecision.Run p trigger.Secrets.Unrestricted)) :
    r.mode = trigger.SecretMode.Unrestricted := by
  obtain ⟨s, hs⟩ := outsider_ok r
  obtain ⟨b, hb⟩ := home_ok r
  rw [decide_eq r s b hs hb] at hd
  exact from_unrestricted _ _ _ _ _ _ hd

/-! The OIDC issuer (core/ci/core/src/oidc.rs, used by the controller's
`oidc::may_redeem`): a token is minted only for a grant the names log backs,
begun by its owner and not ended, matching its own record (account and job),
unexpired, for an audience the workflow declared, under its count, and, for a
job the controller placed, only while the controller knows it unfinished. -/

theorem mint_only_live (f : oidc.Facts) (h : oidc.may_mint f = ok true) :
    f.grant_verified = true ∧ f.begun = true ∧ f.record_matches = true ∧ f.unexpired = true ∧
    f.ended = false ∧ f.audience_declared = true ∧ f.under_limit = true ∧
    (f.placed = true → f.scheduler_knows = true ∧ f.scheduler_ended = false) := by
  rcases f with ⟨gv, b, rm, u, e, p, k, se, a, l⟩
  cases gv <;> cases b <;> cases rm <;> cases u <;> cases e <;> cases p <;> cases k <;> cases se <;>
    cases a <;> cases l <;> simp_all [oidc.may_mint]

/-- A placed job the controller no longer knows (pruned) mints nothing. -/
theorem pruned_mints_nothing (f : oidc.Facts) (hp : f.placed = true) (hk : f.scheduler_knows = false) :
    oidc.may_mint f = ok false := by
  rcases f with ⟨gv, b, rm, u, e, p, k, se, a, l⟩
  simp only at hp hk; subst hp hk
  cases gv <;> cases b <;> cases rm <;> cases u <;> cases e <;> cases se <;> cases a <;> cases l <;>
    simp [oidc.may_mint]

/-! Checks (core/ci/core/src/checks.rs; ci.md, Required proofs 9): a
required check counts only from a run assigned to the runner that signed it,
by an assigner the reader trusts, for that repository and commit, passed, and
off the author's machines when the rule asks. -/

theorem check_needs_assignment (f : checks.CheckFacts) (h : checks.check_counts f = ok true) :
    f.signed_by_assigned_runner = true ∧ f.assignment_trusted = true ∧ f.matches_assignment = true ∧
    f.passed = true ∧ (f.elsewhere_required = true → f.authors_machine = false) := by
  rcases f with ⟨s, t, m, p, a, e⟩
  cases s <;> cases t <;> cases m <;> cases p <;> cases a <;> cases e <;> simp_all [checks.check_counts]

/-! Action pins (core/ci/core/src/pins.rs; ci.md, Required proofs 10): a
pin moves only by a newer lock naming the commit it replaces, and is never
dropped. -/

@[step] theorem commit_equal_spec (a b : Array U8 20#usize) :
    core.array.equality.PartialEqArray.eq core.cmp.PartialEqU8 a b ⦃ r => r = true ↔ a = b ⦄ := by
  have h := core.slice.cmp.PartialEqSlice.eq_homo_spec core.cmp.PartialEqU8 a.to_slice b.to_slice
    (by intro x y; simp [core.cmp.PartialEqU8, core.cmp.PartialEq.ne.trait_default, WP.spec_ok])
  simpa [core.array.equality.PartialEqArray.eq, core.slice.cmp.PartialEqSlice.eq,
    Array.to_slice, Slice.eq_iff, Slice.from_val, Array.eq_iff] using h

/-- A pin that was there, given in the newer lock at another commit, names
the commit it replaces. -/
theorem pin_moves_visibly (o n : Array U8 20#usize) (r : Option (Array U8 20#usize)) :
    pins.pin_step (some o) (some n) r ⦃ res => res = true → o = n ∨ r = some o ⦄ := by
  unfold pins.pin_step
  step as ⟨b, hb⟩
  split
  · simp_all [WP.spec_ok]
  · cases r with
    | none => simp [WP.spec_ok]
    | some x =>
      simp only
      step as ⟨c, hc⟩
      right
      simp_all

theorem pin_never_dropped (o : Array U8 20#usize) (r : Option (Array U8 20#usize)) :
    pins.pin_step (some o) none r = ok false := rfl

/-! Runs on the box (core/ci/core/src/warrant.rs; ci.md, Runs on the box): the
box has no authority but a device's warrant. What it starts is within it,
private code starts only at home, an outsider's run gets no secret, and a
record past its warrant counts for nobody. -/

theorem start_within_warrant (f : warrant.StartFacts) (h : warrant.may_start f = ok true) :
    f.signer_counts = true ∧ f.names_this_box = true ∧ f.same_source = true ∧ f.job_listed = true ∧
    f.over = false ∧
    (f.wants_secret = true → f.secrets_listed = true ∧ f.own_box = true ∧ f.outsider = false) := by
  rcases f with ⟨s, n, o, p, c, j, e, x, w, l⟩
  cases s <;> cases n <;> cases o <;> cases p <;> cases c <;> cases j <;> cases e <;> cases x <;>
    cases w <;> cases l <;> simp_all [warrant.may_start]

/-- Private code starts only on a box of its owner's. -/
theorem private_starts_at_home (f : warrant.StartFacts) (hp : f.public = false) (ho : f.own_box = false) :
    warrant.may_start f = ok false := by
  rcases f with ⟨s, n, o, p, c, j, e, x, w, l⟩
  simp only at hp ho; subst hp ho
  cases s <;> cases n <;> cases c <;> cases j <;> cases e <;> cases x <;> cases w <;> cases l <;>
    simp [warrant.may_start]

/-- The warrant of a signer that does not count (a removed device) starts nothing. -/
theorem removed_signer_starts_nothing (f : warrant.StartFacts) (h : f.signer_counts = false) :
    warrant.may_start f = ok false := by
  rcases f with ⟨s, n, o, p, c, j, e, x, w, l⟩
  simp only at h; subst h
  cases n <;> cases o <;> cases p <;> cases c <;> cases j <;> cases e <;> cases x <;> cases w <;> cases l <;>
    simp [warrant.may_start]

theorem record_within_warrant (f : warrant.RecordFacts) (h : warrant.record_counts f = ok true) :
    f.signer_counted = true ∧ f.by_a_named_box = true ∧ f.same_run = true ∧ f.same_source = true ∧
    f.job_listed = true ∧ f.newest_attempt = true ∧
    (f.writes = true → f.write_listed = true ∧ f.own_box = true ∧ f.outsider = false) := by
  rcases f with ⟨s, n, o, r, c, j, x, a, w, l⟩
  cases s <;> cases n <;> cases o <;> cases r <;> cases c <;> cases j <;> cases x <;> cases a <;> cases w <;>
    cases l <;> simp_all [warrant.record_counts]

/-- An older pack or order, or the same one again, never replaces the one kept. -/
theorem only_newer_replaces (kept offered : U64) :
    warrant.replaces kept offered = ok (decide (offered.val > kept.val)) := by
  simp [warrant.replaces]

/-- A job that may have had an effect is run again only by a device's order. -/
theorem box_tries_again_only_harmless (secret write : Bool)
    (h : warrant.box_may_try_again secret write = ok true) : secret = false ∧ write = false := by
  cases secret <;> cases write <;> simp_all [warrant.box_may_try_again]

end CICore
