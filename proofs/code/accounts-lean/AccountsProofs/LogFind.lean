import AccountsProofs.Keys
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace AccountsCore

/-- An account holds a name: its current one or an earlier one. -/
def Holds (a : log.Account) (n : List U8) : Prop :=
  a.name.bytes.val = n ∨ ∃ x ∈ a.old.val, x.bytes.val = n

/-- The first account with this key, as `account_of` finds it. -/
def FirstKey (l : List log.Account) (k : Key) (i : ℕ) : Prop :=
  ∃ h : i < l.length, l[i].key = k ∧ ∀ j (hj : j < i), (l[j]'(by omega)).key ≠ k

@[step]
theorem log.contains_key_loop_spec (v : Slice Key) (k : Key) (i : Usize) (hi : i.val ≤ v.length) :
    log.contains_key_loop v k i ⦃ b => b = true ↔ k ∈ v.val.drop i.val ⦄ := by
  unfold log.contains_key_loop
  simp only []
  split
  · step as ⟨ y, hy ⟩
    have hd : v.val.drop i.val = y :: v.val.drop (i.val + 1) := by
      rw [hy]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok, hd]; simp only [true_iff, List.mem_cons]; exact Or.inl (hb.1 ‹_›).symm
    · step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi3]
      simp only [List.mem_cons]
      constructor
      · exact Or.inr
      · rintro (h | h)
        · exact absurd (hb.2 h.symm) ‹_›
        · exact h
  · have : v.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem log.contains_key_spec (v : Slice Key) (k : Key) :
    log.contains_key v k ⦃ b => b = true ↔ k ∈ v.val ⦄ := by
  unfold log.contains_key
  step*
  simp_all

@[step]
theorem log.in_names_loop_spec (v : Slice username.Name) (n : Slice U8) (i : Usize)
    (hi : i.val ≤ v.length) :
    log.in_names_loop v n i ⦃ b => b = true ↔ ∃ x ∈ v.val.drop i.val, x.bytes.val = n.val ⦄ := by
  unfold log.in_names_loop
  simp only []
  split
  · step as ⟨ y, hy ⟩
    have hd : v.val.drop i.val = y :: v.val.drop (i.val + 1) := by
      rw [hy]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ s, hs ⟩
    step as ⟨ b, hb ⟩
    rw [hs] at hb
    split
    · rw [WP.spec_ok, hd]; simp only [true_iff, List.mem_cons]
      exact ⟨y, Or.inl rfl, hb.1 ‹_›⟩
    · step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi3]
      simp only [List.mem_cons]
      constructor
      · rintro ⟨x, hx, he⟩; exact ⟨x, Or.inr hx, he⟩
      · rintro ⟨x, hx | hx, he⟩
        · subst hx; exact absurd (hb.2 he) ‹_›
        · exact ⟨x, hx, he⟩
  · have : v.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem log.in_names_spec (v : Slice username.Name) (n : Slice U8) :
    log.in_names v n ⦃ b => b = true ↔ ∃ x ∈ v.val, x.bytes.val = n.val ⦄ := by
  unfold log.in_names
  step*
  simp_all

/-- `holds` is `Holds`. -/
@[step]
theorem log.holds_spec (a : log.Account) (n : Slice U8) :
    log.holds a n ⦃ b => b = true ↔ Holds a n.val ⦄ := by
  unfold log.holds Holds
  step as ⟨ s, hs ⟩
  step as ⟨ b, hb ⟩
  rw [hs] at hb
  split
  · rw [WP.spec_ok]; simp only [true_iff]; exact Or.inl (hb.1 ‹_›)
  · step as ⟨ c, hc ⟩
    simp only [Vec.deref_val] at hc
    rw [hc]
    constructor
    · exact Or.inr
    · rintro (h | h)
      · exact absurd (hb.2 h) ‹_›
      · exact h

@[step]
theorem log.holder_loop_spec (l : Slice log.Account) (n : Slice U8) (i : Usize)
    (hi : i.val ≤ l.length) :
    log.holder_loop l n i ⦃ r => match r with
      | none => ∀ j (h : j < l.length), i.val ≤ j → ¬ Holds l.val[j] n.val
      | some x => i.val ≤ x.val ∧ ∃ h : x.val < l.length, Holds l.val[x.val] n.val ⦄ := by
  unfold log.holder_loop
  simp only []
  split
  · step as ⟨ a, ha ⟩
    step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok]; simp only [le_refl, true_and]
      exact ⟨by scalar_tac, by rw [← ha]; exact hb.1 ‹_›⟩
    · step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rcases r with _ | x
      · intro j hj hij
        rcases Nat.lt_or_ge j (i.val + 1) with h | h
        · have : j = i.val := by omega
          subst this; rw [← ha]; exact fun h => ‹¬ b = true› (hb.2 h)
        · exact hr j hj (by omega)
      · exact ⟨by omega, hr.2⟩
  · rw [WP.spec_ok]; intro j hj hij; scalar_tac
termination_by l.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `holder`: none exactly when no account holds the name; else one that does. -/
@[step]
theorem log.holder_spec (l : Slice log.Account) (n : Slice U8) :
    log.holder l n ⦃ r => match r with
      | none => ∀ a ∈ l.val, ¬ Holds a n.val
      | some x => ∃ h : x.val < l.length, Holds l.val[x.val] n.val ⦄ := by
  unfold log.holder
  step as ⟨ r, hr ⟩
  rcases r with _ | x
  · intro a ha
    obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem ha
    exact hr j hj (by simp)
  · exact hr.2

