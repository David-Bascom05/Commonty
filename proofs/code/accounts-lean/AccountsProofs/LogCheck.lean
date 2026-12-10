import AccountsProofs.LogFind
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace AccountsCore

/-! The rules `log::check` applies, as predicates on the extracted state. -/

def gap : ℕ := 30 * 24 * 60 * 60
def day : ℕ := 24 * 60 * 60

def nameBytes (n : username.Name) : List ℕ := n.bytes.val.map (·.val)

def NoAccount (s : log.Names) (k : Key) : Prop := ∀ a ∈ s.accounts.val, a.key ≠ k
def HasAccount (s : log.Names) (k : Key) : Prop := ∃ a ∈ s.accounts.val, a.key = k

/-- A person's account, not an organisation's (`is_person`). -/
def IsPerson (a : log.Account) : Prop := a.kind = log.Kind.Person

/-- `is_member`: the first account with the key is a person's, and the key is not removed. -/
def Member (s : log.Names) (k : Key) : Prop :=
  k ∉ s.removed.val ∧ ∃ i, FirstKey s.accounts.val k i ∧
    ∃ h : i < s.accounts.length, IsPerson s.accounts.val[i]

/-- `is_guest`: the first account with the key is a guest's, and the key is not removed. -/
def GuestMember (s : log.Names) (k : Key) : Prop :=
  k ∉ s.removed.val ∧ ∃ i, FirstKey s.accounts.val k i ∧
    ∃ h : i < s.accounts.length, IsGuestAcc s.accounts.val[i]

/-- A key's guest invite, if it has one, is open at `t` and its maker still a member. -/
def GuestLive (s : log.Names) (k : Key) (t : U64) : Prop :=
  ∀ g, giOf s.guest_invites.val k = some g → t.val < g.until.val ∧ Member s g.by

def ClaimOK (s : log.Names) (signer : Key) (n : username.Name) (t : U64) : Prop :=
  Accounts.StandingName (nameBytes n) ∧ NoAccount s signer ∧ (s.owner = signer ∨ signer ∈ s.invited.val) ∧
    GuestLive s signer t ∧ ∀ a ∈ s.accounts.val, ¬ Holds a n.bytes.val


def RenameAllowed (a : log.Account) (t : U64) : Prop :=
  a.old.length < 5 ∧ (a.old.length = 0 ∨ a.renamed_at.val + gap ≤ t.val)

def RenameOK (s : log.Names) (signer : Key) (n : username.Name) (t : U64) : Prop :=
  Accounts.StandingName (nameBytes n) ∧ signer ∉ s.removed.val ∧ ∃ i, FirstKey s.accounts.val signer i ∧
    ∃ h : i < s.accounts.length, ¬ IsOrg s.accounts.val[i] ∧
      s.accounts.val[i].name.bytes.val ≠ n.bytes.val ∧
      RenameAllowed s.accounts.val[i] t ∧
      ∀ j (hj : j < s.accounts.length), Holds s.accounts.val[j] n.bytes.val → j = i

def InviteOK (s : log.Names) (signer k : Key) : Prop :=
  IsAdmin s signer ∧ NoAccount s k ∧ k ∉ s.invited.val

def RequestOK (s : log.Names) (signer k : Key) : Prop :=
  Member s signer ∧ NoAccount s k ∧ k ∉ s.invited.val ∧ (∀ r ∈ s.requests.val, r.key ≠ k) ∧
    openBy s.requests.val signer < 5

def ProposeOK (s : log.Names) (signer k : Key) : Prop :=
  IsAdmin s signer ∧ (∃ i, FirstKey s.accounts.val k i ∧ ∃ h : i < s.accounts.length,
    IsPerson s.accounts.val[i] ∧ s.accounts.val[i].admin = false) ∧ k ∉ s.removed.val ∧
    k ∉ s.proposed.val

def ApproveOK (s : log.Names) (signer k : Key) : Prop :=
  s.owner = signer ∧ (∃ i, FirstKey s.accounts.val k i ∧ ∃ h : i < s.accounts.length,
    s.accounts.val[i].admin = false) ∧ k ∉ s.removed.val ∧ k ∈ s.proposed.val

def DeclineOK (s : log.Names) (signer k : Key) : Prop :=
  IsAdmin s signer ∧ ∃ r ∈ s.requests.val, r.key = k

/-- A heartbeat: the signer has an account, not removed, last seen at least a day ago. -/
def HeartbeatOK (s : log.Names) (signer : Key) (t : U64) : Prop :=
  signer ∉ s.removed.val ∧ ∃ i, FirstKey s.accounts.val signer i ∧ ∃ h : i < s.accounts.length,
    IsPerson s.accounts.val[i] ∧ s.accounts.val[i].seen.val + day ≤ t.val

/-- Cancel: an admin takes back an open invite; a used one (the key has an account) stays. -/
def CancelOK (s : log.Names) (signer k : Key) : Prop :=
  IsAdmin s signer ∧ k ∈ s.invited.val ∧ NoAccount s k

/-- Demote: an admin makes an admin account, never the owner's, a member. -/
def DemoteOK (s : log.Names) (signer k : Key) : Prop :=
  IsAdmin s signer ∧ s.owner ≠ k ∧ ∃ i, FirstKey s.accounts.val k i ∧
    ∃ h : i < s.accounts.length, s.accounts.val[i].admin = true

/-- Remove: an admin removes an account, never the owner's, not removed before. -/
def RemoveOK (s : log.Names) (signer k : Key) : Prop :=
  IsAdmin s signer ∧ HasAccount s k ∧ s.owner ≠ k ∧ k ∉ s.removed.val

/-- The key is named anywhere in the log (`key_in_log`). -/
def KeyInLog (s : log.Names) (k : Key) : Prop :=
  s.owner = k ∨ HasAccount s k ∨ k ∈ s.invited.val ∨ (∃ r ∈ s.requests.val, r.key = k) ∨
    k ∈ s.proposed.val

/-- Whether an account's kind is an organisation `k` founded. -/
def foundedOf (k : Key) : log.Kind → Bool
  | .Person => false
  | .Organisation f => decide (f = k)
  | .Guest _ => false

/-- Organisations an account founded (`founded`). -/
def foundedBy (l : List log.Account) (k : Key) : ℕ :=
  (l.filter fun a => foundedOf k a.kind).length

/-- Found: a member founds an organisation under a standing name nobody holds, with a key the
log names nowhere, at most 5 in all. -/
def FoundOK (s : log.Names) (signer : Key) (n : username.Name) (org : Key) : Prop :=
  Member s signer ∧ Accounts.StandingName (nameBytes n) ∧ ¬ KeyInLog s org ∧
    (∀ a ∈ s.accounts.val, ¬ Holds a n.bytes.val) ∧ foundedBy s.accounts.val signer < 5

