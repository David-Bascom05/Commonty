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
  · obtain ⟨s1, he, -, -, hacc, -, hreq, -, -⟩ := heff h
    have := effect_inv hi (hok.1 h) he
    exact ⟨by simpa [hacc] using this.1, by simpa [hreq] using this.2⟩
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
for the signer's own account; an admin flag changes only by the owner's approval. -/
def Frame (s : log.Names) (e : log.Entry) (l : List log.Account) : Prop :=
  ∀ j (hj : j < s.accounts.val.length), ∃ hj' : j < l.length,
    l[j].key = s.accounts.val[j].key ∧
    ((l[j].name ≠ s.accounts.val[j].name ∨ l[j].old ≠ s.accounts.val[j].old) →
      s.accounts.val[j].key = e.signer) ∧
    (l[j].admin ≠ s.accounts.val[j].admin → e.signer = s.owner) ∧
    (l[j].seen ≠ s.accounts.val[j].seen →
      s.accounts.val[j].key = e.signer ∧ e.action = .Heartbeat)

theorem effect_frame {s s1 : log.Names} {e : log.Entry} (ha : Allowed s e)
    (he : EffectPost s e s1) : Frame s e s1.accounts.val := by
  obtain ⟨-, hok⟩ := ha
  unfold ActionOK at hok
  unfold EffectPost at he
  have same : ∀ (l : List log.Account), l = s.accounts.val → Frame s e l := by
    rintro l rfl j hj; exact ⟨hj, by refine ⟨?_, ?_, ?_, ?_⟩ <;> simp⟩
  split at he <;> rename_i heq <;> rw [heq] at hok <;> dsimp only at hok
  · obtain ⟨v, w, rfl, hv, -⟩ := he
    intro j hj
    refine ⟨by simp [hv]; omega, ?_⟩
    simp only [hv, List.getElem_append_left hj]
    refine ⟨?_, ?_, ?_, ?_⟩ <;> simp
  · rcases he with ⟨-, rfl⟩ | ⟨i, hf, v, rfl, hr⟩
    · exact same _ rfl
    · obtain ⟨hl, hil, hsame, hk, -, -, hadm, -, hseen⟩ := hr
      intro j hj
      refine ⟨by simp; omega, ?_⟩
      by_cases hji : j = i
      · subst hji
        exact ⟨hk, fun _ => hf.2.1, fun h => absurd hadm h, fun h => absurd hseen h⟩
      · simp only [hsame j hj hji]; refine ⟨?_, ?_, ?_, ?_⟩ <;> simp
  · obtain ⟨v, w, rfl, -⟩ := he; exact same _ rfl
  · obtain ⟨w, rfl, -⟩ := he; exact same _ rfl
  · obtain ⟨v, rfl, -⟩ := he; exact same _ rfl
  · rcases he with ⟨-, rfl⟩ | ⟨i, hf, v, rfl, hil, hv⟩
    · exact same _ rfl
    · intro j hj
      refine ⟨by simp [hv]; omega, ?_⟩
      simp only [hv, List.getElem_set]
      split
      · subst_vars; exact ⟨rfl, by simp, fun _ => hok.1.symm, by simp⟩
      · refine ⟨?_, ?_, ?_, ?_⟩ <;> simp
  · obtain ⟨w, rfl, -⟩ := he; exact same _ rfl
  · rcases he with ⟨-, rfl⟩ | ⟨i, hf, v, rfl, hil, hv⟩
    · exact same _ rfl
    · intro j hj
      refine ⟨by simp [hv]; omega, ?_⟩
      simp only [hv, List.getElem_set]
      split
      · subst_vars; exact ⟨rfl, by simp, by simp, fun _ => ⟨hf.2.1, heq⟩⟩
      · refine ⟨?_, ?_, ?_, ?_⟩ <;> simp

/-- Item 3 for the code: an applied entry changes the names of no account but its signer's,
and makes an admin only when the fleet's owner signed it. -/
theorem log.apply_own_key (s : log.Names) (e : log.Entry) (hi : NamesInv s) (hc : Caps s) :
    log.apply s e ⦃ p => Frame s e p.2.accounts.val ⦄ := by
  apply WP.spec_mono (log.apply_spec s e hi.unique hc)
  rintro ⟨r, s2⟩ ⟨hok, hno, -, heff⟩
  dsimp only at hok hno heff ⊢
  by_cases h : r = .Ok ()
  · obtain ⟨s1, he, -, -, hacc, -⟩ := heff h
    rw [hacc]; exact effect_frame (hok.1 h) he
  · rw [hno h]
    intro j hj; exact ⟨hj, by refine ⟨?_, ?_, ?_, ?_⟩ <;> simp⟩

