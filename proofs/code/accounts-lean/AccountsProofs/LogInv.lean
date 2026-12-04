import AccountsProofs.LogApply
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace AccountsCore

/-! What `apply` keeps true: no two accounts hold one name, keys distinct, every name held
valid, at most 5 earlier names per account and 5 open requests per member. -/

def AccInv (l : List log.Account) : Prop :=
  l.Pairwise (fun a b => a.key ≠ b.key ∧ ∀ x, Holds a x → ¬ Holds b x) ∧
  ∀ a ∈ l, (∀ x, Holds a x → Accounts.StandingName (x.map (·.val))) ∧ a.old.val.length ≤ 5

def ReqInv (r : List log.Request) : Prop := ∀ k, openBy r k ≤ 5

def NamesInv (s : log.Names) : Prop := AccInv s.accounts.val ∧ ReqInv s.requests.val

theorem NamesInv.unique {s : log.Names} (h : NamesInv s) : UniqueNames s :=
  h.1.1.imp fun h => h.2

theorem accInv_iff (l : List log.Account) : AccInv l ↔
    (∀ i j (hi : i < l.length) (hj : j < l.length), i < j →
      l[i].key ≠ l[j].key ∧ ∀ x, Holds l[i] x → ¬ Holds l[j] x) ∧
    ∀ i (hi : i < l.length), (∀ x, Holds l[i] x → Accounts.StandingName (x.map (·.val))) ∧
      l[i].old.val.length ≤ 5 := by
  unfold AccInv
  rw [List.pairwise_iff_getElem]
  constructor
  · rintro ⟨h1, h2⟩; exact ⟨h1, fun i hi => h2 _ (List.getElem_mem hi)⟩
  · rintro ⟨h1, h2⟩
    refine ⟨h1, fun a ha => ?_⟩
    obtain ⟨i, hi, rfl⟩ := List.getElem_of_mem ha
    exact h2 i hi

theorem holds_new (s : log.Names) (e : log.Entry) (n : username.Name) (x : List U8) :
    Holds (newAccount s e n) x ↔ n.bytes.val = x := by
  simp [Holds, newAccount]

theorem accInv_claim {s : log.Names} {e : log.Entry} {n : username.Name}
    (hi : AccInv s.accounts.val) (h : ClaimOK s e.signer n) :
    AccInv (s.accounts.val ++ [newAccount s e n]) := by
  obtain ⟨hp, hv⟩ := hi
  obtain ⟨hn, hno, -, hfree⟩ := h
  refine ⟨List.pairwise_append.2 ⟨hp, List.pairwise_singleton _ _, ?_⟩, ?_⟩
  · intro a ha b hb
    simp only [List.mem_singleton] at hb; subst hb
    refine ⟨fun hk => hno a ha (by simpa [newAccount] using hk), fun x hx hb => ?_⟩
    rw [holds_new] at hb; subst hb
    exact hfree a ha hx
  · intro a ha
    simp only [List.mem_append, List.mem_singleton] at ha
    rcases ha with ha | rfl
    · exact hv a ha
    · refine ⟨fun x hx => ?_, by simp [newAccount]⟩
      rw [holds_new] at hx; subst hx; exact hn