/-- A member's guest invite: no admin; a key the log names nowhere; fewer than 20 live guests
and open guest invites of theirs together, and fewer than 20 guests made in the last 30 days
(gone ones included) and open guest invites together. -/
def InviteGuestOK (s : log.Names) (signer k : Key) (t : U64) : Prop :=
  Member s signer ∧ ¬ KeyInLog s k ∧ guestsOf s signer < 20 ∧
    openGuests s.guest_invites.val signer t < 20 - guestsOf s signer ∧
    recentGuests s signer t < 20 ∧ openGuests s.guest_invites.val signer t < 20 - recentGuests s signer t

/-- A guest closes its own account: never the owner, not removed before. -/
def CloseOK (s : log.Names) (signer : Key) : Prop :=
  s.owner ≠ signer ∧ signer ∉ s.removed.val ∧ ∃ i, FirstKey s.accounts.val signer i ∧
    ∃ h : i < s.accounts.length, IsGuestAcc s.accounts.val[i]

def ActionOK (s : log.Names) (e : log.Entry) : Prop :=
  match e.action with
  | .Claim n => ClaimOK s e.signer n e.at
  | .Rename n => RenameOK s e.signer n e.at
  | .Invite k => InviteOK s e.signer k
  | .RequestInvite k => RequestOK s e.signer k
  | .ProposeAdmin k => ProposeOK s e.signer k
  | .ApproveAdmin k => ApproveOK s e.signer k
  | .DeclineRequest k => DeclineOK s e.signer k
  | .Heartbeat => HeartbeatOK s e.signer e.at
  | .CancelInvite k => CancelOK s e.signer k
  | .Demote k => DemoteOK s e.signer k
  | .Remove k => RemoveOK s e.signer k
  | .Found n k => FoundOK s e.signer n k
  | .InviteGuest k => InviteGuestOK s e.signer k e.at
  | .Close => CloseOK s e.signer

/-- Fresh: a sequence number above the signer's last, and log time not going back. -/
def Fresh (s : log.Names) (e : log.Entry) : Prop :=
  (lastOf s.counters.val e.signer).val < e.seq.val ∧ s.now.val ≤ e.at.val

def Allowed (s : log.Names) (e : log.Entry) : Prop := Fresh s e ∧ ActionOK s e

/-- No two accounts hold one name. -/
def UniqueNames (s : log.Names) : Prop :=
  s.accounts.val.Pairwise fun a b => ∀ n, Holds a n → ¬ Holds b n

theorem unique_holder {s : log.Names} (hu : UniqueNames s) {n : List U8} {i j : ℕ}
    (hi : i < s.accounts.length) (hj : j < s.accounts.length)
    (ha : Holds s.accounts.val[i] n) (hb : Holds s.accounts.val[j] n) : i = j := by
  have hp := List.pairwise_iff_getElem.1 hu
  rcases Nat.lt_trichotomy i j with h | h | h
  · exact absurd hb (hp i j hi hj h n ha)
  · exact h
  · exact absurd ha (hp j i hj hi h n hb)

theorem noAccount_iff (s : log.Names) (k : Key) : NoAccount s k ↔ ¬ HasAccount s k := by
  simp [NoAccount, HasAccount]

@[step]
theorem log.is_person_spec (a : log.Account) : log.is_person a ⦃ b => b = true ↔ IsPerson a ⦄ := by
  unfold log.is_person IsPerson
  cases h : a.kind <;> simp

theorem from_residual_err (e : log.Refused) :
    core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual Unit
      (core.convert.FromSame log.Refused) (core.result.Result.Err e) =
      ok (core.result.Result.Err e) := by
  unfold core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual
  simp [core.convert.FromSame, core.convert.FromSame.from]

/-- `is_member`: the first account with the key is a person's, and not removed. -/
@[step]
theorem log.is_member_spec (s : log.Names) (k : Key) :
    log.is_member s k ⦃ b => b = true ↔ Member s k ⦄ := by
  unfold log.is_member Member
  step as ⟨ o, ho ⟩
  simp only [Vec.deref_val] at ho
  rcases o with _ | x
  · dsimp only at ho ⊢
    simp only [WP.spec_ok, Bool.false_eq_true, false_iff, not_and, not_exists]
    intro _ i hi; exact absurd hi.2.1 (ho _ (List.getElem_mem hi.1))
  · dsimp only at ho ⊢
    obtain ⟨hx, hxk, hxb⟩ := ho
    step as ⟨ a1, ha1 ⟩
    step as ⟨ p, hp ⟩
    split
    · step as ⟨ c, hc ⟩
      simp only [decide_eq_true_eq]
      constructor
      · intro h
        exact ⟨fun hr => h (hc.2 hr), x.val, ⟨hx, hxk, hxb⟩, hx, by rw [← ha1]; exact hp.1 ‹_›⟩
      · rintro ⟨hr, -⟩ hct; exact hr (hc.1 hct)
    · simp only [WP.spec_ok, Bool.false_eq_true, false_iff, not_and, not_exists]
      intro _ i hi hil hper
      have := firstKey_unique hi ⟨hx, hxk, hxb⟩; subst this
      exact (‹¬ p = true› (hp.2 (by rw [ha1]; exact hper))).elim

/-- `is_guest`: the first account with the key is a guest's, and not removed. -/
@[step]
theorem log.is_guest_spec (s : log.Names) (k : Key) :
    log.is_guest s k ⦃ b => b = true ↔ GuestMember s k ⦄ := by
  unfold log.is_guest GuestMember
  step as ⟨ o, ho ⟩
  simp only [Vec.deref_val] at ho
  rcases o with _ | x
  · dsimp only at ho ⊢
    simp only [WP.spec_ok, Bool.false_eq_true, false_iff, not_and, not_exists]
    intro _ i hi; exact absurd hi.2.1 (ho _ (List.getElem_mem hi.1))
  · dsimp only at ho ⊢
    obtain ⟨hx, hxk, hxb⟩ := ho
    step as ⟨ a1, ha1 ⟩
    step as ⟨ p, hp ⟩
    split
    · step as ⟨ c, hc ⟩
      simp only [decide_eq_true_eq]
      constructor
      · intro h
        exact ⟨fun hr => h (hc.2 hr), x.val, ⟨hx, hxk, hxb⟩, hx, by rw [← ha1]; exact hp.1 ‹_›⟩
      · rintro ⟨hr, -⟩ hct; exact hr (hc.1 hct)
    · simp only [WP.spec_ok, Bool.false_eq_true, false_iff, not_and, not_exists]
      intro _ i hi hil hper
      have := firstKey_unique hi ⟨hx, hxk, hxb⟩; subst this
      exact (‹¬ p = true› (hp.2 (by rw [ha1]; exact hper))).elim