@[step]
theorem log.account_of_loop_spec (l : Slice log.Account) (k : Key) (i : Usize)
    (hi : i.val ≤ l.length) (hpre : ∀ j (h : j < l.length), j < i.val → l.val[j].key ≠ k) :
    log.account_of_loop l k i ⦃ r => match r with
      | none => ∀ a ∈ l.val, a.key ≠ k
      | some x => FirstKey l.val k x.val ⦄ := by
  unfold log.account_of_loop
  simp only []
  split
  · step as ⟨ a, ha ⟩
    step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok]
      exact ⟨by scalar_tac, by rw [← ha]; exact hb.1 ‹_›, fun j hj => hpre j (by scalar_tac) hj⟩
    · step as ⟨ i3, hi3 ⟩
      have hpre' : ∀ j (h : j < l.length), j < i3.val → l.val[j].key ≠ k := by
        intro j hj hji
        rcases Nat.lt_or_ge j i.val with h | h
        · exact hpre j hj h
        · have : j = i.val := by scalar_tac
          subst this; rw [← ha]; exact fun h => ‹¬ b = true› (hb.2 h)
      step
      all_goals first | scalar_tac | exact hpre'
  · rw [WP.spec_ok]
    intro a ha
    obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem ha
    exact hpre j hj (by scalar_tac)
termination_by l.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `account_of`: none exactly when no account has the key; else the first that has it. -/
@[step]
theorem log.account_of_spec (l : Slice log.Account) (k : Key) :
    log.account_of l k ⦃ r => match r with
      | none => ∀ a ∈ l.val, a.key ≠ k
      | some x => FirstKey l.val k x.val ⦄ := by
  unfold log.account_of
  exact log.account_of_loop_spec l k 0#usize (by simp) (by intro j _ h; simp at h)

/-- The last sequence number a key used: its first counter's, else 0. -/
def lastOf (l : List log.Counter) (k : Key) : U64 :=
  match l.find? (fun c => decide (c.key = k)) with
  | some c => c.last
  | none => 0#u64

@[step]
theorem log.last_seq_loop_spec (l : Slice log.Counter) (k : Key) (i : Usize)
    (hi : i.val ≤ l.length) (hpre : ∀ j (h : j < l.length), j < i.val → l.val[j].key ≠ k) :
    log.last_seq_loop l k i ⦃ r => r = lastOf l.val k ⦄ := by
  unfold log.last_seq_loop
  simp only []
  split
  · step as ⟨ c, hc ⟩
    step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok]
      unfold lastOf
      have hil : i.val < l.val.length := by scalar_tac
      rw [List.find?_eq_some_iff_getElem.2 ⟨by simpa using hb.1 ‹_›, i.val, hil, by rw [hc],
        fun j hj => by simpa using hpre j (by omega) hj⟩]
    · step as ⟨ i3, hi3 ⟩
      have hpre' : ∀ j (h : j < l.length), j < i3.val → l.val[j].key ≠ k := by
        intro j hj hji
        rcases Nat.lt_or_ge j i.val with h | h
        · exact hpre j hj h
        · have : j = i.val := by scalar_tac
          subst this; rw [← hc]; exact fun h => ‹¬ b = true› (hb.2 h)
      step
      all_goals first | scalar_tac | exact hpre'
  · rw [WP.spec_ok]
    unfold lastOf
    rw [List.find?_eq_none.2]
    intro c hc
    obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hc
    simpa using hpre j hj (by scalar_tac)
termination_by l.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem log.last_seq_spec (l : Slice log.Counter) (k : Key) :
    log.last_seq l k ⦃ r => r = lastOf l.val k ⦄ := by
  unfold log.last_seq
  exact log.last_seq_loop_spec l k 0#usize (by simp) (by intro j _ h; simp at h)

@[step]
theorem log.request_by_spec (r : log.Request) (k : Key) :
    log.request_by r k ⦃ b => b = true ↔ r.by = k ⦄ := by
  unfold log.request_by; step*

@[step]
theorem log.request_for_spec (r : log.Request) (k : Key) :
    log.request_for r k ⦃ b => b = true ↔ r.key = k ⦄ := by
  unfold log.request_for; step*

/-- Requests made by `k`. -/
def openBy (l : List log.Request) (k : Key) : ℕ := (l.filter fun r => decide (r.by = k)).length

