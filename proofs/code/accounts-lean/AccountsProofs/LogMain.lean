import AccountsProofs.LogInv
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace AccountsCore

/-- Item 1 for the code: `apply` keeps no two accounts holding one name (and the rest of
`NamesInv`), whatever entry arrives. -/
theorem log.apply_inv (s : log.Names) (e : log.Entry) (hi : NamesInv s) (hc : Caps s) :
    log.apply s e ⦃ p => NamesInv p.2 ⦄ := by
  apply WP.spec_mono (log.apply_spec s e hi.unique hc)
  rintro ⟨r, s2⟩ ⟨hok, hno, -, heff⟩
  dsimp only at hok hno heff ⊢
  by_cases h : r = .Ok ()
  · obtain ⟨s1, he, -, -, hacc, -, hreq, -, hown, hrem, -⟩ := heff h
    have := effect_inv hi (hok.1 h) he
    refine ⟨by simpa [hacc] using this.1, by simpa [hreq] using this.2.1, ?_⟩
    have h3 := this.2.2
    simp only [RemInv, HasAccount] at h3 ⊢
    rw [hrem, hown, hacc]; exact h3
  · rw [hno h]; exact hi

/-- Item 3, replays: an entry whose sequence number is not above its signer's last is
refused and changes nothing. -/
theorem log.apply_replayed (s : log.Names) (e : log.Entry) (hi : NamesInv s) (hc : Caps s)
    (hold : e.seq.val ≤ (lastOf s.counters.val e.signer).val) :
    log.apply s e ⦃ p => p.1 = .Err .Replayed ∧ p.2 = s ⦄ := by
  apply WP.spec_mono (log.apply_spec s e hi.unique hc)
  rintro ⟨r, s2⟩ ⟨-, hno, hrep, -⟩
  dsimp only at hno hrep ⊢
  have := hrep hold
  exact ⟨this, hno (by rw [this]; simp)⟩

/-- After an entry is applied its sequence number is its signer's last, so the same entry
(or any older one) is refused from then on. -/
theorem log.apply_records_seq (s : log.Names) (e : log.Entry) (hi : NamesInv s) (hc : Caps s) :
    log.apply s e ⦃ p => p.1 = .Ok () → lastOf p.2.counters.val e.signer = e.seq ⦄ := by
  apply WP.spec_mono (log.apply_spec s e hi.unique hc)
  rintro ⟨r, s2⟩ ⟨-, -, -, heff⟩ h
  dsimp only at heff h ⊢
  obtain ⟨s1, -, -, hc2, -⟩ := heff h
  rw [hc2]; exact lastOf_setSeq_self _ _ _

/-- What an applied entry does to the accounts that were there: keys stay; names change only
by the signer's own Rename (removal never frees a name); an admin flag becomes true only by
the owner's ApproveAdmin of that account, and false only by an admin's Demote or Remove of
that account, which is never the owner's; `seen` only by the signer's Heartbeat. -/
def Frame (s : log.Names) (e : log.Entry) (l : List log.Account) : Prop :=
  ∀ j (hj : j < s.accounts.val.length), ∃ hj' : j < l.length,
    l[j].key = s.accounts.val[j].key ∧
    ((l[j].name ≠ s.accounts.val[j].name ∨ l[j].old ≠ s.accounts.val[j].old) →
      s.accounts.val[j].key = e.signer ∧ ∃ n, e.action = .Rename n) ∧
    (l[j].admin = true → s.accounts.val[j].admin = false →
      e.signer = s.owner ∧ e.action = .ApproveAdmin s.accounts.val[j].key) ∧
    (l[j].admin = false → s.accounts.val[j].admin = true →
      IsAdmin s e.signer ∧ s.accounts.val[j].key ≠ s.owner ∧
      (e.action = .Demote s.accounts.val[j].key ∨ e.action = .Remove s.accounts.val[j].key)) ∧
    (l[j].seen ≠ s.accounts.val[j].seen →
      s.accounts.val[j].key = e.signer ∧ e.action = .Heartbeat)

theorem frame_same (s : log.Names) (e : log.Entry) : Frame s e s.accounts.val := by
  intro j hj
  exact ⟨hj, rfl, by simp, fun h1 h2 => by simp_all, fun h1 h2 => by simp_all, by simp⟩