@[step]
theorem log.guest_invite_live_spec (s : log.Names) (k : Key) (t : U64) :
    log.guest_invite_live s k t ⦃ r => r = .Ok () ↔ GuestLive s k t ⦄ := by
  unfold log.guest_invite_live GuestLive
  step as ⟨ o, ho ⟩
  simp only [Vec.deref_val] at ho
  rcases o with _ | x
  · dsimp only at ho ⊢
    simp only [WP.spec_ok, true_iff]
    intro g hg; rw [ho] at hg; cases hg
  · dsimp only at ho ⊢
    obtain ⟨hx, hxf⟩ := ho
    step as ⟨ gi, hgi ⟩
    have hf : giOf s.guest_invites.val k = some gi := by rw [hxf, hgi]
    split
    · simp only [WP.spec_ok, reduceCtorEq, false_iff]
      intro h; have := (h gi hf).1; scalar_tac
    · step as ⟨ b, hb ⟩
      split
      · simp only [WP.spec_ok, true_iff]
        intro g hg; rw [hf] at hg; cases hg
        exact ⟨by scalar_tac, hb.1 ‹_›⟩
      · simp only [WP.spec_ok, reduceCtorEq, false_iff]
        intro h; exact ‹¬ b = true› (hb.2 (h gi hf).2)

@[step]
theorem log.check_claim_spec (s : log.Names) (signer : Key) (n : username.Name) (t : U64) :
    log.check_claim s signer n t ⦃ r => r = .Ok () ↔ ClaimOK s signer n t ⦄ := by
  unfold log.check_claim ClaimOK
  step as ⟨ s1, hs1 ⟩
  step as ⟨ b, hb ⟩
  have hbv : bv s1 = nameBytes n := by simp [bv, nameBytes, hs1]
  rw [hbv] at hb
  split
  · step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · dsimp only at ho ⊢
      simp only [bind_ok, ↓reduceIte]
      step as ⟨ c, hc ⟩
      split
      · step as ⟨ r, hr ⟩
        rcases r with ⟨⟩ | e
        · step as ⟨ cf, hcf ⟩
          rw [hcf]; dsimp only
          step as ⟨ o1, ho1 ⟩
          simp only [Vec.deref_val, hs1] at ho1
          rcases o1 with _ | y
          · dsimp only at ho1 ⊢
            simp only [bind_ok, ↓reduceIte, WP.spec_ok, true_iff]
            exact ⟨hb.1 ‹_›, ho, hc.1 ‹_›, hr.1 rfl, ho1⟩
          · dsimp only at ho1 ⊢
            simp only [bind_ok, Bool.false_eq_true, ↓reduceIte, WP.spec_ok, reduceCtorEq, false_iff]
            obtain ⟨hy, hh⟩ := ho1
            rintro ⟨-, -, -, -, hall⟩
            have hy' : y.val < s.accounts.val.length := by simpa using hy
            exact hall _ (List.getElem_mem hy') (by simpa using hh)
        · step as ⟨ cf, hcf ⟩
          rw [hcf]; dsimp only
          rw [from_residual_err, WP.spec_ok]
          simp only [reduceCtorEq, false_iff]
          rintro ⟨-, -, -, hl, -⟩
          have := hr.2 hl
          simp at this
      · simp only [WP.spec_ok, reduceCtorEq, false_iff]
        rintro ⟨-, -, h, -⟩
        exact absurd (hc.2 h) ‹_›
    · dsimp only at ho ⊢
      simp only [bind_ok, Bool.false_eq_true, ↓reduceIte, WP.spec_ok, reduceCtorEq, false_iff]
      obtain ⟨hx, hxk, -⟩ := ho
      rintro ⟨-, hno, -⟩
      exact hno _ (List.getElem_mem hx) hxk
  · simp only [WP.spec_ok, reduceCtorEq, false_iff]
    rintro ⟨h, -⟩
    exact absurd (hb.2 h) ‹_›

@[step]
theorem log.RENAME_GAP_spec : log.RENAME_GAP ⦃ r => r.val = gap ⦄ := by
  unfold log.RENAME_GAP gap
  step*

@[step]
theorem log.rename_allowed_spec (a : log.Account) (t : U64) :
    log.rename_allowed a t ⦃ r => r = .Ok () ↔ RenameAllowed a t ⦄ := by
  unfold log.rename_allowed RenameAllowed
  simp only [log.MAX_OLD_NAMES, alloc.vec.Vec.len]
  split
  · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]; intro h; scalar_tac
  · split
    · step as ⟨ g, hg ⟩
      simp only [lift, bind_ok]
      have h := U64.checked_add_bv_spec a.renamed_at g
      split at h <;> rename_i heq <;> rw [heq] <;> simp only [bind_ok]
      · split
        · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]
          intro _ h2; rcases h2 with h2 | h2 <;> scalar_tac
        · simp only [WP.spec_ok, true_iff]
          exact ⟨by scalar_tac, Or.inr (by scalar_tac)⟩
      · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]
        intro _ h2; rcases h2 with h2 | h2
        · scalar_tac
        · have := t.hBounds; scalar_tac
    · simp only [WP.spec_ok, true_iff]
      exact ⟨by scalar_tac, Or.inl (by scalar_tac)⟩