theorem holds_renamed {l l' : List log.Account} {i : ℕ} {n : username.Name} {t : U64}
    (h : RenamedAt l l' i n t) (j : ℕ) (hj : j < l.length) (hj' : j < l'.length) (x : List U8)
    (hx : Holds l'[j] x) :
    (j = i ∧ x = n.bytes.val) ∨ Holds l[j] x := by
  obtain ⟨hl, hi, hsame, hk, hnm, hold, -, -, -⟩ := h
  by_cases hji : j = i
  · subst hji
    rcases hx with hx | ⟨y, hy, hyx⟩
    · left; exact ⟨rfl, by rw [← hx, hnm]⟩
    · right
      rw [hold] at hy
      simp only [List.mem_append, List.mem_singleton] at hy
      rcases hy with hy | rfl
      · exact Or.inr ⟨y, hy, hyx⟩
      · exact Or.inl hyx
  · right; rw [hsame j hj hji] at hx; exact hx

theorem accInv_rename {s : log.Names} {e : log.Entry} {n : username.Name} {v : List log.Account}
    {i : ℕ} (hi : AccInv s.accounts.val) (h : RenameOK s e.signer n e.at)
    (hf : FirstKey s.accounts.val e.signer i) (hr : RenamedAt s.accounts.val v i n e.at) :
    AccInv v := by
  obtain ⟨hn, ⟨i0, hf0, hl0, -, hra, hown⟩⟩ := h
  have := firstKey_unique hf hf0; subst this
  rw [accInv_iff] at hi ⊢
  obtain ⟨hp, hv⟩ := hi
  have hr' := hr
  obtain ⟨hl, hil, hsame, hk, hnm, hold, -, -, -⟩ := hr
  have hkey : ∀ j (hj : j < v.length), v[j].key = s.accounts.val[j].key := by
    intro j hj
    by_cases hji : j = i
    · subst hji; exact hk
    · rw [hsame j (by omega) hji]
  refine ⟨fun p q hp' hq' hpq => ⟨?_, fun x hx hy => ?_⟩, fun p hp' => ⟨fun x hx => ?_, ?_⟩⟩
  · rw [hkey p hp', hkey q hq']; exact (hp p q (by omega) (by omega) hpq).1
  · have hpl : p < s.accounts.val.length := by omega
    have hql : q < s.accounts.val.length := by omega
    rcases holds_renamed hr' p hpl hp' x hx with ⟨hpi, hxn⟩ | hx' <;>
      rcases holds_renamed hr' q hql hq' x hy with ⟨hqi, hxn2⟩ | hy'
    · omega
    · subst hxn; exact absurd (hown q hql hy') (by omega)
    · subst hxn2; exact absurd (hown p hpl hx') (by omega)
    · exact (hp p q hpl hql hpq).2 x hx' hy'
  · rcases holds_renamed hr' p (by omega) hp' x hx with ⟨-, rfl⟩ | hx'
    · exact hn
    · exact (hv p (by omega)).1 x hx'
  · by_cases hpi : p = i
    · subst hpi
      rw [hold]; simp only [List.length_append, List.length_singleton]
      have := hra.1; simp [alloc.vec.Vec.length] at this; omega
    · rw [hsame p (by omega) hpi]; exact (hv p (by omega)).2

theorem accInv_approve {l : List log.Account} {i : ℕ} (hi : AccInv l) (hil : i < l.length) :
    AccInv (l.set i { l[i] with admin := true }) := by
  rw [accInv_iff] at hi ⊢
  obtain ⟨hp, hv⟩ := hi
  have hh : ∀ j (hj : j < (l.set i { l[i] with admin := true }).length) x,
      Holds (l.set i { l[i] with admin := true })[j] x ↔ Holds (l[j]'(by simpa using hj)) x := by
    intro j hj x; rw [List.getElem_set]; split
    · subst_vars; simp [Holds]
    · rfl
  have hkk : ∀ j (hj : j < (l.set i { l[i] with admin := true }).length),
      (l.set i { l[i] with admin := true })[j].key = (l[j]'(by simpa using hj)).key := by
    intro j hj; rw [List.getElem_set]; split
    · subst_vars; rfl
    · rfl
  have hold : ∀ j (hj : j < (l.set i { l[i] with admin := true }).length),
      (l.set i { l[i] with admin := true })[j].old = (l[j]'(by simpa using hj)).old := by
    intro j hj; rw [List.getElem_set]; split
    · subst_vars; rfl
    · rfl
  refine ⟨fun p q hp' hq' hpq => ⟨?_, fun x hx hy => ?_⟩, fun p hp' => ⟨fun x hx => ?_, ?_⟩⟩
  · rw [hkk, hkk]; exact (hp p q (by simpa using hp') (by simpa using hq') hpq).1
  · rw [hh] at hx hy
    exact (hp p q (by simpa using hp') (by simpa using hq') hpq).2 x hx hy
  · rw [hh] at hx; exact (hv p (by simpa using hp')).1 x hx
  · rw [hold]; exact (hv p (by simpa using hp')).2

theorem accInv_seen {l : List log.Account} {i : ℕ} {t : U64} (hi : AccInv l) (hil : i < l.length) :
    AccInv (l.set i { l[i] with seen := t }) := by
  rw [accInv_iff] at hi ⊢
  obtain ⟨hp, hv⟩ := hi
  have hh : ∀ j (hj : j < (l.set i { l[i] with seen := t }).length) x,
      Holds (l.set i { l[i] with seen := t })[j] x ↔ Holds (l[j]'(by simpa using hj)) x := by
    intro j hj x; rw [List.getElem_set]; split
    · subst_vars; simp [Holds]
    · rfl
  have hkk : ∀ j (hj : j < (l.set i { l[i] with seen := t }).length),
      (l.set i { l[i] with seen := t })[j].key = (l[j]'(by simpa using hj)).key := by
    intro j hj; rw [List.getElem_set]; split
    · subst_vars; rfl
    · rfl
  have hold : ∀ j (hj : j < (l.set i { l[i] with seen := t }).length),
      (l.set i { l[i] with seen := t })[j].old = (l[j]'(by simpa using hj)).old := by
    intro j hj; rw [List.getElem_set]; split
    · subst_vars; rfl
    · rfl
  refine ⟨fun p q hp' hq' hpq => ⟨?_, fun x hx hy => ?_⟩, fun p hp' => ⟨fun x hx => ?_, ?_⟩⟩
  · rw [hkk, hkk]; exact (hp p q (by simpa using hp') (by simpa using hq') hpq).1
  · rw [hh] at hx hy
    exact (hp p q (by simpa using hp') (by simpa using hq') hpq).2 x hx hy
  · rw [hh] at hx; exact (hv p (by simpa using hp')).1 x hx
  · rw [hold]; exact (hv p (by simpa using hp')).2

theorem openBy_filter_le (l : List log.Request) (p : log.Request → Bool) (k : Key) :
    openBy (l.filter p) k ≤ openBy l k := by
  unfold openBy; exact ((List.filter_sublist).filter _).length_le

theorem reqInv_filter {l : List log.Request} (h : ReqInv l) (p : log.Request → Bool) :
    ReqInv (l.filter p) := fun k => (openBy_filter_le l p k).trans (h k)

theorem reqInv_push {l : List log.Request} (h : ReqInv l) (by_ k : Key) (hlt : openBy l by_ < 5) :
    ReqInv (l ++ [{ «by» := by_, key := k }]) := by
  intro k'
  unfold openBy at *
  rw [List.filter_append, List.length_append]
  by_cases hb : by_ = k'
  · subst hb; simp; omega
  · simp [hb]; exact h k'

/-- One applied entry keeps the invariant. -/
theorem effect_inv {s s1 : log.Names} {e : log.Entry} (hi : NamesInv s) (ha : Allowed s e)
    (he : EffectPost s e s1) : NamesInv s1 := by
  obtain ⟨hacc, hreq⟩ := hi
  obtain ⟨-, hok⟩ := ha
  unfold ActionOK at hok
  unfold EffectPost at he
  split at he <;> rename_i heq <;> rw [heq] at hok <;> dsimp only at hok
  · obtain ⟨v, w, rfl, hv, -⟩ := he
    exact ⟨by rw [hv]; exact accInv_claim hacc hok, hreq⟩
  · rcases he with ⟨hno, rfl⟩ | ⟨i, hf, v, rfl, hr⟩
    · exact ⟨hacc, hreq⟩
    · exact ⟨accInv_rename hacc hok hf hr, hreq⟩
  · obtain ⟨v, w, rfl, -, hw⟩ := he
    exact ⟨hacc, by show ReqInv w.val; rw [hw]; exact reqInv_filter hreq _⟩
  · obtain ⟨w, rfl, hw⟩ := he
    exact ⟨hacc, by show ReqInv w.val; rw [hw]; exact reqInv_push hreq _ _ hok.2.2.2.2⟩
  · obtain ⟨v, rfl, -⟩ := he
    exact ⟨hacc, hreq⟩
  · rcases he with ⟨hno, rfl⟩ | ⟨i, hf, v, rfl, hil, hv⟩
    · exact ⟨hacc, hreq⟩
    · exact ⟨by show AccInv v.val; rw [hv]; exact accInv_approve hacc hil, hreq⟩
  · obtain ⟨w, rfl, hw⟩ := he
    exact ⟨hacc, by show ReqInv w.val; rw [hw]; exact reqInv_filter hreq _⟩
  · rcases he with ⟨hno, rfl⟩ | ⟨i, hf, v, rfl, hil, hv⟩
    · exact ⟨hacc, hreq⟩
    · exact ⟨by show AccInv v.val; rw [hv]; exact accInv_seen hacc hil, hreq⟩

end AccountsCore