theorem frame_memberAt {s : log.Names} {e : log.Entry} {k : Key} {l : List log.Account}
    (hm : MemberAt s.accounts.val l k) (hadm : IsAdmin s e.signer) (hown : s.owner ≠ k)
    (hact : e.action = .Demote k ∨ e.action = .Remove k) : Frame s e l := by
  rcases hm with ⟨-, rfl⟩ | ⟨i, hf, hil, rfl⟩
  · exact frame_same s e
  · intro j hj
    refine ⟨by simp; omega, ?_⟩
    simp only [List.getElem_set]
    split
    · subst_vars
      have hk := hf.2.1
      refine ⟨rfl, by simp, by simp, fun _ _ => ⟨hadm, ?_, ?_⟩, by simp⟩
      · rw [hk]; exact Ne.symm hown
      · rw [hk]; exact hact
    · exact ⟨rfl, by simp, fun h1 h2 => by simp_all, fun h1 h2 => by simp_all, by simp⟩

theorem effect_frame {s s1 : log.Names} {e : log.Entry} (ha : Allowed s e)
    (he : EffectPost s e s1) : Frame s e s1.accounts.val := by
  obtain ⟨-, hok⟩ := ha
  unfold ActionOK at hok
  unfold EffectPost at he
  have same : ∀ (l : List log.Account), l = s.accounts.val → Frame s e l := by
    rintro l rfl; exact frame_same s e
  split at he <;> rename_i heq <;> rw [heq] at hok <;> dsimp only at hok
  · obtain ⟨v, w, g, rfl, hv, -⟩ := he
    intro j hj
    refine ⟨by simp [hv]; omega, ?_⟩
    simp only [hv, List.getElem_append_left hj]
    exact ⟨by simp, by simp, fun h1 h2 => by simp_all, fun h1 h2 => by simp_all, by simp⟩
  · rcases he with ⟨-, rfl⟩ | ⟨i, hf, v, rfl, hr⟩
    · exact same _ rfl
    · obtain ⟨hl, hil, hsame, hk, -, -, hadm, -, hseen⟩ := hr
      intro j hj
      refine ⟨by simp; omega, ?_⟩
      by_cases hji : j = i
      · subst hji
        exact ⟨hk, fun _ => ⟨hf.2.1, _, heq⟩, fun h1 h2 => by simp_all, fun h1 h2 => by simp_all,
          fun h => absurd hseen h⟩
      · simp only [hsame j hj hji]
        exact ⟨by simp, by simp, fun h1 h2 => by simp_all, fun h1 h2 => by simp_all, by simp⟩
  · obtain ⟨v, w, rfl, -⟩ := he; exact same _ rfl
  · obtain ⟨w, rfl, -⟩ := he; exact same _ rfl
  · obtain ⟨v, rfl, -⟩ := he; exact same _ rfl
  · rcases he with ⟨-, rfl⟩ | ⟨i, hf, v, rfl, hil, hv⟩
    · exact same _ rfl
    · intro j hj
      refine ⟨by simp [hv]; omega, ?_⟩
      simp only [hv, List.getElem_set]
      split
      · subst_vars
        have hk := hf.2.1
        exact ⟨rfl, by simp, fun _ _ => ⟨hok.1.symm, by rw [hk]; exact heq⟩, by simp, by simp⟩
      · exact ⟨rfl, by simp, fun h1 h2 => by simp_all, fun h1 h2 => by simp_all, by simp⟩
  · obtain ⟨w, rfl, -⟩ := he; exact same _ rfl
  · rcases he with ⟨-, rfl⟩ | ⟨i, hf, v, rfl, hil, hv⟩
    · exact same _ rfl
    · intro j hj
      refine ⟨by simp [hv]; omega, ?_⟩
      simp only [hv, List.getElem_set]
      split
      · subst_vars
        exact ⟨rfl, by simp, fun h1 h2 => by simp_all, fun h1 h2 => by simp_all,
          fun _ => ⟨hf.2.1, heq⟩⟩
      · exact ⟨rfl, by simp, fun h1 h2 => by simp_all, fun h1 h2 => by simp_all, by simp⟩
  · obtain ⟨v, g, rfl, -⟩ := he; exact same _ rfl
  · obtain ⟨v, w, rfl, hm, -⟩ := he
    exact frame_memberAt hm hok.1 hok.2.1 (Or.inl heq)
  · obtain ⟨v, w, u, x, g, rfl, hm, -⟩ := he
    exact frame_memberAt hm hok.1 hok.2.2.1 (Or.inr heq)
  · obtain ⟨v, rfl, hv⟩ := he
    intro j hj
    refine ⟨by simp [hv]; omega, ?_⟩
    simp only [hv, List.getElem_append_left hj]
    exact ⟨by simp, by simp, fun h1 h2 => by simp_all, fun h1 h2 => by simp_all, by simp⟩
  · obtain ⟨v, g, rfl, -⟩ := he; exact same _ rfl
  · obtain ⟨u, rfl, -⟩ := he; exact same _ rfl