@[step]
theorem log.check_rename_spec (s : log.Names) (signer : Key) (n : username.Name) (t : U64)
    (hu : UniqueNames s) :
    log.check_rename s signer n t ⦃ r => r = .Ok () ↔ RenameOK s signer n t ⦄ := by
  unfold log.check_rename RenameOK
  step as ⟨ s1, hs1 ⟩
  step as ⟨ b, hb ⟩
  have hbv : bv s1 = nameBytes n := by simp [bv, nameBytes, hs1]
  rw [hbv] at hb
  split
  · step as ⟨ o, ho ⟩
    try simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · dsimp only at ho ⊢
      simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and, not_exists]
      intro _ _ i hi
      exact absurd hi.2.1 (ho _ (List.getElem_mem hi.1))
    · dsimp only at ho ⊢
      obtain ⟨hx, hxk, hxb⟩ := ho
      step as ⟨ a1, ha1 ⟩
      step as ⟨ p, hp ⟩
      split
      · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and, not_exists]
        intro _ _ i hi hil hper
        have := firstKey_unique hi ⟨hx, hxk, hxb⟩; subst this
        exact absurd (by rw [← ha1]; exact hp.1 ‹_›) hper
      step as ⟨ b0, hb0 ⟩
      split
      · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]
        intro _ h; exact absurd (hb0.1 ‹_›) h
      step as ⟨ s3, hs3 ⟩
      step as ⟨ b1, hb1 ⟩
      rw [hs3, hs1] at hb1
      split
      · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and, not_exists]
        intro _ _ i hi hil _ hne
        have := firstKey_unique hi ⟨hx, hxk, hxb⟩; subst this
        exact absurd (by rw [← ha1]; exact hb1.1 ‹_›) hne
      · step as ⟨ r, hr ⟩
        rcases r with ⟨⟩ | e
        · step as ⟨ cf, hcf ⟩
          rw [hcf]; dsimp only
          step as ⟨ o1, ho1 ⟩
          simp only [Vec.deref_val, hs1] at ho1
          rcases o1 with _ | h
          · dsimp only at ho1 ⊢
            simp only [WP.spec_ok, true_iff]
            refine ⟨hb.1 ‹_›, fun h => ‹¬ b0 = true› (hb0.2 h), x.val, ⟨hx, hxk, hxb⟩, hx,
              by rw [← ha1]; exact fun h => ‹¬ p = true› (hp.2 h), ?_, ?_, ?_⟩
            · rw [← ha1]; exact fun h => ‹¬ b1 = true› (hb1.2 h)
            · rw [← ha1]; exact hr.1 rfl
            · intro j hj hh; exact absurd hh (ho1 _ (List.getElem_mem hj))
          · dsimp only at ho1 ⊢
            obtain ⟨hh0, hhold⟩ := ho1
            have hh : h.val < s.accounts.length := by simpa using hh0
            split
            · rename_i hne
              simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and, not_exists]
              intro _ _ i hi hil _ _ _ hall
              have := firstKey_unique hi ⟨hx, hxk, hxb⟩; subst this
              have hv := hall h.val hh hhold
              have hne' : h ≠ x := by simpa using hne
              exact hne' ((UScalar.eq_equiv h x).2 hv)
            · rename_i heq
              simp only [WP.spec_ok, true_iff]
              have hhx : h.val = x.val := by scalar_tac
              refine ⟨hb.1 ‹_›, fun h => ‹¬ b0 = true› (hb0.2 h), x.val, ⟨hx, hxk, hxb⟩, hx,
              by rw [← ha1]; exact fun h => ‹¬ p = true› (hp.2 h), ?_, ?_, ?_⟩
              · rw [← ha1]; exact fun h => ‹¬ b1 = true› (hb1.2 h)
              · rw [← ha1]; exact hr.1 rfl
              · intro j hj hhj
                rw [unique_holder hu hj hh hhj hhold, hhx]
        · step as ⟨ cf, hcf ⟩
          rw [hcf]; dsimp only
          have hres : core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual Unit
              (core.convert.FromSame log.Refused) (core.result.Result.Err e) =
              ok (core.result.Result.Err e) := from_residual_err e
          rw [hres, WP.spec_ok]
          simp only [reduceCtorEq, false_iff]
          rintro ⟨-, -, i, hi, hil, -, -, hal, -⟩
          have := firstKey_unique hi ⟨hx, hxk, hxb⟩; subst this
          have := hr.2 (by rw [ha1]; exact hal)
          simp at this
  · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]
    exact fun h => absurd (hb.2 h) ‹_›

@[step]
theorem log.check_invite_spec (s : log.Names) (signer k : Key) :
    log.check_invite s signer k ⦃ r => r = .Ok () ↔ InviteOK s signer k ⦄ := by
  unfold log.check_invite InviteOK
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · dsimp only at ho ⊢
      simp only [bind_ok, ↓reduceIte]
      step as ⟨ c, hc ⟩
      simp only [Vec.deref_val] at hc
      split
      · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]
        exact fun _ _ h => h (hc.1 ‹_›)
      · simp only [WP.spec_ok, true_iff]
        exact ⟨hb.1 ‹_›, ho, fun h => ‹¬ c = true› (hc.2 h)⟩
    · dsimp only at ho ⊢
      simp only [bind_ok, Bool.false_eq_true, ↓reduceIte, WP.spec_ok, reduceCtorEq, false_iff]
      obtain ⟨hx, hxk, -⟩ := ho
      rintro ⟨-, hno, -⟩
      exact hno _ (List.getElem_mem hx) hxk
  · simp only [WP.spec_ok, reduceCtorEq, false_iff]
    rintro ⟨h, -⟩
    exact absurd (hb.2 h) ‹_›

@[step]
theorem log.check_request_spec (s : log.Names) (signer k : Key) :
    log.check_request s signer k ⦃ r => r = .Ok () ↔ RequestOK s signer k ⦄ := by
  unfold log.check_request RequestOK
  step as ⟨ m, hm ⟩
  split
  · have hmem := hm.1 ‹_›
    step as ⟨ o1, ho1 ⟩
    simp only [Vec.deref_val] at ho1
    rcases o1 with _ | y
    · dsimp only at ho1 ⊢
      simp only [bind_ok, ↓reduceIte]
      step as ⟨ c, hc ⟩
      simp only [Vec.deref_val] at hc
      split
      · simp only [WP.spec_ok, reduceCtorEq, false_iff]
        rintro ⟨-, -, h, -⟩; exact h (hc.1 ‹_›)
      · step as ⟨ d, hd ⟩
        simp only [Vec.deref_val] at hd
        split
        · simp only [WP.spec_ok, reduceCtorEq, false_iff]
          rintro ⟨-, -, -, h, -⟩
          obtain ⟨r, hr, hrk⟩ := hd.1 ‹_›
          exact h r hr hrk
        · step as ⟨ n, hn ⟩
          simp only [Vec.deref_val] at hn
          simp only [log.MAX_OPEN_REQUESTS]
          split
          · simp only [WP.spec_ok, reduceCtorEq, false_iff]
            rintro ⟨-, -, -, -, h⟩; scalar_tac
          · simp only [WP.spec_ok, true_iff]
            refine ⟨hmem, ho1, fun h => ‹¬ c = true› (hc.2 h), fun r hr hrk =>
              ‹¬ d = true› (hd.2 ⟨r, hr, hrk⟩), by scalar_tac⟩
    · dsimp only at ho1 ⊢
      simp only [bind_ok, Bool.false_eq_true, ↓reduceIte, WP.spec_ok, reduceCtorEq, false_iff]
      obtain ⟨hy, hyk, -⟩ := ho1
      rintro ⟨-, hno, -⟩
      exact hno _ (List.getElem_mem hy) hyk
  · have hnm : ¬ Member s signer := fun h => ‹¬ m = true› (hm.2 h)
    step as ⟨ b0, hb0 ⟩
    split <;> simp only [WP.spec_ok, reduceCtorEq, false_iff] <;>
      exact fun ⟨h1, _⟩ => hnm h1