@[step]
theorem log.open_requests_loop_spec (v : Slice log.Request) (k : Key) (n i : Usize)
    (hi : i.val ≤ v.length) (hn : n.val = openBy (v.val.take i.val) k) :
    log.open_requests_loop v k n i ⦃ r => r.val = openBy v.val k ⦄ := by
  unfold log.open_requests_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have ht : v.val.take (i.val + 1) = v.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hle : openBy (v.val.take i.val) k ≤ i.val := by
      unfold openBy; exact (List.length_filter_le _ _).trans (by simp)
    step as ⟨ b, hb ⟩
    have hb2 : (if b = true then n + 1#usize else ok n) ⦃ n1 =>
        n1.val = openBy (v.val.take (i.val + 1)) k ⦄ := by
      rw [ht]; unfold openBy; rw [List.filter_append, List.length_append]
      split
      · have hxk : x.by = k := hb.1 ‹_›
        step as ⟨ n1, hn1 ⟩
        all_goals first | scalar_tac | (rw [hn1, hn]; unfold openBy; simp [hxk])
      · have hxk : ¬ x.by = k := fun h => ‹¬ b = true› (hb.2 h)
        rw [WP.spec_ok, hn]; unfold openBy; simp [hxk]
    step with hb2 as ⟨ n1, hn1 ⟩
    step as ⟨ i3, hi3 ⟩
    step
    all_goals first | scalar_tac | (rw [hi3]; exact hn1)
  · rw [WP.spec_ok, hn]
    have : v.val.take i.val = v.val := by simp; scalar_tac
    rw [this]
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem log.open_requests_spec (v : Slice log.Request) (k : Key) :
    log.open_requests v k ⦃ r => r.val = openBy v.val k ⦄ := by
  unfold log.open_requests
  exact log.open_requests_loop_spec v k 0#usize 0#usize (by simp) (by simp [openBy])

@[step]
theorem log.without_requests_loop_spec (v : Slice log.Request) (k : Key)
    (out : alloc.vec.Vec log.Request) (i : Usize) (hi : i.val ≤ v.length)
    (hout : out.val = (v.val.take i.val).filter fun r => decide (r.key ≠ k)) :
    log.without_requests_loop v k out i ⦃ r => r.val = v.val.filter fun r => decide (r.key ≠ k) ⦄ := by
  unfold log.without_requests_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have ht : v.val.take (i.val + 1) = v.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hle : out.length ≤ i.val := by
      simp only [alloc.vec.Vec.length, hout]; exact (List.length_filter_le _ _).trans (by simp)
    step as ⟨ b, hb ⟩
    have hb2 : (if b = true then ok out else alloc.vec.Vec.push out x) ⦃ o1 =>
        o1.val = (v.val.take (i.val + 1)).filter fun r => decide (r.key ≠ k) ⦄ := by
      rw [ht, List.filter_append]
      split
      · have hxk : x.key = k := hb.1 ‹_›
        rw [WP.spec_ok, hout]; simp [hxk]
      · have hxk : ¬ x.key = k := fun h => ‹¬ b = true› (hb.2 h)
        step as ⟨ o1, ho1 ⟩
        all_goals first | scalar_tac | (rw [ho1, hout]; simp [hxk])
    step with hb2 as ⟨ o1, ho1 ⟩
    step as ⟨ i3, hi3 ⟩
    step
    all_goals first | scalar_tac | (rw [hi3]; exact ho1)
  · rw [WP.spec_ok, hout]
    have : v.val.take i.val = v.val := by simp; scalar_tac
    rw [this]
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `without_requests` drops exactly the requests for `k`. -/
@[step]
theorem log.without_requests_spec (v : Slice log.Request) (k : Key) :
    log.without_requests v k ⦃ r => r.val = v.val.filter fun r => decide (r.key ≠ k) ⦄ := by
  unfold log.without_requests
  exact log.without_requests_loop_spec v k _ 0#usize (by simp) (by simp)

@[step]
theorem log.requested_loop_spec (v : Slice log.Request) (k : Key) (i : Usize)
    (hi : i.val ≤ v.length) :
    log.requested_loop v k i ⦃ b => b = true ↔ ∃ r ∈ v.val.drop i.val, r.key = k ⦄ := by
  unfold log.requested_loop
  simp only []
  split
  · step as ⟨ y, hy ⟩
    have hd : v.val.drop i.val = y :: v.val.drop (i.val + 1) := by
      rw [hy]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok, hd]; simp only [true_iff, List.mem_cons]
      exact ⟨y, Or.inl rfl, hb.1 ‹_›⟩
    · step as ⟨ i3, hi3 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi3]
      simp only [List.mem_cons]
      constructor
      · rintro ⟨x, hx, he⟩; exact ⟨x, Or.inr hx, he⟩
      · rintro ⟨x, hx | hx, he⟩
        · subst hx; exact absurd (hb.2 he) ‹_›
        · exact ⟨x, hx, he⟩
  · have : v.val.drop i.val = [] := by simp; scalar_tac
    simp [this]
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem log.requested_spec (v : Slice log.Request) (k : Key) :
    log.requested v k ⦃ b => b = true ↔ ∃ r ∈ v.val, r.key = k ⦄ := by
  unfold log.requested
  step*
  simp_all

/-- `is_removed`: the key is on the removed list. -/
@[step]
theorem log.is_removed_spec (s : log.Names) (k : Key) :
    log.is_removed s k ⦃ b => b = true ↔ k ∈ s.removed.val ⦄ := by
  unfold log.is_removed
  step*
  simp_all

