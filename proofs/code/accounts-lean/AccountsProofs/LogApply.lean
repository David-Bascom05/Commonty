import AccountsProofs.LogCheck
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace AccountsCore

@[step]
theorem username.Name.Insts.CoreCloneClone.clone_spec (n : username.Name) :
    username.Name.Insts.CoreCloneClone.clone n ⦃ r => r = n ⦄ := by
  unfold username.Name.Insts.CoreCloneClone.clone
  have hc : alloc.vec.CloneVec.clone core.clone.CloneU8 n.bytes ⦃ w => w = n.bytes ⦄ := by
    unfold alloc.vec.CloneVec.clone
    apply WP.spec_bind (Slice.clone_spec (fun x _ => rfl))
    intro s hs; simp [← hs]
  step with hc as ⟨ v, hv ⟩
  rw [hv]

/-- `set_seq`: the key's first counter set to `seq`, or a new counter at the end. -/
def setSeq (k : Key) (seq : U64) : List log.Counter → List log.Counter
  | [] => [⟨k, seq⟩]
  | c :: l => if c.key = k then { c with last := seq } :: l else c :: setSeq k seq l

theorem setSeq_of_prefix (k : Key) (seq : U64) (l : List log.Counter) (i : ℕ)
    (hpre : ∀ j (h : j < l.length), j < i → l[j].key ≠ k) (hi : i ≤ l.length) :
    setSeq k seq l = l.take i ++ setSeq k seq (l.drop i) := by
  induction l generalizing i with
  | nil => simp
  | cons c l ih =>
    cases i with
    | zero => simp
    | succ i =>
      have hc : c.key ≠ k := hpre 0 (by simp) (by omega)
      simp only [setSeq, hc, ↓reduceIte, List.take_succ_cons, List.drop_succ_cons, List.cons_append]
      rw [ih i (fun j hj hji => hpre (j + 1) (by simp; omega) (by omega)) (by simp at hi; omega)]

theorem lastOf_setSeq_self (k : Key) (seq : U64) (l : List log.Counter) :
    lastOf (setSeq k seq l) k = seq := by
  induction l with
  | nil => simp [setSeq, lastOf]
  | cons c l ih =>
    unfold setSeq; split
    · simp [lastOf, *]
    · rename_i h; unfold lastOf at ih ⊢; simp only [List.find?_cons, h, decide_false]; exact ih