@[step]
theorem log.check_decline_spec (s : log.Names) (signer k : Key) :
    log.check_decline s signer k ⦃ r => r = .Ok () ↔ DeclineOK s signer k ⦄ := by
  unfold log.check_decline DeclineOK
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ c, hc ⟩
    simp only [Vec.deref_val] at hc
    split
    · simp only [WP.spec_ok, true_iff]; exact ⟨hb.1 ‹_›, hc.1 ‹_›⟩
    · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]
      exact fun _ h => ‹¬ c = true› (hc.2 h)
  · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]
    exact fun h => absurd (hb.2 h) ‹_›

@[step]
theorem log.check_propose_spec (s : log.Names) (signer k : Key) :
    log.check_propose s signer k ⦃ r => r = .Ok () ↔ ProposeOK s signer k ⦄ := by
  unfold log.check_propose ProposeOK
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · dsimp only at ho ⊢
      simp only [WP.spec_ok, reduceCtorEq, false_iff]
      rintro ⟨-, ⟨i, hi, -⟩, -⟩
      exact ho _ (List.getElem_mem hi.1) hi.2.1
    · dsimp only at ho ⊢
      obtain ⟨hx, hxk, hxb⟩ := ho
      step as ⟨ a1, ha1 ⟩
      step as ⟨ p, hp ⟩
      split
      swap
      · simp only [WP.spec_ok, reduceCtorEq, false_iff]
        rintro ⟨-, ⟨i, hi, hil, hper, -⟩, -⟩
        have := firstKey_unique hi ⟨hx, hxk, hxb⟩; subst this
        exact (‹¬ p = true› (hp.2 (by rw [ha1]; exact hper))).elim
      split
      · simp only [WP.spec_ok, reduceCtorEq, false_iff]
        rintro ⟨-, ⟨i, hi, hil, -, hadm⟩, -⟩
        have := firstKey_unique hi ⟨hx, hxk, hxb⟩; subst this
        rw [← ha1] at hadm; simp_all
      · step as ⟨ b0, hb0 ⟩
        split
        · simp only [WP.spec_ok, reduceCtorEq, false_iff]
          rintro ⟨-, -, h, -⟩; exact h (hb0.1 ‹_›)
        step as ⟨ c, hc ⟩
        simp only [Vec.deref_val] at hc
        split
        · simp only [WP.spec_ok, reduceCtorEq, false_iff]
          rintro ⟨-, -, -, h⟩; exact h (hc.1 ‹_›)
        · simp only [WP.spec_ok, true_iff]
          refine ⟨hb.1 ‹_›, ⟨x.val, ⟨hx, hxk, hxb⟩, hx, by rw [← ha1]; exact hp.1 ‹_›, ?_⟩,
            fun h => ‹¬ b0 = true› (hb0.2 h), fun h => ‹¬ c = true› (hc.2 h)⟩
          rw [← ha1]; simpa using ‹¬ a1.admin = true›
  · simp only [WP.spec_ok, reduceCtorEq, false_iff]
    rintro ⟨h, -⟩
    exact absurd (hb.2 h) ‹_›

@[step]
theorem log.check_approve_spec (s : log.Names) (signer k : Key) :
    log.check_approve s signer k ⦃ r => r = .Ok () ↔ ApproveOK s signer k ⦄ := by
  unfold log.check_approve ApproveOK
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · dsimp only at ho ⊢
      simp only [WP.spec_ok, reduceCtorEq, false_iff]
      rintro ⟨-, ⟨i, hi, -⟩, -⟩
      exact ho _ (List.getElem_mem hi.1) hi.2.1
    · dsimp only at ho ⊢
      obtain ⟨hx, hxk, hxb⟩ := ho
      step as ⟨ a1, ha1 ⟩
      split
      · simp only [WP.spec_ok, reduceCtorEq, false_iff]
        rintro ⟨-, ⟨i, hi, hil, hadm⟩, -⟩
        have := firstKey_unique hi ⟨hx, hxk, hxb⟩; subst this
        rw [← ha1] at hadm; simp_all
      · step as ⟨ b0, hb0 ⟩
        split
        · simp only [WP.spec_ok, reduceCtorEq, false_iff]
          rintro ⟨-, -, h, -⟩; exact h (hb0.1 ‹_›)
        step as ⟨ c, hc ⟩
        simp only [Vec.deref_val] at hc
        split
        · simp only [WP.spec_ok, true_iff]
          refine ⟨hb.1 ‹_›, ⟨x.val, ⟨hx, hxk, hxb⟩, hx, ?_⟩, fun h => ‹¬ b0 = true› (hb0.2 h),
            hc.1 ‹_›⟩
          rw [← ha1]; simpa using ‹¬ a1.admin = true›
        · simp only [WP.spec_ok, reduceCtorEq, false_iff]
          rintro ⟨-, -, -, h⟩; exact ‹¬ c = true› (hc.2 h)
  · simp only [WP.spec_ok, reduceCtorEq, false_iff]
    rintro ⟨h, -⟩
    exact absurd (hb.2 h) ‹_›

@[step]
theorem log.HEARTBEAT_GAP_spec : log.HEARTBEAT_GAP ⦃ r => r.val = day ⦄ := by
  unfold log.HEARTBEAT_GAP day
  step*

@[step]
theorem log.heartbeat_allowed_spec (a : log.Account) (t : U64) :
    log.heartbeat_allowed a t ⦃ r => r = .Ok () ↔ a.seen.val + day ≤ t.val ⦄ := by
  unfold log.heartbeat_allowed
  step as ⟨ g, hg ⟩
  simp only [lift, bind_ok]
  have h := U64.checked_add_bv_spec a.seen g
  split at h <;> rename_i heq <;> rw [heq] <;> simp only [bind_ok]
  · split
    · simp only [WP.spec_ok, reduceCtorEq, false_iff]; scalar_tac
    · simp only [WP.spec_ok, true_iff]; scalar_tac
  · simp only [WP.spec_ok, reduceCtorEq, false_iff]; have := t.hBounds; scalar_tac