@[step]
theorem log.without_key_loop_spec (v : Slice Key) (k : Key)
    (out : alloc.vec.Vec Key) (i : Usize) (hi : i.val ≤ v.length)
    (hout : out.val = (v.val.take i.val).filter fun x => decide (x ≠ k)) :
    log.without_key_loop v k out i ⦃ r => r.val = v.val.filter fun x => decide (x ≠ k) ⦄ := by
  unfold log.without_key_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have ht : v.val.take (i.val + 1) = v.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hle : out.length ≤ i.val := by
      simp only [alloc.vec.Vec.length, hout]; exact (List.length_filter_le _ _).trans (by simp)
    step as ⟨ b, hb ⟩
    have hb2 : (if b = true then ok out else alloc.vec.Vec.push out x) ⦃ o1 =>
        o1.val = (v.val.take (i.val + 1)).filter fun y => decide (y ≠ k) ⦄ := by
      rw [ht, List.filter_append]
      split
      · have hxk : x = k := hb.1 ‹_›
        rw [WP.spec_ok, hout]; simp [hxk]
      · have hxk : ¬ x = k := fun h => ‹¬ b = true› (hb.2 h)
        step as ⟨ o1, ho1 ⟩
        all_goals first | scalar_tac | (rw [ho1, hout]; simp [hxk])
    step with hb2 as ⟨ o1, ho1 ⟩
    step as ⟨ i3, hi3 ⟩
    step
    all_goals first | scalar_tac | (rw [hi3]; exact ho1)
  · rw [WP.spec_ok, hout]
    have : v.val.take i.val = v.val := by simp; scalar_tac
    rw [this]
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `without_key` drops exactly the key `k`, keeping the order. -/
@[step]
theorem log.without_key_spec (v : Slice Key) (k : Key) :
    log.without_key v k ⦃ r => r.val = v.val.filter fun x => decide (x ≠ k) ⦄ := by
  unfold log.without_key
  exact log.without_key_loop_spec v k _ 0#usize (by simp) (by simp)

/-- Admin: the owner's key, or the first account with the key has the admin flag. -/
def IsAdmin (s : log.Names) (k : Key) : Prop :=
  s.owner = k ∨ ∃ i, FirstKey s.accounts.val k i ∧ ∃ h : i < s.accounts.length,
    s.accounts.val[i].admin = true

theorem firstKey_unique {l : List log.Account} {k : Key} {i j : ℕ}
    (hi : FirstKey l k i) (hj : FirstKey l k j) : i = j := by
  obtain ⟨hi1, hik, hib⟩ := hi
  obtain ⟨hj1, hjk, hjb⟩ := hj
  rcases Nat.lt_trichotomy i j with h | h | h
  · exact absurd hik (hjb i h)
  · exact h
  · exact absurd hjk (hib j h)

@[step]
theorem log.is_admin_spec (s : log.Names) (k : Key) :
    log.is_admin s k ⦃ b => b = true ↔ IsAdmin s k ⦄ := by
  unfold log.is_admin IsAdmin
  step as ⟨ b, hb ⟩
  split
  · rw [WP.spec_ok]; simp only [true_iff]; exact Or.inl (hb.1 ‹_›)
  · step as ⟨ o, ho ⟩
    simp only [Vec.deref_val] at ho
    rcases o with _ | x
    · rw [WP.spec_ok]; simp only [Bool.false_eq_true, false_iff, not_or, not_exists, not_and]
      refine ⟨fun h => ‹¬ b = true› (hb.2 h), fun i hi => ?_⟩
      obtain ⟨h, hk, -⟩ := hi
      exact absurd hk (ho _ (List.getElem_mem h))
    · obtain ⟨hx, hxk, hxb⟩ := ho
      step as ⟨ a, ha ⟩
      constructor
      · intro h; exact Or.inr ⟨x.val, ⟨hx, hxk, hxb⟩, hx, by rw [← h]; simp [ha]⟩
      · rintro (h | ⟨i, hi, hl, hadm⟩)
        · exact absurd (hb.2 h) ‹_›
        · have := firstKey_unique hi ⟨hx, hxk, hxb⟩
          subst this; rw [ha]; simpa using hadm

@[step]
theorem log.may_join_spec (s : log.Names) (k : Key) :
    log.may_join s k ⦃ b => b = true ↔ s.owner = k ∨ k ∈ s.invited.val ⦄ := by
  unfold log.may_join
  step as ⟨ b, hb ⟩
  split
  · rw [WP.spec_ok]; simp only [true_iff]; exact Or.inl (hb.1 ‹_›)
  · step as ⟨ c, hc ⟩
    simp only [Vec.deref_val] at hc
    rw [hc]
    exact ⟨Or.inr, fun h => h.elim (fun h => absurd (hb.2 h) ‹_›) id⟩

@[step]
theorem log.new_names_spec (o : Key) :
    log.new_names o ⦃ s => s.owner = o ∧ s.accounts.val = [] ∧ s.invited.val = [] ∧
      s.requests.val = [] ∧ s.proposed.val = [] ∧ s.counters.val = [] ∧ s.now.val = 0 ∧
      s.removed.val = [] ∧ s.guest_invites.val = [] ⦄ := by
  unfold log.new_names
  simp


/-! Guests (docs/design/games.md, Guests): their invites and accounts. -/

@[step]
theorem log.guest_invite_for_spec (g : log.GuestInvite) (k : Key) :
    log.guest_invite_for g k ⦃ b => b = true ↔ g.key = k ⦄ := by
  unfold log.guest_invite_for; step*