theorem effectPost_owner {s s1 : log.Names} {e : log.Entry} (he : EffectPost s e s1) :
    s1.owner = s.owner ∨ (s.accounts.val = [] ∧ s1.owner = e.signer) := by
  unfold EffectPost at he
  split at he
  · obtain ⟨_, _, rfl, _⟩ := he
    unfold claimOwner; by_cases h0 : s.accounts.val = [] <;> simp [h0]
  all_goals first
    | (rcases he with ⟨_, rfl⟩ | ⟨_, _, _, rfl, _⟩ <;> simp; done)
    | (obtain ⟨_, _, rfl, _⟩ := he; simp; done)
    | (obtain ⟨_, rfl, _⟩ := he; simp; done)

theorem effectPost_first_claim {s s1 : log.Names} {e : log.Entry} {n : username.Name}
    (he : EffectPost s e s1) (hc : e.action = .Claim n) (h0 : s.accounts.val = []) :
    s1.owner = e.signer ∧ s1.invited.val = [] := by
  unfold EffectPost at he
  rw [hc] at he
  obtain ⟨_, w, rfl, _, hw⟩ := he
  exact ⟨by simp [claimOwner, h0], by simpa [keptInvites, h0] using hw⟩

/-- The fleet's owner moves once: at the first claim, to the first account; never after. -/
theorem log.apply_owner (s : log.Names) (e : log.Entry) (hi : NamesInv s) (hc : Caps s) :
    log.apply s e ⦃ p => p.2.owner = s.owner ∨ (s.accounts.val = [] ∧ p.2.owner = e.signer) ⦄ := by
  apply WP.spec_mono (log.apply_spec s e hi.unique hc)
  rintro ⟨r, s2⟩ ⟨-, hno, -, heff⟩
  dsimp only at hno heff ⊢
  by_cases h : r = .Ok ()
  · obtain ⟨s1, he, -, -, -, -, -, -, ho⟩ := heff h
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
  obtain ⟨s1, he, -, -, -, hinv, -, -, ho⟩ := heff h
  refine ⟨fun k hk => ?_, fun n hn => ?_⟩
  · unfold EffectPost at he; rw [hk] at he
    obtain ⟨v, w, rfl, hv, -⟩ := he
    rw [hinv]; simpa [keptInvites, h0] using hv
  · obtain ⟨h1, h2⟩ := effectPost_first_claim he hn h0
    exact ⟨ho.trans h1, by rw [hinv]; exact h2⟩

/-- Every list of the state no longer than `n`. -/
def Sizes (s : log.Names) (n : ℕ) : Prop :=
  s.accounts.val.length ≤ n ∧ s.invited.val.length ≤ n ∧ s.requests.val.length ≤ n ∧
    s.proposed.val.length ≤ n ∧ s.counters.val.length ≤ n

theorem effect_sizes {s s1 : log.Names} {e : log.Entry} {n : ℕ} (hs : Sizes s n)
    (he : EffectPost s e s1) : Sizes s1 (n + 1) := by
  obtain ⟨h1, h2, h3, h4, h5⟩ := hs
  unfold EffectPost at he
  have flen : ∀ (l : List log.Request) (p : log.Request → Bool), (l.filter p).length ≤ l.length :=
    fun l p => List.length_filter_le _ _
  split at he
  · obtain ⟨v, w, rfl, hv, hw⟩ := he
    have := keptInvites_length_le s
    exact ⟨by simp [hv]; omega, by simp [hw]; omega, by simp; omega, by simp; omega, by simp; omega⟩
  · rcases he with ⟨-, rfl⟩ | ⟨i, -, v, rfl, hr⟩
    · exact ⟨by omega, by omega, by omega, by omega, by omega⟩
    · obtain ⟨hl, -⟩ := hr
      exact ⟨by simp [hl]; omega, by simp; omega, by simp; omega, by simp; omega, by simp; omega⟩
  · obtain ⟨v, w, rfl, hv, hw⟩ := he
    have := keptInvites_length_le s
    refine ⟨by simp; omega, by simp [hv]; omega, ?_, by simp; omega, by simp; omega⟩
    show w.val.length ≤ n + 1; rw [hw]; exact (flen _ _).trans (by omega)
  · obtain ⟨w, rfl, hw⟩ := he
    exact ⟨by simp; omega, by simp; omega, by simp [hw]; omega, by simp; omega, by simp; omega⟩
  · obtain ⟨v, rfl, hv⟩ := he
    exact ⟨by simp; omega, by simp; omega, by simp; omega, by simp [hv]; omega, by simp; omega⟩
  · rcases he with ⟨-, rfl⟩ | ⟨i, -, v, rfl, hil, hv⟩
    · exact ⟨by omega, by omega, by omega, by omega, by omega⟩
    · exact ⟨by simp [hv]; omega, by simp; omega, by simp; omega, by simp; omega, by simp; omega⟩
  · obtain ⟨w, rfl, hw⟩ := he
    refine ⟨by simp; omega, by simp; omega, ?_, by simp; omega, by simp; omega⟩
    show w.val.length ≤ n + 1; rw [hw]; exact (flen _ _).trans (by omega)
  · rcases he with ⟨-, rfl⟩ | ⟨i, -, v, rfl, hil, hv⟩
    · exact ⟨by omega, by omega, by omega, by omega, by omega⟩
    · exact ⟨by simp [hv]; omega, by simp; omega, by simp; omega, by simp; omega, by simp; omega⟩