@[step]
theorem log.check_heartbeat_spec (s : log.Names) (signer : Key) (t : U64) :
    log.check_heartbeat s signer t ⦃ r => r = .Ok () ↔ HeartbeatOK s signer t ⦄ := by
  unfold log.check_heartbeat HeartbeatOK
  step as ⟨ o, ho ⟩
  simp only [Vec.deref_val] at ho
  rcases o with _ | x
  · dsimp only at ho ⊢
    simp only [WP.spec_ok, reduceCtorEq, false_iff, not_exists, not_and]
    intro _ i hi
    exact absurd hi.2.1 (ho _ (List.getElem_mem hi.1))
  · dsimp only at ho ⊢
    obtain ⟨hx, hxk, hxb⟩ := ho
    step as ⟨ a1, ha1 ⟩
    step as ⟨ p, hp ⟩
    split
    swap
    · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and, not_exists]
      intro _ i hi hil hper
      have := firstKey_unique hi ⟨hx, hxk, hxb⟩; subst this
      exact (‹¬ p = true› (hp.2 (by rw [ha1]; exact hper))).elim
    step as ⟨ b0, hb0 ⟩
    split
    · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]
      intro h; exact absurd (hb0.1 ‹_›) h
    have hper : IsPerson s.accounts.val[x.val] := by rw [← ha1]; exact hp.1 ‹_›
    step as ⟨ r, hr ⟩
    rw [hr, ha1]
    constructor
    · intro h; exact ⟨fun h => ‹¬ b0 = true› (hb0.2 h), x.val, ⟨hx, hxk, hxb⟩, hx, hper, h⟩
    · rintro ⟨-, i, hi, hil, -, h⟩
      have := firstKey_unique hi ⟨hx, hxk, hxb⟩; subst this
      exact h

@[step]
theorem log.check_cancel_spec (s : log.Names) (signer k : Key) :
    log.check_cancel s signer k ⦃ r => r = .Ok () ↔ CancelOK s signer k ⦄ := by
  unfold log.check_cancel CancelOK
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ c, hc ⟩
    simp only [Vec.deref_val] at hc
    split
    · step as ⟨ o, ho ⟩
      simp only [Vec.deref_val] at ho
      rcases o with _ | x
      · dsimp only at ho ⊢
        simp only [WP.spec_ok, true_iff]; exact ⟨hb.1 ‹_›, hc.1 ‹_›, ho⟩
      · dsimp only at ho ⊢
        simp only [WP.spec_ok, reduceCtorEq, false_iff]
        obtain ⟨hx, hxk, -⟩ := ho
        rintro ⟨-, -, hno⟩
        exact hno _ (List.getElem_mem hx) hxk
    · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]
      exact fun _ h => absurd (hc.2 h) ‹_›
  · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]
    exact fun h => absurd (hb.2 h) ‹_›

@[step]
theorem log.check_demote_spec (s : log.Names) (signer k : Key) :
    log.check_demote s signer k ⦃ r => r = .Ok () ↔ DemoteOK s signer k ⦄ := by
  unfold log.check_demote DemoteOK
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · dsimp only at ho ⊢
      simp only [WP.spec_ok, reduceCtorEq, false_iff]
      rintro ⟨-, -, i, hi, -⟩
      exact ho _ (List.getElem_mem hi.1) hi.2.1
    · dsimp only at ho ⊢
      obtain ⟨hx, hxk, hxb⟩ := ho
      step as ⟨ b1, hb1 ⟩
      split
      · simp only [WP.spec_ok, reduceCtorEq, false_iff]
        rintro ⟨-, h, -⟩; exact h (hb1.1 ‹_›)
      · step as ⟨ a1, ha1 ⟩
        split
        · simp only [WP.spec_ok, true_iff]
          refine ⟨hb.1 ‹_›, fun h => ‹¬ b1 = true› (hb1.2 h), x.val, ⟨hx, hxk, hxb⟩, hx, ?_⟩
          rw [← ha1]; assumption
        · simp only [WP.spec_ok, reduceCtorEq, false_iff]
          rintro ⟨-, -, i, hi, hil, hadm⟩
          have := firstKey_unique hi ⟨hx, hxk, hxb⟩; subst this
          rw [← ha1] at hadm; simp_all
  · simp only [WP.spec_ok, reduceCtorEq, false_iff]
    rintro ⟨h, -⟩
    exact absurd (hb.2 h) ‹_›

@[step]
theorem log.check_remove_spec (s : log.Names) (signer k : Key) :
    log.check_remove s signer k ⦃ r => r = .Ok () ↔ RemoveOK s signer k ⦄ := by
  unfold log.check_remove RemoveOK
  step as ⟨ b, hb ⟩
  split
  · step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · dsimp only at ho ⊢
      simp only [bind_ok, ↓reduceIte, WP.spec_ok, reduceCtorEq, false_iff]
      rintro ⟨-, ⟨a, ha, hak⟩, -⟩
      exact ho a ha hak
    · dsimp only at ho ⊢
      obtain ⟨hx, hxk, -⟩ := ho
      have hacc : HasAccount s k := ⟨_, List.getElem_mem hx, hxk⟩
      simp only [bind_ok, Bool.false_eq_true, ↓reduceIte]
      step as ⟨ b2, hb2 ⟩
      split
      · simp only [WP.spec_ok, reduceCtorEq, false_iff]
        rintro ⟨-, -, h, -⟩; exact h (hb2.1 ‹_›)
      · step as ⟨ b3, hb3 ⟩
        split
        · simp only [WP.spec_ok, reduceCtorEq, false_iff]
          rintro ⟨-, -, -, h⟩; exact h (hb3.1 ‹_›)
        · simp only [WP.spec_ok, true_iff]
          exact ⟨hb.1 ‹_›, hacc, fun h => ‹¬ b2 = true› (hb2.2 h),
            fun h => ‹¬ b3 = true› (hb3.2 h)⟩
  · simp only [WP.spec_ok, reduceCtorEq, false_iff]
    rintro ⟨h, -⟩
    exact absurd (hb.2 h) ‹_›