theorem lastOf_setSeq_other {k k' : Key} (hk : k' ≠ k) (seq : U64) (l : List log.Counter) :
    lastOf (setSeq k seq l) k' = lastOf l k' := by
  induction l with
  | nil => simp [setSeq, lastOf, Ne.symm hk]
  | cons c l ih =>
    unfold setSeq; split
    · rename_i h
      have : c.key ≠ k' := by rw [h]; exact Ne.symm hk
      simp [lastOf, this, h, Ne.symm hk]
    · unfold lastOf at ih ⊢
      by_cases h' : c.key = k' <;> simp [List.find?_cons, h', ih]

theorem setSeq_length (k : Key) (seq : U64) (l : List log.Counter) :
    (setSeq k seq l).length ≤ l.length + 1 := by
  induction l with
  | nil => simp [setSeq]
  | cons c l ih => unfold setSeq; split <;> simp; omega

@[step]
theorem log.set_seq_loop_spec (l : alloc.vec.Vec log.Counter) (k : Key) (seq : U64) (i : Usize)
    (hi : i.val ≤ l.length) (hcap : l.length < Usize.max)
    (hpre : ∀ j (h : j < l.length), j < i.val → l.val[j].key ≠ k) :
    log.set_seq_loop l k seq i ⦃ r => r.val = setSeq k seq l.val ⦄ := by
  unfold log.set_seq_loop
  simp only []
  split
  · step as ⟨ c, hc ⟩
    step as ⟨ b, hb ⟩
    split
    · step as ⟨ c1, back, hc1, hback ⟩
      rw [hback]
      have hil : i.val < l.val.length := by scalar_tac
      rw [setSeq_of_prefix k seq l.val i.val hpre (by omega)]
      rw [List.drop_eq_getElem_cons hil]
      have hk : l.val[i.val].key = k := by rw [← hc]; exact hb.1 ‹_›
      simp only [setSeq, hk, ↓reduceIte]
      simp only [alloc.vec.Vec.set_val_eq, hc1]
      rw [List.set_eq_take_append_cons_drop, if_pos hil]
      simp [hc, hk]
    · step as ⟨ i3, hi3 ⟩
      have hpre' : ∀ j (h : j < l.length), j < i3.val → l.val[j].key ≠ k := by
        intro j hj hji
        rcases Nat.lt_or_ge j i.val with h | h
        · exact hpre j hj h
        · have : j = i.val := by scalar_tac
          subst this; rw [← hc]; exact fun h => ‹¬ b = true› (hb.2 h)
      step
      all_goals first | scalar_tac | exact hpre'
  · step as ⟨ v, hv ⟩
    rw [hv]
    have : i.val = l.val.length := by scalar_tac
    rw [setSeq_of_prefix k seq l.val i.val hpre (by omega), this]
    simp [setSeq]
termination_by l.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem log.set_seq_spec (l : alloc.vec.Vec log.Counter) (k : Key) (seq : U64)
    (hcap : l.length < Usize.max) :
    log.set_seq l k seq ⦃ r => r.val = setSeq k seq l.val ⦄ := by
  unfold log.set_seq
  exact log.set_seq_loop_spec l k seq 0#usize (by simp) hcap (by intro j _ h; simp at h)


/-- What renaming account `a` leaves: only that account changed, its old name kept. -/
def RenamedAt (l l' : List log.Account) (a : ℕ) (n : username.Name) (t : U64) : Prop :=
  ∃ hl : l'.length = l.length, ∃ h : a < l.length,
    (∀ j (hj : j < l.length), j ≠ a → l'[j]'(by omega) = l[j]) ∧
    (l'[a]'(by omega)).key = l[a].key ∧ (l'[a]'(by omega)).name = n ∧
    (l'[a]'(by omega)).old.val = l[a].old.val ++ [l[a].name] ∧
    (l'[a]'(by omega)).admin = l[a].admin ∧ (l'[a]'(by omega)).renamed_at = t ∧
    (l'[a]'(by omega)).seen = l[a].seen

@[step]
theorem log.rename_account_spec (l : alloc.vec.Vec log.Account) (a : Usize) (n : username.Name)
    (t : U64) (ha : a.val < l.length) (hcap : ∀ x ∈ l.val, x.old.length < Usize.max) :
    log.rename_account l a n t ⦃ r => RenamedAt l.val r.val a.val n t ⦄ := by
  unfold log.rename_account
  simp only [alloc.vec.Vec.len]
  split
  · step as ⟨ a1, ha1 ⟩
    step as ⟨ w, hw ⟩
    step as ⟨ a2, back, ha2, hback ⟩
    have hcap' : a2.old.val.length < Usize.max := by
      rw [ha2]; exact hcap _ (List.getElem_mem (by scalar_tac))
    step with alloc.vec.Vec.push_spec _ _ hcap' as ⟨ v, hv ⟩
    clear hcap' hcap
    step as ⟨ n1, hn1 ⟩
    subst hback
    step as ⟨ a3, back1, ha3, hback1 ⟩
    subst hback1
    step as ⟨ a4, back2, ha4, hback2 ⟩
    rw [hback2]
    have hal : a.val < l.val.length := by scalar_tac
    refine ⟨by simp, hal, fun j hj hja => ?_, ?_⟩
    · simp [alloc.vec.Vec.set_val_eq, List.getElem_set, Ne.symm hja]
    · simp [alloc.vec.Vec.set_val_eq, List.getElem_set, ha4, ha3, hv, ha2, hn1, hw, ha1]
  · exfalso; scalar_tac

@[step]
theorem log.make_admin_spec (l : alloc.vec.Vec log.Account) (a : Usize) (ha : a.val < l.length) :
    log.make_admin l a ⦃ r => r.val = l.val.set a.val { l.val[a.val]'(by scalar_tac) with admin := true } ⦄ := by
  unfold log.make_admin
  simp only [alloc.vec.Vec.len]
  split
  · step as ⟨ a1, back, ha1, hback ⟩
    rw [hback]
    simp [alloc.vec.Vec.set_val_eq, ha1]
  · exfalso; scalar_tac

@[step]
theorem log.make_member_spec (l : alloc.vec.Vec log.Account) (a : Usize) (ha : a.val < l.length) :
    log.make_member l a ⦃ r => r.val = l.val.set a.val { l.val[a.val]'(by scalar_tac) with admin := false } ⦄ := by
  unfold log.make_member
  simp only [alloc.vec.Vec.len]
  split
  · step as ⟨ a1, back, ha1, hback ⟩
    rw [hback]
    simp [alloc.vec.Vec.set_val_eq, ha1]
  · exfalso; scalar_tac

/-- Room to grow every list (inputs fit in memory). -/
def Caps (s : log.Names) : Prop :=
  s.accounts.val.length < Usize.max ∧ s.invited.val.length < Usize.max ∧
    s.requests.val.length < Usize.max ∧ s.proposed.val.length < Usize.max ∧
    s.counters.val.length < Usize.max ∧ s.removed.val.length < Usize.max ∧
    s.guest_invites.val.length < Usize.max ∧ ∀ a ∈ s.accounts.val, a.old.val.length < Usize.max

/-- The owner after a claim: the claimer when it is the first account, else as before. -/
def claimOwner (s : log.Names) (e : log.Entry) : Key :=
  if s.accounts.val = [] then e.signer else s.owner

/-- The invites a claim or an invite keeps: none before the first account (the first claim
ends every first invite, a new first invite replaces the last), else all. -/
def keptInvites (s : log.Names) : List Key :=
  if s.accounts.val = [] then [] else s.invited.val

theorem keptInvites_length_le (s : log.Names) : (keptInvites s).length ≤ s.invited.val.length := by
  unfold keptInvites; split <;> simp

theorem len_eq_zero_iff (s : log.Names) :
    alloc.vec.Vec.len s.accounts = 0#usize ↔ s.accounts.val = [] := by
  have h := alloc.vec.Vec.len_val s.accounts
  constructor
  · intro h0; rw [h0] at h
    exact List.length_eq_zero_iff.1 (by simpa [alloc.vec.Vec.length] using h.symm)
  · intro h0
    have : (alloc.vec.Vec.len s.accounts).val = (0#usize : Usize).val := by
      rw [h]; simp [alloc.vec.Vec.length, h0]
    scalar_tac

/-- A claim's kind: a guest's, by its invite's maker, when the claimer holds a guest invite. -/
def claimKind (s : log.Names) (e : log.Entry) : log.Kind :=
  match giOf s.guest_invites.val e.signer with
  | some g => .Guest g.by
  | none => .Person

def newAccount (s : log.Names) (e : log.Entry) (n : username.Name) : log.Account :=
  { key := e.signer, kind := claimKind s e, «name» := n, old := alloc.vec.Vec.new username.Name,
    admin := decide (claimOwner s e = e.signer), renamed_at := 0#u64, seen := e.at }

/-- The account a Found entry adds: the organisation's key and name, its founder the signer. -/
def foundAccount (e : log.Entry) (n : username.Name) (k : Key) : log.Account :=
  { key := k, kind := .Organisation e.signer, «name» := n, old := alloc.vec.Vec.new username.Name,
    admin := false, renamed_at := 0#u64, seen := e.at }

/-- `make_member` at the first account with key `k`, if there is one. -/
def MemberAt (l l' : List log.Account) (k : Key) : Prop :=
  ((∀ a ∈ l, a.key ≠ k) ∧ l' = l) ∨ ∃ i, FirstKey l k i ∧ ∃ h : i < l.length,
    l' = l.set i { l[i] with admin := false }

/-- What `effect` does, per action. -/
def EffectPost (s : log.Names) (e : log.Entry) (s' : log.Names) : Prop :=
  match e.action with
  | .Claim n => ∃ v w g, s' = { s with owner := claimOwner s e, accounts := v, invited := w, guest_invites := g } ∧
      v.val = s.accounts.val ++ [newAccount s e n] ∧ w.val = keptInvites s ∧
      g.val = s.guest_invites.val.filter fun x => decide (x.key ≠ e.signer)
  | .Rename n => (NoAccount s e.signer ∧ s' = s) ∨ ∃ i, FirstKey s.accounts.val e.signer i ∧
      ∃ v, s' = { s with accounts := v } ∧ RenamedAt s.accounts.val v.val i n e.at
  | .Invite k => ∃ v w, s' = { s with invited := v, requests := w } ∧ v.val = keptInvites s ++ [k] ∧
      w.val = s.requests.val.filter fun r => decide (r.key ≠ k)
  | .RequestInvite k => ∃ w, s' = { s with requests := w } ∧
      w.val = s.requests.val ++ [{ «by» := e.signer, key := k }]
  | .ProposeAdmin k => ∃ v, s' = { s with proposed := v } ∧ v.val = s.proposed.val ++ [k]
  | .ApproveAdmin k => (NoAccount s k ∧ s' = s) ∨ ∃ i, FirstKey s.accounts.val k i ∧
      ∃ v, s' = { s with accounts := v } ∧ ∃ h : i < s.accounts.val.length,
        v.val = s.accounts.val.set i { s.accounts.val[i] with admin := true }
  | .DeclineRequest k => ∃ w, s' = { s with requests := w } ∧
      w.val = s.requests.val.filter fun r => decide (r.key ≠ k)
  | .Heartbeat => (NoAccount s e.signer ∧ s' = s) ∨ ∃ i, FirstKey s.accounts.val e.signer i ∧
      ∃ v, s' = { s with accounts := v } ∧ ∃ h : i < s.accounts.val.length,
        v.val = s.accounts.val.set i { s.accounts.val[i] with seen := e.at }
  | .CancelInvite k => ∃ v g, s' = { s with invited := v, guest_invites := g } ∧
      v.val = s.invited.val.filter (fun x => decide (x ≠ k)) ∧
      g.val = s.guest_invites.val.filter fun x => decide (x.key ≠ k)
  | .Demote k => ∃ v w, s' = { s with accounts := v, proposed := w } ∧
      MemberAt s.accounts.val v.val k ∧ w.val = s.proposed.val.filter fun x => decide (x ≠ k)
  | .Remove k => ∃ v w u x g, s' = { s with accounts := v, invited := x, proposed := w, removed := u, guest_invites := g } ∧
      MemberAt s.accounts.val v.val k ∧ w.val = s.proposed.val.filter (fun x => decide (x ≠ k)) ∧
      u.val = s.removed.val ++ [k] ∧
      x.val = s.invited.val.filter (fun y => !goneWith s.guest_invites.val k y) ∧
      g.val = s.guest_invites.val.filter fun y => decide (y.by ≠ k)
  | .Found n k => ∃ v, s' = { s with accounts := v } ∧ v.val = s.accounts.val ++ [foundAccount e n k]
  | .InviteGuest k => ∃ v g, s' = { s with invited := v, guest_invites := g } ∧
      v.val = s.invited.val ++ [k] ∧ ∃ u : U64, g.val = s.guest_invites.val ++ [{ «by» := e.signer, key := k, «until» := u }]
  | .Close => ∃ u, s' = { s with removed := u } ∧ u.val = s.removed.val ++ [e.signer]

@[step]
theorem log.mark_seen_spec (l : alloc.vec.Vec log.Account) (a : Usize) (t : U64)
    (ha : a.val < l.length) :
    log.mark_seen l a t ⦃ r => r.val = l.val.set a.val { l.val[a.val]'(by scalar_tac) with seen := t } ⦄ := by
  unfold log.mark_seen
  simp only [alloc.vec.Vec.len]
  split
  · step as ⟨ a1, back, ha1, hback ⟩
    rw [hback]
    simp [alloc.vec.Vec.set_val_eq, ha1]
  · exfalso; scalar_tac

@[step]
theorem log.GUEST_INVITE_LIFE_spec : log.GUEST_INVITE_LIFE ⦃ r => r.val = 7 * 24 * 60 * 60 ⦄ := by
  unfold log.GUEST_INVITE_LIFE
  step*

@[step]
theorem log.effect_spec (s : log.Names) (e : log.Entry) (hc : Caps s) :
    log.effect s e ⦃ s' => EffectPost s e s' ⦄ := by
  obtain ⟨h1, h2, h3, h4, -, h7, h8, h6⟩ := hc
  unfold log.effect EffectPost
  split <;> rename_i heq <;> simp only [heq]
  · by_cases h0 : s.accounts.val = []
    · have hl : alloc.vec.Vec.len s.accounts = 0#usize := (len_eq_zero_iff s).2 h0
      simp only [hl, if_true, bind_ok]
      step as ⟨ adm, hadm ⟩
      step as ⟨ o, ho ⟩
      simp only [Vec.deref_val] at ho
      rcases o with _ | x
      · dsimp only at ho ⊢
        simp only [bind_ok]
        step as ⟨ g, hg ⟩
        step as ⟨ n1, hn1 ⟩
        step with alloc.vec.Vec.push_spec _ _ h1 as ⟨ v, hv ⟩
        refine ⟨v, alloc.vec.Vec.new _, g, by simp [claimOwner, h0], ?_, by simp [keptInvites, h0], by simpa using hg⟩
        rw [hv, hn1]; unfold newAccount claimOwner claimKind
        rw [ho]
        congr 3
        cases hb : adm <;> simp_all
      · dsimp only at ho ⊢
        obtain ⟨hx, hxf⟩ := ho
        step as ⟨ gi, hgi ⟩
        try simp only [bind_ok]
        step as ⟨ g, hg ⟩
        step as ⟨ n1, hn1 ⟩
        step with alloc.vec.Vec.push_spec _ _ h1 as ⟨ v, hv ⟩
        refine ⟨v, alloc.vec.Vec.new _, g, by simp [claimOwner, h0], ?_, by simp [keptInvites, h0], by simpa using hg⟩
        rw [hv, hn1]; unfold newAccount claimOwner claimKind
        rw [hxf, ← hgi]
        congr 3
        cases hb : adm <;> simp_all
    · have hl : alloc.vec.Vec.len s.accounts ≠ 0#usize := fun h => h0 ((len_eq_zero_iff s).1 h)
      simp only [hl, if_false, bind_ok]
      step as ⟨ adm, hadm ⟩
      step as ⟨ o, ho ⟩
      simp only [Vec.deref_val] at ho
      rcases o with _ | x
      · dsimp only at ho ⊢
        simp only [bind_ok]
        step as ⟨ g, hg ⟩
        step as ⟨ n1, hn1 ⟩
        step with alloc.vec.Vec.push_spec _ _ h1 as ⟨ v, hv ⟩
        refine ⟨v, s.invited, g, by simp [claimOwner, h0], ?_, by simp [keptInvites, h0], by simpa using hg⟩
        rw [hv, hn1]; unfold newAccount claimOwner claimKind
        rw [ho]
        congr 3
        cases hb : adm <;> simp_all
      · dsimp only at ho ⊢
        obtain ⟨hx, hxf⟩ := ho
        step as ⟨ gi, hgi ⟩
        try simp only [bind_ok]
        step as ⟨ g, hg ⟩
        step as ⟨ n1, hn1 ⟩
        step with alloc.vec.Vec.push_spec _ _ h1 as ⟨ v, hv ⟩
        refine ⟨v, s.invited, g, by simp [claimOwner, h0], ?_, by simp [keptInvites, h0], by simpa using hg⟩
        rw [hv, hn1]; unfold newAccount claimOwner claimKind
        rw [hxf, ← hgi]
        congr 3
        cases hb : adm <;> simp_all
  · step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · dsimp only at ho ⊢; rw [WP.spec_ok]; exact Or.inl ⟨ho, rfl⟩
    · dsimp only at ho
      obtain ⟨hx, hxk, hxb⟩ := ho
      step with log.rename_account_spec _ _ _ _ (by simpa using hx) h6 as ⟨ v, hv ⟩
      exact Or.inr ⟨x.val, ⟨hx, hxk, hxb⟩, v, rfl, hv⟩
  · have hk : ∃ v0 : alloc.vec.Vec Key, v0.val = keptInvites s ∧ v0.length ≤ s.invited.length ∧
        (if alloc.vec.Vec.len s.accounts = 0#usize then ok (alloc.vec.Vec.new (Array Std.U8 32#usize))
          else ok s.invited) = ok v0 := by
      by_cases h0 : s.accounts.val = []
      · exact ⟨alloc.vec.Vec.new _, by simp [keptInvites, h0], by simp [alloc.vec.Vec.length],
          by rw [if_pos ((len_eq_zero_iff s).2 h0)]⟩
      · exact ⟨s.invited, by simp [keptInvites, h0], le_refl _,
          by rw [if_neg (fun h => h0 ((len_eq_zero_iff s).1 h))]⟩
    obtain ⟨v0, hv0, hle, hif⟩ := hk
    simp only [hif, bind_ok]
    step with alloc.vec.Vec.push_spec _ _ (lt_of_le_of_lt hle h2) as ⟨ v, hv ⟩
    step as ⟨ w, hw ⟩
    exact ⟨v, w, rfl, by rw [hv, hv0], by simpa using hw⟩
  · step with alloc.vec.Vec.push_spec _ _ h3 as ⟨ w, hw ⟩
    exact ⟨w, rfl, hw⟩
  · step with alloc.vec.Vec.push_spec _ _ h4 as ⟨ v, hv ⟩
    exact ⟨v, rfl, hv⟩
  · step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · dsimp only at ho ⊢; rw [WP.spec_ok]; exact Or.inl ⟨ho, rfl⟩
    · dsimp only at ho
      obtain ⟨hx, hxk, hxb⟩ := ho
      step with log.make_admin_spec _ _ (by simpa using hx) as ⟨ v, hv ⟩
      exact Or.inr ⟨x.val, ⟨hx, hxk, hxb⟩, v, rfl, hx, hv⟩
  · step as ⟨ w, hw ⟩
    exact ⟨w, rfl, by simpa using hw⟩
  · step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · dsimp only at ho ⊢; rw [WP.spec_ok]; exact Or.inl ⟨ho, rfl⟩
    · dsimp only at ho
      obtain ⟨hx, hxk, hxb⟩ := ho
      step with log.mark_seen_spec _ _ _ (by simpa using hx) as ⟨ v, hv ⟩
      exact Or.inr ⟨x.val, ⟨hx, hxk, hxb⟩, v, rfl, hx, hv⟩
  · step as ⟨ v, hv ⟩
    step as ⟨ g, hg ⟩
    exact ⟨v, g, rfl, by simpa using hv, by simpa using hg⟩
  · step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · dsimp only at ho ⊢
      simp only [bind_ok]
      step as ⟨ w, hw ⟩
      exact ⟨_, w, rfl, Or.inl ⟨ho, rfl⟩, by simpa using hw⟩
    · dsimp only at ho ⊢
      obtain ⟨hx, hxk, hxb⟩ := ho
      step with log.make_member_spec _ _ (by simpa using hx) as ⟨ v, hv ⟩
      step as ⟨ w, hw ⟩
      exact ⟨v, w, rfl, Or.inr ⟨x.val, ⟨hx, hxk, hxb⟩, hx, hv⟩, by simpa using hw⟩
  · step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · dsimp only at ho ⊢
      simp only [bind_ok]
      step as ⟨ w, hw ⟩
      step with alloc.vec.Vec.push_spec _ _ h7 as ⟨ u, hu ⟩
      step as ⟨ y, hy ⟩
      step as ⟨ g, hg ⟩
      exact ⟨_, w, u, y, g, rfl, Or.inl ⟨ho, rfl⟩, by simpa using hw, hu, by simpa using hy,
        by simpa using hg⟩
    · dsimp only at ho ⊢
      obtain ⟨hx, hxk, hxb⟩ := ho
      step with log.make_member_spec _ _ (by simpa using hx) as ⟨ v, hv ⟩
      step as ⟨ w, hw ⟩
      step with alloc.vec.Vec.push_spec _ _ h7 as ⟨ u, hu ⟩
      step as ⟨ y, hy ⟩
      step as ⟨ g, hg ⟩
      exact ⟨v, w, u, y, g, rfl, Or.inr ⟨x.val, ⟨hx, hxk, hxb⟩, hx, hv⟩, by simpa using hw, hu,
        by simpa using hy, by simpa using hg⟩
  · step as ⟨ n1, hn1 ⟩
    step with alloc.vec.Vec.push_spec _ _ h1 as ⟨ v, hv ⟩
    refine ⟨v, rfl, ?_⟩
    rw [hv, hn1]; rfl
  · step with alloc.vec.Vec.push_spec _ _ h2 as ⟨ v, hv ⟩
    step as ⟨ l, hl ⟩
    simp only [lift, bind_ok]
    step with alloc.vec.Vec.push_spec _ _ h8 as ⟨ g, hg ⟩
    exact ⟨v, g, rfl, hv, _, hg⟩
  · step with alloc.vec.Vec.push_spec _ _ h7 as ⟨ u, hu ⟩
    exact ⟨u, rfl, hu⟩

theorem effectPost_counters {s s' : log.Names} {e : log.Entry} (h : EffectPost s e s') :
    s'.counters = s.counters := by
  unfold EffectPost at h
  split at h <;> first
    | (rcases h with ⟨_, rfl⟩ | ⟨_, _, _, rfl, _⟩ <;> rfl; done)
    | (obtain ⟨_, _, _, _, _, rfl, _⟩ := h; rfl; done)
    | (obtain ⟨_, _, rfl, _⟩ := h; rfl; done)
    | (obtain ⟨_, _, _, rfl, _⟩ := h; rfl; done)
    | (obtain ⟨_, rfl, _⟩ := h; rfl; done)

/-- `apply`: `Ok` exactly when `check` allows the entry; a refused entry changes nothing; an
old sequence number is `Replayed`; an applied one does `effect`, records the sequence number
and moves the log's time. -/
@[step]
theorem log.apply_spec (s : log.Names) (e : log.Entry) (hu : UniqueNames s) (hc : Caps s) :
    log.apply s e ⦃ p => (p.1 = .Ok () ↔ Allowed s e) ∧ (p.1 ≠ .Ok () → p.2 = s) ∧
      (e.seq.val ≤ (lastOf s.counters.val e.signer).val → p.1 = .Err .Replayed) ∧
      (p.1 = .Ok () → ∃ s1, EffectPost s e s1 ∧ p.2.now = e.at ∧
        p.2.counters.val = setSeq e.signer e.seq s.counters.val ∧
        p.2.accounts = s1.accounts ∧ p.2.invited = s1.invited ∧ p.2.requests = s1.requests ∧
        p.2.proposed = s1.proposed ∧ p.2.owner = s1.owner ∧ p.2.removed = s1.removed ∧
        p.2.guest_invites = s1.guest_invites) ⦄ := by
  unfold log.apply
  step as ⟨ r, hr, hrep ⟩
  rcases r with ⟨⟩ | x
  · step as ⟨ cf, hcf ⟩
    rw [hcf]; dsimp only
    step as ⟨ s1, hs1 ⟩
    have hcnt := effectPost_counters hs1
    step with log.set_seq_spec s1.counters e.signer e.seq
      (by simpa [alloc.vec.Vec.length, hcnt] using hc.2.2.2.2.1) as ⟨ v, hv ⟩
    refine ⟨⟨fun _ => hr.1 rfl, fun _ => trivial⟩, fun h => absurd rfl h,
      fun h => absurd (hrep h) (by simp), fun _ => ⟨s1, hs1, by rw [hv, hcnt], rfl, rfl,
      rfl, rfl, rfl, rfl, rfl⟩⟩
  · step as ⟨ cf, hcf ⟩
    rw [hcf]; dsimp only
    rw [from_residual_err]
    simp only [bind_ok, WP.spec_ok]
    exact ⟨⟨fun h => by simp at h, fun h => by simpa using hr.2 h⟩, fun _ => trivial, hrep,
      fun h => by simp at h⟩

end AccountsCore