theorem caps_of {s : log.Names} {n : ℕ} (hi : NamesInv s) (hs : Sizes s n) (hn : n < Usize.max) :
    Caps s := by
  obtain ⟨h1, h2, h3, h4, h5⟩ := hs
  refine ⟨by omega, by omega, by omega, by omega, by omega, fun a ha => ?_⟩
  have := (hi.1.2 a ha).2
  have : (5 : ℕ) < Usize.max := by scalar_tac
  omega

@[step]
theorem log.replay_loop_spec (es : Slice log.Entry) (s : log.Names) (i : Usize)
    (hi : i.val ≤ es.length) (hinv : NamesInv s) (hs : Sizes s i.val) :
    log.replay_loop es s i ⦃ r => ∀ st, r = .Ok st → NamesInv st ⦄ := by
  unfold log.replay_loop
  simp only []
  split
  · step as ⟨ e, he ⟩
    have hc : Caps s := caps_of hinv hs (by scalar_tac)
    have hsp := log.apply_spec s e hinv.unique hc
    have hinv2 := log.apply_inv s e hinv hc
    have hb : log.apply s e ⦃ p => (p.1 = .Ok () ↔ Allowed s e) ∧ NamesInv p.2 ∧
        Sizes p.2 (i.val + 1) ⦄ := by
      apply WP.spec_mono (WP.spec_and hsp hinv2)
      rintro ⟨r, s2⟩ ⟨⟨hok, hno, -, heff⟩, hin⟩
      dsimp only at hok hno heff hin ⊢
      refine ⟨hok, hin, ?_⟩
      by_cases h : r = .Ok ()
      · obtain ⟨s1, he1, -, hc2, hacc, hinv', hreq, hprop, -⟩ := heff h
        have := effect_sizes hs he1
        refine ⟨by rw [hacc]; exact this.1, by rw [hinv']; exact this.2.1,
          by rw [hreq]; exact this.2.2.1, by rw [hprop]; exact this.2.2.2.1, ?_⟩
        show s2.counters.val.length ≤ i.val + 1
        rw [hc2]
        have := setSeq_length e.signer e.seq s.counters.val
        have := hs.2.2.2.2; omega
      · rw [hno h]; obtain ⟨h1, h2, h3, h4, h5⟩ := hs; exact ⟨by omega, by omega, by omega, by omega, by omega⟩
    step with hb as ⟨ r, s1, hok, hin1, hs1 ⟩
    rcases r with ⟨⟩ | x
    · dsimp only
      step as ⟨ i2, hi2 ⟩
      step with log.replay_loop_spec es s1 i2 (by scalar_tac) hin1 (by rw [hi2]; exact hs1)
        as ⟨ r2, hr2 ⟩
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
  step as ⟨ s, h1, h2, h3, h4, h5, h6, h7⟩
  have hinv : NamesInv s := ⟨by rw [accInv_iff, h2]; simp, by intro k; simp [openBy, h4]⟩
  have hsz : Sizes s (0#usize : Usize).val := by simp [Sizes, h2, h3, h4, h5, h6]
  exact log.replay_loop_spec es s 0#usize (by simp) hinv hsz

end AccountsCore