@[step]
theorem log.key_in_log_spec (s : log.Names) (k : Key) :
    log.key_in_log s k ⦃ b => b = true ↔ KeyInLog s k ⦄ := by
  unfold log.key_in_log KeyInLog
  step as ⟨ b, hb ⟩
  split
  · simp only [WP.spec_ok, true_iff]; exact Or.inl (hb.1 ‹_›)
  · have h0 : ¬ s.owner = k := fun h => ‹¬ b = true› (hb.2 h)
    step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · dsimp only at ho ⊢
      simp only [bind_ok, ↓reduceIte]
      step as ⟨ c, hc ⟩
      simp only [Vec.deref_val] at hc
      split
      · simp only [WP.spec_ok, true_iff]; exact Or.inr (Or.inr (Or.inl (hc.1 ‹_›)))
      · step as ⟨ d, hd ⟩
        simp only [Vec.deref_val] at hd
        split
        · simp only [WP.spec_ok, true_iff]; exact Or.inr (Or.inr (Or.inr (Or.inl (hd.1 ‹_›))))
        · step as ⟨ e, he ⟩
          simp only [Vec.deref_val] at he
          rw [he]
          constructor
          · intro h; exact Or.inr (Or.inr (Or.inr (Or.inr h)))
          · rintro (h | ⟨a, ha, hak⟩ | h | h | h)
            · exact absurd h h0
            · exact absurd hak (ho a ha)
            · exact absurd (hc.2 h) ‹_›
            · exact absurd (hd.2 h) ‹_›
            · exact h
    · dsimp only at ho ⊢
      simp only [bind_ok, Bool.false_eq_true, ↓reduceIte, WP.spec_ok, true_iff]
      obtain ⟨hx, hxk, -⟩ := ho
      exact Or.inr (Or.inl ⟨_, List.getElem_mem hx, hxk⟩)

@[step]
theorem log.founded_loop_spec (v : Slice log.Account) (k : Key) (n i : Usize)
    (hi : i.val ≤ v.length) (hn : n.val = foundedBy (v.val.take i.val) k) :
    log.founded_loop v k n i ⦃ r => r.val = foundedBy v.val k ⦄ := by
  unfold log.founded_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have ht : v.val.take (i.val + 1) = v.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hle : foundedBy (v.val.take i.val) k ≤ i.val := by
      unfold foundedBy; exact (List.length_filter_le _ _).trans (by simp)
    cases hk : x.kind with
    | Person =>
      simp only []
      step as ⟨ i3, hi3 ⟩
      step
      all_goals first | scalar_tac |
        (rw [hi3, ht, hn]; simp [foundedBy, foundedOf, hk, List.filter_append])
    | Guest g =>
      simp only []
      step as ⟨ i3, hi3 ⟩
      step
      all_goals first | scalar_tac |
        (rw [hi3, ht, hn]; simp [foundedBy, foundedOf, hk, List.filter_append])
    | Organisation f =>
      simp only []
      step as ⟨ b, hb ⟩
      split
      · have hfk : f = k := hb.1 ‹_›
        step as ⟨ n1, hn1 ⟩
        step as ⟨ i3, hi3 ⟩
        step
        all_goals first | scalar_tac |
          (rw [hi3, ht, hn1, hn]; simp [foundedBy, foundedOf, hk, hfk, List.filter_append])
      · have hfk : ¬ f = k := fun h => ‹¬ b = true› (hb.2 h)
        step as ⟨ i3, hi3 ⟩
        step
        all_goals first | scalar_tac |
          (rw [hi3, ht, hn]; simp [foundedBy, foundedOf, hk, hfk, List.filter_append])
  · rw [WP.spec_ok, hn]
    have : v.val.take i.val = v.val := by simp; scalar_tac
    rw [this]
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem log.founded_spec (v : Slice log.Account) (k : Key) :
    log.founded v k ⦃ r => r.val = foundedBy v.val k ⦄ := by
  unfold log.founded
  exact log.founded_loop_spec v k 0#usize 0#usize (by simp) (by simp [foundedBy])