@[step]
theorem log.guest_invite_by_spec (g : log.GuestInvite) (k : Key) :
    log.guest_invite_by g k ⦃ b => b = true ↔ g.by = k ⦄ := by
  unfold log.guest_invite_by; step*

/-- The open guest invite of `k`: the first one for its key. -/
def giOf (l : List log.GuestInvite) (k : Key) : Option log.GuestInvite :=
  l.find? fun g => decide (g.key = k)

@[step]
theorem log.guest_invite_of_loop_spec (v : Slice log.GuestInvite) (k : Key) (i : Usize)
    (hi : i.val ≤ v.length) (hpre : ∀ j (h : j < v.length), j < i.val → v.val[j].key ≠ k) :
    log.guest_invite_of_loop v k i ⦃ r => match r with
      | none => giOf v.val k = none
      | some x => ∃ h : x.val < v.length, giOf v.val k = some v.val[x.val] ⦄ := by
  unfold log.guest_invite_of_loop
  simp only []
  split
  · step as ⟨ c, hc ⟩
    step as ⟨ b, hb ⟩
    split
    · rw [WP.spec_ok]
      have hil : i.val < v.val.length := by scalar_tac
      refine ⟨by scalar_tac, ?_⟩
      unfold giOf
      rw [List.find?_eq_some_iff_getElem.2 ⟨by rw [← hc]; simpa using hb.1 ‹_›, i.val, hil, rfl,
        fun j hj => by simpa using hpre j (by omega) hj⟩]
    · step as ⟨ i3, hi3 ⟩
      have hpre' : ∀ j (h : j < v.length), j < i3.val → v.val[j].key ≠ k := by
        intro j hj hji
        rcases Nat.lt_or_ge j i.val with h | h
        · exact hpre j hj h
        · have : j = i.val := by scalar_tac
          subst this; rw [← hc]; exact fun h => ‹¬ b = true› (hb.2 h)
      step
      all_goals first | scalar_tac | exact hpre'
  · rw [WP.spec_ok]
    unfold giOf
    rw [List.find?_eq_none.2]
    intro c hc
    obtain ⟨j, hj, rfl⟩ := List.getElem_of_mem hc
    simpa using hpre j hj (by scalar_tac)
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem log.guest_invite_of_spec (v : Slice log.GuestInvite) (k : Key) :
    log.guest_invite_of v k ⦃ r => match r with
      | none => giOf v.val k = none
      | some x => ∃ h : x.val < v.length, giOf v.val k = some v.val[x.val] ⦄ := by
  unfold log.guest_invite_of
  exact log.guest_invite_of_loop_spec v k 0#usize (by simp) (by intro j _ h; simp at h)

/-- Guest invites by `k` still open at `t`. -/
def openGuests (l : List log.GuestInvite) (k : Key) (t : U64) : ℕ :=
  (l.filter fun g => decide (g.by = k) && decide (t.val < g.until.val)).length