/-- Item 3 for the code: an applied entry changes the names of no account but its signer's
(by its Rename), makes an admin only by the owner's approval, and makes an admin a member only
by an admin's Demote or Remove of that account, never the owner's. -/
theorem log.apply_own_key (s : log.Names) (e : log.Entry) (hi : NamesInv s) (hc : Caps s) :
    log.apply s e ⦃ p => Frame s e p.2.accounts.val ⦄ := by
  apply WP.spec_mono (log.apply_spec s e hi.unique hc)
  rintro ⟨r, s2⟩ ⟨hok, hno, -, heff⟩
  dsimp only at hok hno heff ⊢
  by_cases h : r = .Ok ()
  · obtain ⟨s1, he, -, -, hacc, -⟩ := heff h
    rw [hacc]; exact effect_frame (hok.1 h) he
  · rw [hno h]; exact frame_same s e

theorem effectPost_owner {s s1 : log.Names} {e : log.Entry} (he : EffectPost s e s1) :
    s1.owner = s.owner ∨ (s.accounts.val = [] ∧ s1.owner = e.signer) := by
  unfold EffectPost at he
  split at he
  · obtain ⟨_, _, _, rfl, _⟩ := he
    unfold claimOwner; by_cases h0 : s.accounts.val = [] <;> simp [h0]
  all_goals first
    | (rcases he with ⟨_, rfl⟩ | ⟨_, _, _, rfl, _⟩ <;> simp; done)
    | (obtain ⟨_, _, _, _, _, rfl, _⟩ := he; simp; done)
    | (obtain ⟨_, _, rfl, _⟩ := he; simp; done)
    | (obtain ⟨_, _, _, rfl, _⟩ := he; simp; done)
    | (obtain ⟨_, rfl, _⟩ := he; simp; done)

theorem effectPost_first_claim {s s1 : log.Names} {e : log.Entry} {n : username.Name}
    (he : EffectPost s e s1) (hc : e.action = .Claim n) (h0 : s.accounts.val = []) :
    s1.owner = e.signer ∧ s1.invited.val = [] := by
  unfold EffectPost at he
  rw [hc] at he
  obtain ⟨_, w, _, rfl, _, hw, -⟩ := he
  exact ⟨by simp [claimOwner, h0], by simpa [keptInvites, h0] using hw⟩

/-- The fleet's owner moves once: at the first claim, to the first account; never after. -/
theorem log.apply_owner (s : log.Names) (e : log.Entry) (hi : NamesInv s) (hc : Caps s) :
    log.apply s e ⦃ p => p.2.owner = s.owner ∨ (s.accounts.val = [] ∧ p.2.owner = e.signer) ⦄ := by
  apply WP.spec_mono (log.apply_spec s e hi.unique hc)
  rintro ⟨r, s2⟩ ⟨-, hno, -, heff⟩
  dsimp only at hno heff ⊢
  by_cases h : r = .Ok ()
  · obtain ⟨s1, he, -, -, -, -, -, -, ho, -⟩ := heff h
    rw [ho]; exact effectPost_owner he
  · rw [hno h]; exact Or.inl rfl

/-- First invites: before any account at most the newest is open (an invite there leaves only
its own key invited), and the first claim leaves none, so no fleet-signed invite outlives the
first account. -/
theorem log.apply_first_invites (s : log.Names) (e : log.Entry) (hi : NamesInv s) (hc : Caps s)
    (h0 : s.accounts.val = []) :
    log.apply s e ⦃ p => p.1 = .Ok () →
      (∀ k, e.action = .Invite k → p.2.invited.val = [k]) ∧
      (∀ n, e.action = .Claim n → p.2.owner = e.signer ∧ p.2.invited.val = []) ⦄ := by
  apply WP.spec_mono (log.apply_spec s e hi.unique hc)
  rintro ⟨r, s2⟩ ⟨-, -, -, heff⟩ h
  dsimp only at heff h ⊢
  obtain ⟨s1, he, -, -, -, hinv, -, -, ho, -⟩ := heff h
  refine ⟨fun k hk => ?_, fun n hn => ?_⟩
  · unfold EffectPost at he; rw [hk] at he
    obtain ⟨v, w, rfl, hv, -⟩ := he
    rw [hinv]; simpa [keptInvites, h0] using hv
  · obtain ⟨h1, h2⟩ := effectPost_first_claim he hn h0
    exact ⟨ho.trans h1, by rw [hinv]; exact h2⟩