@[step]
theorem log.check_found_spec (s : log.Names) (signer : Key) (n : username.Name) (org : Key) :
    log.check_found s signer n org ⦃ r => r = .Ok () ↔ FoundOK s signer n org ⦄ := by
  unfold log.check_found FoundOK
  step as ⟨ m, hm ⟩
  split
  · step as ⟨ s1, hs1 ⟩
    step as ⟨ b, hb ⟩
    have hbv : bv s1 = nameBytes n := by simp [bv, nameBytes, hs1]
    rw [hbv] at hb
    split
    · step as ⟨ b2, hb2 ⟩
      split
      · simp only [WP.spec_ok, reduceCtorEq, false_iff]
        rintro ⟨-, -, h, -⟩; exact h (hb2.1 ‹_›)
      · step as ⟨ o, ho ⟩
        simp only [Vec.deref_val, hs1] at ho
        rcases o with _ | y
        · dsimp only at ho ⊢
          simp only [bind_ok, ↓reduceIte]
          step as ⟨ c, hc ⟩
          simp only [Vec.deref_val] at hc
          simp only [log.MAX_FOUNDED]
          split
          · simp only [WP.spec_ok, reduceCtorEq, false_iff]
            rintro ⟨-, -, -, -, h⟩; scalar_tac
          · simp only [WP.spec_ok, true_iff]
            exact ⟨hm.1 ‹_›, hb.1 ‹_›, fun h => ‹¬ b2 = true› (hb2.2 h), ho, by scalar_tac⟩
        · dsimp only at ho ⊢
          simp only [bind_ok, Bool.false_eq_true, ↓reduceIte, WP.spec_ok, reduceCtorEq, false_iff]
          obtain ⟨hy, hh⟩ := ho
          rintro ⟨-, -, -, hall, -⟩
          have hy' : y.val < s.accounts.val.length := by simpa using hy
          exact hall _ (List.getElem_mem hy') (by simpa using hh)
    · simp only [WP.spec_ok, reduceCtorEq, false_iff]
      rintro ⟨-, h, -⟩; exact absurd (hb.2 h) ‹_›
  · step as ⟨ b1, hb1 ⟩
    split <;> simp only [WP.spec_ok, reduceCtorEq, false_iff] <;>
      exact fun h => ‹¬ m = true› (hm.2 h.1)

@[step]
theorem log.check_invite_guest_spec (s : log.Names) (signer k : Key) (t : U64) :
    log.check_invite_guest s signer k t ⦃ r => r = .Ok () ↔ InviteGuestOK s signer k t ⦄ := by
  unfold log.check_invite_guest InviteGuestOK
  step as ⟨ m, hm ⟩
  split
  · have hmem := hm.1 ‹_›
    step as ⟨ b1, hb1 ⟩
    split
    · simp only [WP.spec_ok, reduceCtorEq, false_iff]
      rintro ⟨-, h, -⟩; exact h (hb1.1 ‹_›)
    · step as ⟨ g, hg ⟩
      simp only [log.MAX_GUESTS]
      split
      · simp only [WP.spec_ok, reduceCtorEq, false_iff]
        rintro ⟨-, -, h, -⟩; scalar_tac
      · step as ⟨ o, ho ⟩
        step as ⟨ d, hd ⟩
        simp only [Vec.deref_val] at ho
        split
        · simp only [WP.spec_ok, reduceCtorEq, false_iff]
          rintro ⟨-, -, -, h, -⟩; scalar_tac
        · step as ⟨ r, hr ⟩
          split
          · simp only [WP.spec_ok, reduceCtorEq, false_iff]
            rintro ⟨-, -, -, -, h, -⟩; scalar_tac
          · step as ⟨ d2, hd2 ⟩
            split
            · simp only [WP.spec_ok, reduceCtorEq, false_iff]
              rintro ⟨-, -, -, -, -, h⟩; scalar_tac
            · simp only [WP.spec_ok, true_iff]
              exact ⟨hmem, fun h => ‹¬ b1 = true› (hb1.2 h), by scalar_tac, by scalar_tac,
                by scalar_tac, by scalar_tac⟩
  · have hnm : ¬ Member s signer := fun h => ‹¬ m = true› (hm.2 h)
    step as ⟨ b0, hb0 ⟩
    split <;> simp only [WP.spec_ok, reduceCtorEq, false_iff] <;>
      exact fun ⟨h1, _⟩ => hnm h1

@[step]
theorem log.check_close_spec (s : log.Names) (signer : Key) :
    log.check_close s signer ⦃ r => r = .Ok () ↔ CloseOK s signer ⦄ := by
  unfold log.check_close CloseOK
  step as ⟨ b, hb ⟩
  split
  · simp only [WP.spec_ok, reduceCtorEq, false_iff]
    rintro ⟨h, -⟩; exact h (hb.1 ‹_›)
  · step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · dsimp only at ho ⊢
      simp only [WP.spec_ok, reduceCtorEq, false_iff]
      rintro ⟨-, -, i, hi, -⟩
      exact ho _ (List.getElem_mem hi.1) hi.2.1
    · dsimp only at ho ⊢
      obtain ⟨hx, hxk, hxb⟩ := ho
      step as ⟨ a1, ha1 ⟩
      step as ⟨ p, hp ⟩
      split
      · step as ⟨ b2, hb2 ⟩
        split
        · simp only [WP.spec_ok, reduceCtorEq, false_iff]
          rintro ⟨-, h, -⟩; exact h (hb2.1 ‹_›)
        · simp only [WP.spec_ok, true_iff]
          exact ⟨fun h => ‹¬ b = true› (hb.2 h), fun h => ‹¬ b2 = true› (hb2.2 h), x.val,
            ⟨hx, hxk, hxb⟩, hx, by rw [← ha1]; exact hp.1 ‹_›⟩
      · simp only [WP.spec_ok, reduceCtorEq, false_iff]
        rintro ⟨-, -, i, hi, hil, hg⟩
        have := firstKey_unique hi ⟨hx, hxk, hxb⟩; subst this
        exact ‹¬ p = true› (hp.2 (by rw [ha1]; exact hg))

/-- `check`: `Ok` exactly when the entry is fresh and its action's rules hold (given that no
two accounts hold one name, which `apply` keeps); an old sequence number is `Replayed`. -/
@[step]
theorem log.check_spec (s : log.Names) (e : log.Entry) (hu : UniqueNames s) :
    log.check s e ⦃ r => (r = .Ok () ↔ Allowed s e) ∧
      (e.seq.val ≤ (lastOf s.counters.val e.signer).val → r = .Err .Replayed) ⦄ := by
  unfold log.check Allowed Fresh ActionOK
  step as ⟨ i, hi ⟩
  simp only [Vec.deref_val] at hi
  split
  · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]
    refine ⟨?_, ?_⟩ <;> (try trivial) <;> (try (intro; rfl)) <;> intro h <;> scalar_tac
  · split
    · simp only [WP.spec_ok, reduceCtorEq, false_iff, not_and]
      refine ⟨?_, ?_⟩ <;> (try trivial) <;> intro h <;> scalar_tac
    · have hf : (lastOf s.counters.val e.signer).val < e.seq.val ∧ s.now.val ≤ e.at.val := by
        scalar_tac
      have hnr : ¬ e.seq.val ≤ (lastOf s.counters.val e.signer).val := by scalar_tac
      split <;> rename_i heq <;> simp only [heq] <;> step as ⟨ r, hr ⟩ <;>
        exact ⟨by rw [hr]; exact ⟨fun h => ⟨hf.1, hf.2, h⟩, fun h => h.2.2⟩, fun h => absurd h hnr⟩

/-- A new entry's name meets today's rule (`log::fresh`). -/
def FreshEntry (e : log.Entry) : Prop :=
  match e.action with
  | .Claim n => Accounts.ValidName (nameBytes n)
  | .Rename n => Accounts.ValidName (nameBytes n)
  | .Found n _ => Accounts.ValidName (nameBytes n)
  | _ => True

@[step]
theorem log.fresh_spec (e : log.Entry) :
    log.fresh e ⦃ r => r = .Ok () ↔ FreshEntry e ⦄ := by
  unfold log.fresh FreshEntry
  split <;> rename_i heq <;> simp only [heq]
  all_goals first
    | (simp only [WP.spec_ok])
    | (step with username.Name.impl.bytes_spec as ⟨ b, hb ⟩
       step with username.valid_spec as ⟨ v, hv ⟩
       have hbv : bv b = nameBytes ‹username.Name› := by simp [bv, nameBytes, hb]
       rw [hbv] at hv
       split
       · rw [WP.spec_ok]; simp only [true_iff]; exact hv.1 ‹_›
       · rw [WP.spec_ok]; simp only [reduceCtorEq, false_iff]
         exact fun h => ‹¬ v = true› (hv.2 h))

/-- `log::fresh_at`: records before the cutover (index 3) need only stand; every later record
meets today's rule, on replay as when it was added. -/
@[step]
theorem log.fresh_at_spec (e : log.Entry) (index : U64) :
    log.fresh_at e index ⦃ r => r = .Ok () ↔ (index.val < 3 ∨ FreshEntry e) ⦄ := by
  unfold log.fresh_at
  simp only [log.RULE_CUTOVER]
  split
  · rw [WP.spec_ok]; simp only [true_iff]; left; scalar_tac
  · step as ⟨ r, hr ⟩
    rw [hr]
    constructor
    · exact Or.inr
    · rintro (h | h)
      · scalar_tac
      · exact h

end AccountsCore