@[step]
theorem log.open_guest_invites_loop_spec (v : Slice log.GuestInvite) (k : Key) (t : U64)
    (n i : Usize) (hi : i.val ≤ v.length) (hn : n.val = openGuests (v.val.take i.val) k t) :
    log.open_guest_invites_loop v k t n i ⦃ r => r.val = openGuests v.val k t ⦄ := by
  unfold log.open_guest_invites_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have ht : v.val.take (i.val + 1) = v.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hle : openGuests (v.val.take i.val) k t ≤ i.val := by
      unfold openGuests; exact (List.length_filter_le _ _).trans (by simp)
    step as ⟨ b, hb ⟩
    have hb2 : (if b = true then (if t < x.until then n + 1#usize else ok n) else ok n) ⦃ n1 =>
        n1.val = openGuests (v.val.take (i.val + 1)) k t ⦄ := by
      rw [ht]; unfold openGuests; rw [List.filter_append, List.length_append]
      split
      · have hxk : x.by = k := hb.1 ‹_›
        split
        · have hlt : t.val < x.until.val := by scalar_tac
          step as ⟨ n1, hn1 ⟩
          all_goals first | scalar_tac | (rw [hn1, hn]; unfold openGuests; simp [hxk, hlt])
        · have hlt : ¬ t.val < x.until.val := by scalar_tac
          rw [WP.spec_ok, hn]; unfold openGuests; simp [hxk, hlt]
      · have hxk : ¬ x.by = k := fun h => ‹¬ b = true› (hb.2 h)
        rw [WP.spec_ok, hn]; unfold openGuests; simp [hxk]
    step with hb2 as ⟨ n1, hn1 ⟩
    step as ⟨ i3, hi3 ⟩
    step
    all_goals first | scalar_tac | (rw [hi3]; exact hn1)
  · rw [WP.spec_ok, hn]
    have : v.val.take i.val = v.val := by simp; scalar_tac
    rw [this]
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem log.open_guest_invites_spec (v : Slice log.GuestInvite) (k : Key) (t : U64) :
    log.open_guest_invites v k t ⦃ r => r.val = openGuests v.val k t ⦄ := by
  unfold log.open_guest_invites
  exact log.open_guest_invites_loop_spec v k t 0#usize 0#usize (by simp) (by simp [openGuests])

/-- A guest's account, brought in by `k`. -/
def kindBy (k : Key) : log.Kind → Bool
  | .Guest b => decide (b = k)
  | _ => false

@[step]
theorem log.guest_by_spec (a : log.Account) (k : Key) :
    log.guest_by a k ⦃ b => b = kindBy k a.kind ⦄ := by
  unfold log.guest_by kindBy
  split <;> rename_i heq <;> simp only [heq]
  · simp only [WP.spec_ok]
  · simp only [WP.spec_ok]
  · step as ⟨ b, hb ⟩
    cases b <;> simp_all

/-- Live guests `k` brought in: guests' accounts by `k`, not closed or removed. -/
def guestsOf (s : log.Names) (k : Key) : ℕ :=
  (s.accounts.val.filter fun a => kindBy k a.kind && decide (a.key ∉ s.removed.val)).length

def guestsIn (s : log.Names) (l : List log.Account) (k : Key) : ℕ :=
  (l.filter fun a => kindBy k a.kind && decide (a.key ∉ s.removed.val)).length

@[step]
theorem log.guests_of_loop_spec (s : log.Names) (k : Key) (n i : Usize)
    (hi : i.val ≤ s.accounts.length) (hn : n.val = guestsIn s (s.accounts.val.take i.val) k) :
    log.guests_of_loop s k n i ⦃ r => r.val = guestsOf s k ⦄ := by
  unfold log.guests_of_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have ht : s.accounts.val.take (i.val + 1) = s.accounts.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hle : guestsIn s (s.accounts.val.take i.val) k ≤ i.val := by
      unfold guestsIn; exact (List.length_filter_le _ _).trans (by simp)
    step as ⟨ b, hb ⟩
    have hb2 : (if b = true then (log.is_removed s x.key >>= fun b1 =>
        if b1 = true then ok n else n + 1#usize) else ok n) ⦃ n1 =>
        n1.val = guestsIn s (s.accounts.val.take (i.val + 1)) k ⦄ := by
      rw [ht]; unfold guestsIn; rw [List.filter_append, List.length_append]
      split
      · have hxk : kindBy k x.kind = true := by rw [← hb]; assumption
        step as ⟨ r, hr ⟩
        split
        · have hrm : x.key ∈ s.removed.val := hr.1 ‹_›
          rw [WP.spec_ok, hn]; unfold guestsIn; simp [hxk, hrm]
        · have hrm : x.key ∉ s.removed.val := fun h => ‹¬ r = true› (hr.2 h)
          step as ⟨ n1, hn1 ⟩
          all_goals first | scalar_tac | (rw [hn1, hn]; unfold guestsIn; simp [hxk, hrm])
      · have hxk : kindBy k x.kind = false := by rw [← hb]; simpa using ‹¬ b = true›
        rw [WP.spec_ok, hn]; unfold guestsIn; simp [hxk]
    step with hb2 as ⟨ n1, hn1 ⟩
    step as ⟨ i3, hi3 ⟩
    step
    all_goals first | scalar_tac | (rw [hi3]; exact hn1)
  · rw [WP.spec_ok, hn]
    have : s.accounts.val.take i.val = s.accounts.val := by simp; scalar_tac
    rw [this]; rfl
termination_by s.accounts.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem log.guests_of_spec (s : log.Names) (k : Key) :
    log.guests_of s k ⦃ r => r.val = guestsOf s k ⦄ := by
  unfold log.guests_of
  exact log.guests_of_loop_spec s k 0#usize 0#usize (by simp) (by simp [guestsIn])

theorem guestsOf_le (s : log.Names) (k : Key) : guestsOf s k ≤ s.accounts.val.length := by
  unfold guestsOf; exact List.length_filter_le _ _

@[step]
theorem log.without_guest_invite_loop_spec (v : Slice log.GuestInvite) (k : Key)
    (out : alloc.vec.Vec log.GuestInvite) (i : Usize) (hi : i.val ≤ v.length)
    (hout : out.val = (v.val.take i.val).filter fun g => decide (g.key ≠ k)) :
    log.without_guest_invite_loop v k out i ⦃ r => r.val = v.val.filter fun g => decide (g.key ≠ k) ⦄ := by
  unfold log.without_guest_invite_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have ht : v.val.take (i.val + 1) = v.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hle : out.length ≤ i.val := by
      simp only [alloc.vec.Vec.length, hout]; exact (List.length_filter_le _ _).trans (by simp)
    step as ⟨ b, hb ⟩
    have hb2 : (if b = true then ok out else alloc.vec.Vec.push out x) ⦃ o1 =>
        o1.val = (v.val.take (i.val + 1)).filter fun g => decide (g.key ≠ k) ⦄ := by
      rw [ht, List.filter_append]
      split
      · have hxk : x.key = k := hb.1 ‹_›
        rw [WP.spec_ok, hout]; simp [hxk]
      · have hxk : ¬ x.key = k := fun h => ‹¬ b = true› (hb.2 h)
        step as ⟨ o1, ho1 ⟩
        all_goals first | scalar_tac | (rw [ho1, hout]; simp [hxk])
    step with hb2 as ⟨ o1, ho1 ⟩
    step as ⟨ i3, hi3 ⟩
    step
    all_goals first | scalar_tac | (rw [hi3]; exact ho1)
  · rw [WP.spec_ok, hout]
    have : v.val.take i.val = v.val := by simp; scalar_tac
    rw [this]
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem log.without_guest_invite_spec (v : Slice log.GuestInvite) (k : Key) :
    log.without_guest_invite v k ⦃ r => r.val = v.val.filter fun g => decide (g.key ≠ k) ⦄ := by
  unfold log.without_guest_invite
  exact log.without_guest_invite_loop_spec v k _ 0#usize (by simp) (by simp)

@[step]
theorem log.without_guest_invites_by_loop_spec (v : Slice log.GuestInvite) (k : Key)
    (out : alloc.vec.Vec log.GuestInvite) (i : Usize) (hi : i.val ≤ v.length)
    (hout : out.val = (v.val.take i.val).filter fun g => decide (g.by ≠ k)) :
    log.without_guest_invites_by_loop v k out i ⦃ r => r.val = v.val.filter fun g => decide (g.by ≠ k) ⦄ := by
  unfold log.without_guest_invites_by_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have ht : v.val.take (i.val + 1) = v.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hle : out.length ≤ i.val := by
      simp only [alloc.vec.Vec.length, hout]; exact (List.length_filter_le _ _).trans (by simp)
    step as ⟨ b, hb ⟩
    have hb2 : (if b = true then ok out else alloc.vec.Vec.push out x) ⦃ o1 =>
        o1.val = (v.val.take (i.val + 1)).filter fun g => decide (g.by ≠ k) ⦄ := by
      rw [ht, List.filter_append]
      split
      · have hxk : x.by = k := hb.1 ‹_›
        rw [WP.spec_ok, hout]; simp [hxk]
      · have hxk : ¬ x.by = k := fun h => ‹¬ b = true› (hb.2 h)
        step as ⟨ o1, ho1 ⟩
        all_goals first | scalar_tac | (rw [ho1, hout]; simp [hxk])
    step with hb2 as ⟨ o1, ho1 ⟩
    step as ⟨ i3, hi3 ⟩
    step
    all_goals first | scalar_tac | (rw [hi3]; exact ho1)
  · rw [WP.spec_ok, hout]
    have : v.val.take i.val = v.val := by simp; scalar_tac
    rw [this]
termination_by v.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem log.without_guest_invites_by_spec (v : Slice log.GuestInvite) (k : Key) :
    log.without_guest_invites_by v k ⦃ r => r.val = v.val.filter fun g => decide (g.by ≠ k) ⦄ := by
  unfold log.without_guest_invites_by
  exact log.without_guest_invites_by_loop_spec v k _ 0#usize (by simp) (by simp)

/-- An invited key whose open guest invite `k` made: it goes when `k` is removed. -/
def goneWith (v : List log.GuestInvite) (k : Key) (x : Key) : Bool :=
  match giOf v x with
  | some g => decide (g.by = k)
  | none => false

@[step]
theorem log.without_invited_guests_of_loop_spec (inv : Slice Key) (v : Slice log.GuestInvite)
    (k : Key) (out : alloc.vec.Vec Key) (i : Usize) (hi : i.val ≤ inv.length)
    (hout : out.val = (inv.val.take i.val).filter fun x => !goneWith v.val k x) :
    log.without_invited_guests_of_loop inv v k out i ⦃ r =>
      r.val = inv.val.filter fun x => !goneWith v.val k x ⦄ := by
  unfold log.without_invited_guests_of_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have ht : inv.val.take (i.val + 1) = inv.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hle : out.length ≤ i.val := by
      simp only [alloc.vec.Vec.length, hout]; exact (List.length_filter_le _ _).trans (by simp)
    step as ⟨ o, ho ⟩
    have hg : (match o with
        | none => ok false
        | some j => do
          let gi ← Slice.index_usize v j
          log.guest_invite_by gi k) ⦃ g => g = goneWith v.val k x ⦄ := by
      rcases o with _ | j
      · simp only [WP.spec_ok]; unfold goneWith; rw [ho]
      · obtain ⟨hj, hjf⟩ := ho
        simp only []
        step as ⟨ gi, hgi ⟩
        step as ⟨ c, hc ⟩
        unfold goneWith; rw [hjf, ← hgi]
        cases c <;> simp_all
    step with hg as ⟨ g, hgv ⟩
    have hb2 : (if g = true then ok out else alloc.vec.Vec.push out x) ⦃ o1 =>
        o1.val = (inv.val.take (i.val + 1)).filter fun y => !goneWith v.val k y ⦄ := by
      rw [ht, List.filter_append]
      split
      · have hgx : goneWith v.val k x = true := by rw [← hgv]; assumption
        rw [WP.spec_ok, hout]; simp [hgx]
      · have hgx : goneWith v.val k x = false := by rw [← hgv]; simpa using ‹¬ g = true›
        step as ⟨ o1, ho1 ⟩
        all_goals first | scalar_tac | (rw [ho1, hout]; simp [hgx])
    step with hb2 as ⟨ o1, ho1 ⟩
    step as ⟨ i3, hi3 ⟩
    step
    all_goals first | scalar_tac | (rw [hi3]; exact ho1)
  · rw [WP.spec_ok, hout]
    have : inv.val.take i.val = inv.val := by simp; scalar_tac
    rw [this]
termination_by inv.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem log.without_invited_guests_of_spec (inv : Slice Key) (v : Slice log.GuestInvite) (k : Key) :
    log.without_invited_guests_of inv v k ⦃ r => r.val = inv.val.filter fun x => !goneWith v.val k x ⦄ := by
  unfold log.without_invited_guests_of
  exact log.without_invited_guests_of_loop_spec inv v k _ 0#usize (by simp) (by simp)

/-- A guest's account. -/
def IsGuestAcc (a : log.Account) : Prop := ∃ b, a.kind = log.Kind.Guest b

/-- An organisation's account. -/
def IsOrg (a : log.Account) : Prop := ∃ f, a.kind = log.Kind.Organisation f

@[step]
theorem log.is_guest_account_spec (a : log.Account) :
    log.is_guest_account a ⦃ b => b = true ↔ IsGuestAcc a ⦄ := by
  unfold log.is_guest_account IsGuestAcc
  cases h : a.kind <;> simp

@[step]
theorem log.is_org_spec (a : log.Account) : log.is_org a ⦃ b => b = true ↔ IsOrg a ⦄ := by
  unfold log.is_org IsOrg
  cases h : a.kind <;> simp

theorem saturating_add_val (x y : U64) :
    (core.num.U64.saturating_add x y).val = min U64.max (x.val + y.val) := by
  simp only [core.num.U64.saturating_add, UScalar.saturating_add, UScalar.val]
  simp [U64.max, U64.numBits]

@[step]
theorem log.GUEST_WINDOW_spec : log.GUEST_WINDOW ⦃ r => r.val = 30 * 24 * 60 * 60 ⦄ := by
  unfold log.GUEST_WINDOW
  step*

/-- Guest accounts by `k` claimed in the 30 days (saturating) before `t`, gone ones included. -/
def recentIn (l : List log.Account) (k : Key) (t : U64) : ℕ :=
  (l.filter fun a => kindBy k a.kind && decide (t.val < min U64.max (a.seen.val + 2592000))).length

def recentGuests (s : log.Names) (k : Key) (t : U64) : ℕ := recentIn s.accounts.val k t

@[step]
theorem log.recent_guests_loop_spec (s : log.Names) (k : Key) (t : U64) (n i : Usize)
    (hi : i.val ≤ s.accounts.length) (hn : n.val = recentIn (s.accounts.val.take i.val) k t) :
    log.recent_guests_loop s k t n i ⦃ r => r.val = recentGuests s k t ⦄ := by
  unfold log.recent_guests_loop
  simp only []
  split
  · step as ⟨ x, hx ⟩
    have ht : s.accounts.val.take (i.val + 1) = s.accounts.val.take i.val ++ [x] := by
      rw [hx]; exact List.take_succ_eq_append_getElem (by scalar_tac)
    have hle : recentIn (s.accounts.val.take i.val) k t ≤ i.val := by
      unfold recentIn; exact (List.length_filter_le _ _).trans (by simp)
    step as ⟨ b, hb ⟩
    split
    · have hxk : kindBy k x.kind = true := by rw [← hb]; assumption
      step as ⟨ w, hw ⟩
      simp only [lift, bind_ok]
      have hsv := saturating_add_val x.seen w
      split
      · have h1 : t.val < (core.num.U64.saturating_add x.seen w).val := by scalar_tac
        rw [hsv, hw] at h1
        have hlt : t.val < min U64.max (x.seen.val + 2592000) := by simpa using h1
        have hA := (lt_min_iff.mp hlt).1
        have hB := (lt_min_iff.mp hlt).2
        step as ⟨ n1, hn1 ⟩
        step as ⟨ i3, hi3 ⟩
        step
        all_goals first | scalar_tac |
          (rw [hi3, ht, hn1, hn]; simp [recentIn, hxk, hA, hB, List.filter_append])
      · have h1 : ¬ t.val < (core.num.U64.saturating_add x.seen w).val := by scalar_tac
        rw [hsv, hw] at h1
        have hlt : ¬ t.val < min U64.max (x.seen.val + 2592000) := by simpa using h1
        step as ⟨ i3, hi3 ⟩
        step
        all_goals first | scalar_tac |
          (rw [hi3, ht, hn]
           by_cases hA : t.val < U64.max
           · have hB : ¬ t.val < x.seen.val + 2592000 := fun hB => hlt (lt_min_iff.mpr ⟨hA, hB⟩)
             simp [recentIn, hxk, hA, hB, List.filter_append]
           · simp [recentIn, hxk, hA, List.filter_append])
    · have hxk : kindBy k x.kind = false := by rw [← hb]; simpa using ‹¬ b = true›
      step as ⟨ i3, hi3 ⟩
      step
      all_goals first | scalar_tac |
        (rw [hi3, ht, hn]; simp [recentIn, hxk, List.filter_append])
  · rw [WP.spec_ok, hn]
    have : s.accounts.val.take i.val = s.accounts.val := by simp; scalar_tac
    rw [this]; rfl
termination_by s.accounts.length - i.val
decreasing_by all_goals scalar_decr_tac

@[step]
theorem log.recent_guests_spec (s : log.Names) (k : Key) (t : U64) :
    log.recent_guests s k t ⦃ r => r.val = recentGuests s k t ⦄ := by
  unfold log.recent_guests
  exact log.recent_guests_loop_spec s k t 0#usize 0#usize (by simp) (by simp [recentIn])

end AccountsCore