/-- Every list of the state no longer than `n`. -/
def Sizes (s : log.Names) (n : ℕ) : Prop :=
  s.accounts.val.length ≤ n ∧ s.invited.val.length ≤ n ∧ s.requests.val.length ≤ n ∧
    s.proposed.val.length ≤ n ∧ s.counters.val.length ≤ n ∧ s.removed.val.length ≤ n

theorem effect_sizes {s s1 : log.Names} {e : log.Entry} {n : ℕ} (hs : Sizes s n)
    (he : EffectPost s e s1) : Sizes s1 (n + 1) := by
  obtain ⟨h1, h2, h3, h4, h5, h6⟩ := hs
  unfold EffectPost at he
  have flen : ∀ {α : Type} (l : List α) (p : α → Bool), (l.filter p).length ≤ l.length :=
    fun l p => List.length_filter_le _ _
  have mlen : ∀ {l l' : List log.Account} {k : Key}, MemberAt l l' k → l'.length = l.length := by
    rintro l l' k (⟨-, rfl⟩ | ⟨i, -, -, rfl⟩) <;> simp
  split at he
  · obtain ⟨v, w, g, rfl, hv, hw, -⟩ := he
    have := keptInvites_length_le s
    exact ⟨by simp [hv]; omega, by simp [hw]; omega, by simp; omega, by simp; omega, by simp; omega,
      by simp; omega⟩
  · rcases he with ⟨-, rfl⟩ | ⟨i, -, v, rfl, hr⟩
    · exact ⟨by omega, by omega, by omega, by omega, by omega, by omega⟩
    · obtain ⟨hl, -⟩ := hr
      exact ⟨by simp [hl]; omega, by simp; omega, by simp; omega, by simp; omega, by simp; omega,
        by simp; omega⟩
  · obtain ⟨v, w, rfl, hv, hw⟩ := he
    have := keptInvites_length_le s
    refine ⟨by simp; omega, by simp [hv]; omega, ?_, by simp; omega, by simp; omega, by simp; omega⟩
    show w.val.length ≤ n + 1; rw [hw]; exact (flen _ _).trans (by omega)
  · obtain ⟨w, rfl, hw⟩ := he
    exact ⟨by simp; omega, by simp; omega, by simp [hw]; omega, by simp; omega, by simp; omega,
      by simp; omega⟩
  · obtain ⟨v, rfl, hv⟩ := he
    exact ⟨by simp; omega, by simp; omega, by simp; omega, by simp [hv]; omega, by simp; omega,
      by simp; omega⟩
  · rcases he with ⟨-, rfl⟩ | ⟨i, -, v, rfl, hil, hv⟩
    · exact ⟨by omega, by omega, by omega, by omega, by omega, by omega⟩
    · exact ⟨by simp [hv]; omega, by simp; omega, by simp; omega, by simp; omega, by simp; omega,
        by simp; omega⟩
  · obtain ⟨w, rfl, hw⟩ := he
    refine ⟨by simp; omega, by simp; omega, ?_, by simp; omega, by simp; omega, by simp; omega⟩
    show w.val.length ≤ n + 1; rw [hw]; exact (flen _ _).trans (by omega)
  · rcases he with ⟨-, rfl⟩ | ⟨i, -, v, rfl, hil, hv⟩
    · exact ⟨by omega, by omega, by omega, by omega, by omega, by omega⟩
    · exact ⟨by simp [hv]; omega, by simp; omega, by simp; omega, by simp; omega, by simp; omega,
        by simp; omega⟩
  · obtain ⟨v, g, rfl, hv, -⟩ := he
    refine ⟨by simp; omega, ?_, by simp; omega, by simp; omega, by simp; omega, by simp; omega⟩
    show v.val.length ≤ n + 1; rw [hv]; exact (flen _ _).trans (by omega)
  · obtain ⟨v, w, rfl, hm, hw⟩ := he
    refine ⟨?_, by simp; omega, by simp; omega, ?_, by simp; omega, by simp; omega⟩
    · show v.val.length ≤ n + 1; rw [mlen hm]; omega
    · show w.val.length ≤ n + 1; rw [hw]; exact (flen _ _).trans (by omega)
  · obtain ⟨v, w, u, x, g, rfl, hm, hw, hu, hx, -⟩ := he
    refine ⟨?_, ?_, by simp; omega, ?_, by simp; omega, ?_⟩
    · show v.val.length ≤ n + 1; rw [mlen hm]; omega
    · show x.val.length ≤ n + 1; rw [hx]; exact (flen _ _).trans (by omega)
    · show w.val.length ≤ n + 1; rw [hw]; exact (flen _ _).trans (by omega)
    · show u.val.length ≤ n + 1; rw [hu]; simp; omega
  · obtain ⟨v, rfl, hv⟩ := he
    exact ⟨by simp [hv]; omega, by simp; omega, by simp; omega, by simp; omega, by simp; omega,
      by simp; omega⟩
  · obtain ⟨v, g, rfl, hv, -⟩ := he
    exact ⟨by simp; omega, by simp [hv]; omega, by simp; omega, by simp; omega, by simp; omega,
      by simp; omega⟩
  · obtain ⟨u, rfl, hu⟩ := he
    exact ⟨by simp; omega, by simp; omega, by simp; omega, by simp; omega, by simp; omega,
      by simp [hu]; omega⟩

/-- The guest invites grow by at most one an entry. -/
theorem effect_gsizes {s s1 : log.Names} {e : log.Entry} {n : ℕ}
    (hs : s.guest_invites.val.length ≤ n) (he : EffectPost s e s1) :
    s1.guest_invites.val.length ≤ n + 1 := by
  unfold EffectPost at he
  have flen : ∀ {α : Type} (l : List α) (p : α → Bool), (l.filter p).length ≤ l.length :=
    fun l p => List.length_filter_le _ _
  split at he <;> first
    | (obtain ⟨v, w, g, rfl, -, -, hg⟩ := he
       show g.val.length ≤ n + 1; rw [hg]; exact (flen _ _).trans (by omega); done)
    | (obtain ⟨v, w, u, x, g, rfl, -, -, -, -, hg⟩ := he
       show g.val.length ≤ n + 1; rw [hg]; exact (flen _ _).trans (by omega); done)
    | (obtain ⟨v, g, rfl, -, u, hg⟩ := he
       show g.val.length ≤ n + 1; rw [hg]; simp; omega; done)
    | (obtain ⟨v, g, rfl, -, hg⟩ := he
       show g.val.length ≤ n + 1; rw [hg]; exact (flen _ _).trans (by omega); done)
    | (rcases he with ⟨-, rfl⟩ | ⟨_, _, _, rfl, _⟩ <;> exact Nat.le_succ_of_le hs; done)
    | (obtain ⟨_, _, rfl, _⟩ := he; exact Nat.le_succ_of_le hs; done)
    | (obtain ⟨_, rfl, _⟩ := he; exact Nat.le_succ_of_le hs; done)

theorem caps_of {s : log.Names} {n : ℕ} (hi : NamesInv s) (hs : Sizes s n)
    (hg : s.guest_invites.val.length ≤ n) (hn : n < Usize.max) : Caps s := by
  obtain ⟨h1, h2, h3, h4, h5, h6⟩ := hs
  refine ⟨by omega, by omega, by omega, by omega, by omega, by omega, by omega, fun a ha => ?_⟩
  have := (hi.1.2 a ha).2
  have : (5 : ℕ) < Usize.max := by scalar_tac
  omega

@[step]
theorem log.replay_loop_spec (es : Slice log.Entry) (s : log.Names) (i : Usize)
    (hi : i.val ≤ es.length) (hinv : NamesInv s) (hs : Sizes s i.val)
    (hg : s.guest_invites.val.length ≤ i.val) :
    log.replay_loop es s i ⦃ r => ∀ st, r = .Ok st → NamesInv st ⦄ := by
  unfold log.replay_loop
  simp only []
  split
  · step as ⟨ e, he ⟩
    have hc : Caps s := caps_of hinv hs hg (by scalar_tac)
    have hsp := log.apply_spec s e hinv.unique hc
    have hinv2 := log.apply_inv s e hinv hc
    have hb : log.apply s e ⦃ p => (p.1 = .Ok () ↔ Allowed s e) ∧ NamesInv p.2 ∧
        Sizes p.2 (i.val + 1) ∧ p.2.guest_invites.val.length ≤ i.val + 1 ⦄ := by
      apply WP.spec_mono (WP.spec_and hsp hinv2)
      rintro ⟨r, s2⟩ ⟨⟨hok, hno, -, heff⟩, hin⟩
      dsimp only at hok hno heff hin ⊢
      refine ⟨hok, hin, ?_⟩
      by_cases h : r = .Ok ()
      · obtain ⟨s1, he1, -, hc2, hacc, hinv', hreq, hprop, -, hrem, hgi⟩ := heff h
        have := effect_sizes hs he1
        refine ⟨⟨by rw [hacc]; exact this.1, by rw [hinv']; exact this.2.1,
          by rw [hreq]; exact this.2.2.1, by rw [hprop]; exact this.2.2.2.1, ?_,
          by rw [hrem]; exact this.2.2.2.2.2⟩, by rw [hgi]; exact effect_gsizes hg he1⟩
        show s2.counters.val.length ≤ i.val + 1
        rw [hc2]
        have := setSeq_length e.signer e.seq s.counters.val
        have := hs.2.2.2.2.1; omega
      · rw [hno h]; obtain ⟨h1, h2, h3, h4, h5, h6⟩ := hs
        exact ⟨⟨by omega, by omega, by omega, by omega, by omega, by omega⟩, by omega⟩
    step with hb as ⟨ r, s1, hok, hin1, hs1, hg1 ⟩
    rcases r with ⟨⟩ | x
    · dsimp only
      step as ⟨ i2, hi2 ⟩
      step with log.replay_loop_spec es s1 i2 (by scalar_tac) hin1 (by rw [hi2]; exact hs1)
        (by rw [hi2]; exact hg1) as ⟨ r2, hr2 ⟩
      exact hr2 _ ‹_›
    · dsimp only; rw [WP.spec_ok]; intro st h; cases h
  · rw [WP.spec_ok]; intro st h; cases h; exact hinv
termination_by es.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- A client's check of the whole log: if every entry applies, the state it builds has no two
accounts holding one name (and the rest of `NamesInv`). No hypothesis: replay never panics. -/
theorem log.replay_spec (o : Key) (es : Slice log.Entry) :
    log.replay o es ⦃ r => ∀ st, r = .Ok st → NamesInv st ⦄ := by
  unfold log.replay
  step as ⟨ s, h1, h2, h3, h4, h5, h6, h7, h8, h9⟩
  have hinv : NamesInv s := ⟨by rw [accInv_iff, h2]; simp, by intro k; simp [openBy, h4],
    by intro k hk; rw [h8] at hk; simp at hk⟩
  have hsz : Sizes s (0#usize : Usize).val := by simp [Sizes, h2, h3, h4, h5, h6, h8]
  exact log.replay_loop_spec es s 0#usize (by simp) hinv hsz (by simp [h9])

/-! Demote and Remove. -/

/-- The owner is never demoted or removed: a Demote or Remove of the owner's key is refused and
changes nothing. -/
theorem log.apply_owner_kept (s : log.Names) (e : log.Entry) (hi : NamesInv s) (hc : Caps s)
    (h : e.action = .Demote s.owner ∨ e.action = .Remove s.owner) :
    log.apply s e ⦃ p => p.1 ≠ .Ok () ∧ p.2 = s ⦄ := by
  apply WP.spec_mono (log.apply_spec s e hi.unique hc)
  rintro ⟨r, s2⟩ ⟨hok, hno, -, -⟩
  dsimp only at hok hno ⊢
  have hr : r ≠ .Ok () := by
    intro h0
    obtain ⟨-, ha⟩ := hok.1 h0
    unfold ActionOK at ha
    rcases h with h | h <;> simp only [h] at ha
    · exact ha.2.1 rfl
    · exact ha.2.2.1 rfl
  exact ⟨hr, hno hr⟩

/-- Whatever entry arrives, the owner is not on the removed list after it, and the owner's
account, once an admin, stays one. -/
theorem log.apply_owner_stays (s : log.Names) (e : log.Entry) (hi : NamesInv s) (hc : Caps s) :
    log.apply s e ⦃ p => p.2.owner ∉ p.2.removed.val ∧
      ∀ j (hj : j < s.accounts.val.length), s.accounts.val[j].key = s.owner →
        s.accounts.val[j].admin = true →
        ∃ hj' : j < p.2.accounts.val.length, p.2.accounts.val[j].admin = true ⦄ := by
  apply WP.spec_mono (WP.spec_and (log.apply_inv s e hi hc) (log.apply_own_key s e hi hc))
  rintro ⟨r, s2⟩ ⟨hin, hfr⟩
  dsimp only at hin hfr ⊢
  refine ⟨fun h => (hin.2.2 _ h).2 rfl, fun j hj hk ha => ?_⟩
  obtain ⟨hj', -, -, -, hdem, -⟩ := hfr j hj
  refine ⟨hj', ?_⟩
  cases hb : s2.accounts.val[j].admin
  · exact absurd hk (hdem hb ha).2.1
  · rfl

/-- An entry a removed account signs to rename, ask for an invite or sign in, or an entry that
proposes, approves or removes a removed account. -/
def ByOrForRemoved (s : log.Names) (e : log.Entry) : Prop :=
  (e.signer ∈ s.removed.val ∧ ((∃ n, e.action = .Rename n) ∨ (∃ k, e.action = .RequestInvite k) ∨
    e.action = .Heartbeat)) ∨
  (∃ k ∈ s.removed.val, e.action = .ProposeAdmin k ∨ e.action = .ApproveAdmin k ∨
    e.action = .Remove k)

theorem not_allowed_removed {s : log.Names} {e : log.Entry} (h : ByOrForRemoved s e) :
    ¬ Allowed s e := by
  rintro ⟨-, ha⟩
  unfold ActionOK at ha
  rcases h with ⟨hs, ⟨n, h⟩ | ⟨k, h⟩ | h⟩ | ⟨k, hk, h | h | h⟩ <;> simp only [h] at ha
  · exact ha.2.1 hs
  · exact ha.1.1 hs
  · exact ha.1 hs
  · exact ha.2.2.1 hk
  · exact ha.2.2.1 hk
  · exact ha.2.2.2 hk

/-- A removed account speaks no more: its Rename, RequestInvite and Heartbeat are refused, and
nobody proposes, approves or removes it again; the entry changes nothing. -/
theorem log.apply_removed_refused (s : log.Names) (e : log.Entry) (hi : NamesInv s) (hc : Caps s)
    (h : ByOrForRemoved s e) :
    log.apply s e ⦃ p => p.1 ≠ .Ok () ∧ p.2 = s ⦄ := by
  apply WP.spec_mono (log.apply_spec s e hi.unique hc)
  rintro ⟨r, s2⟩ ⟨hok, hno, -, -⟩
  dsimp only at hok hno ⊢
  have hr : r ≠ .Ok () := fun h0 => not_allowed_removed h (hok.1 h0)
  exact ⟨hr, hno hr⟩

theorem effectPost_removed {s s1 : log.Names} {e : log.Entry} (he : EffectPost s e s1) :
    ∀ k ∈ s.removed.val, k ∈ s1.removed.val := by
  intro k hk
  unfold EffectPost at he
  split at he <;> first
    | (obtain ⟨_, _, u, _, _, rfl, -, -, hu, -⟩ := he; show k ∈ u.val; rw [hu]; simp [hk]; done)
    | (obtain ⟨u, rfl, hu⟩ := he; show k ∈ u.val; rw [hu]; simp [hk]; done)
    | (obtain ⟨_, _, _, rfl, _⟩ := he; exact hk; done)
    | (rcases he with ⟨_, rfl⟩ | ⟨_, _, _, rfl, _⟩ <;> exact hk; done)
    | (obtain ⟨_, _, rfl, _⟩ := he; exact hk; done)
    | (obtain ⟨_, rfl, _⟩ := he; exact hk; done)

/-- Removal is for good and frees no name: a removed key stays removed, and its account keeps
its name and earlier names, whatever entry arrives. -/
theorem log.apply_removed_kept (s : log.Names) (e : log.Entry) (hi : NamesInv s) (hc : Caps s)
    (k : Key) (hk : k ∈ s.removed.val) :
    log.apply s e ⦃ p => k ∈ p.2.removed.val ∧
      ∀ j (hj : j < s.accounts.val.length), s.accounts.val[j].key = k →
        ∃ hj' : j < p.2.accounts.val.length, p.2.accounts.val[j].name = s.accounts.val[j].name ∧
          p.2.accounts.val[j].old = s.accounts.val[j].old ⦄ := by
  apply WP.spec_mono (WP.spec_and (log.apply_spec s e hi.unique hc) (log.apply_own_key s e hi hc))
  rintro ⟨r, s2⟩ ⟨⟨hok, hno, -, heff⟩, hfr⟩
  dsimp only at hok hno heff hfr ⊢
  by_cases h : r = .Ok ()
  · obtain ⟨s1, he, -, -, -, -, -, -, -, hrem, -⟩ := heff h
    have hal := hok.1 h
    refine ⟨by rw [hrem]; exact effectPost_removed he k hk, fun j hj hjk => ?_⟩
    obtain ⟨hj', -, hnm, -⟩ := hfr j hj
    refine ⟨hj', ?_⟩
    by_contra hne
    obtain ⟨hsig, n, hact⟩ := hnm (not_and_or.1 hne)
    exact not_allowed_removed (Or.inl ⟨by rw [← hsig, hjk]; exact hk, Or.inl ⟨n, hact⟩⟩) hal
  · rw [hno h]; exact ⟨hk, fun j hj _ => ⟨hj, rfl, rfl⟩⟩

/-- Remove frees no name: every account keeps its key, name and earlier names (and `apply_inv`:
still no two accounts hold one name). -/
theorem log.apply_remove_keeps_names (s : log.Names) (e : log.Entry) (hi : NamesInv s)
    (hc : Caps s) (k : Key) (hk : e.action = .Remove k) :
    log.apply s e ⦃ p => p.2.accounts.val.length = s.accounts.val.length ∧
      ∀ j (hj : j < s.accounts.val.length) (hj' : j < p.2.accounts.val.length),
        p.2.accounts.val[j].key = s.accounts.val[j].key ∧
        p.2.accounts.val[j].name = s.accounts.val[j].name ∧
        p.2.accounts.val[j].old = s.accounts.val[j].old ⦄ := by
  apply WP.spec_mono (log.apply_spec s e hi.unique hc)
  rintro ⟨r, s2⟩ ⟨-, hno, -, heff⟩
  dsimp only at hno heff ⊢
  by_cases h : r = .Ok ()
  · obtain ⟨s1, he, -, -, hacc, -⟩ := heff h
    unfold EffectPost at he
    simp only [hk] at he
    obtain ⟨v, w, u, x, g, rfl, hm, -⟩ := he
    simp only [hacc]
    rcases hm with ⟨-, hv⟩ | ⟨i, -, hil, hv⟩
    · simp only [hv]; exact ⟨trivial, fun j _ _ => ⟨trivial, trivial, trivial⟩⟩
    · simp only [hv]
      refine ⟨by simp, fun j hj hj' => ?_⟩
      rw [List.getElem_set]; split
      · subst_vars; exact ⟨rfl, rfl, rfl⟩
      · exact ⟨rfl, rfl, rfl⟩
  · rw [hno h]; exact ⟨rfl, fun j _ _ => ⟨rfl, rfl, rfl⟩⟩

/-- Only an open invite is cancelled: a CancelInvite of a key that has an account is refused and
changes nothing, and an applied one leaves every account as it was (only the invite goes). -/
theorem log.apply_cancel_open_only (s : log.Names) (e : log.Entry) (hi : NamesInv s) (hc : Caps s)
    (k : Key) (hk : e.action = .CancelInvite k) :
    log.apply s e ⦃ p => (HasAccount s k → p.1 ≠ .Ok () ∧ p.2 = s) ∧ p.2.accounts = s.accounts ⦄ := by
  apply WP.spec_mono (log.apply_spec s e hi.unique hc)
  rintro ⟨r, s2⟩ ⟨hok, hno, -, heff⟩
  dsimp only at hok hno heff ⊢
  by_cases h : r = .Ok ()
  · obtain ⟨-, ha⟩ := hok.1 h
    unfold ActionOK at ha
    simp only [hk] at ha
    obtain ⟨s1, he, -, -, hacc, -⟩ := heff h
    unfold EffectPost at he
    simp only [hk] at he
    obtain ⟨v, g, rfl, -⟩ := he
    refine ⟨fun hh => absurd hh ((noAccount_iff s k).1 ha.2.2), hacc⟩
  · rw [hno h]; exact ⟨fun _ => ⟨h, rfl⟩, rfl⟩

end AccountsCore
