import Mathlib

/-!
Git LFS objects (`commonty-git` `lfs.rs` and `area.rs`, the box's `scan.rs` and `http.rs`;
docs/design/git.md, Large files). An object is named by its oid, the hash of its bytes.

* `accept_spec`, `accept_original`: the agent takes from any answers a box gives only bytes that
  hash to the oid; with no collision among them, the object pushed.
* `serve_spec`: a box serves an object only if a pointer in a commit its served tips reach names it,
  and only bytes that hash to the oid and come to the pointer's size.
* `stream_prefix`, `stream_whole`: sending the parts again, each checked against the hash it was
  verified under, gives a prefix of the verified bytes, and all of them when it is not cut short.
* `view_private`, `inv_step`, `no_plain_private`: a device writes an object in the clear only while
  the repository is public, so after any run no box holds a private repository's object in the
  clear, except a box going private did not reach (it is cleaned when a later run reaches it).
  That holds whether the device read every box (`plain`) or only the users Worker's current
  record of the repository, with a fresh nonce (`plainOrdered`): every record after the first
  ordered one is ordered, so that record is the newest (`St.OrdInv`).

The hash is any function; collision resistance is a hypothesis where needed, never an axiom.
-/

namespace Git.Lfs

section Accept

variable {B O : Type*} [DecidableEq O]

/-- What the agent keeps of a box's answers: the first that hashes to the oid. -/
def accept (h : B → O) (oid : O) : List B → Option B
  | [] => none
  | b :: bs => if h b = oid then some b else accept h oid bs

theorem accept_spec {h : B → O} {oid : O} {bs : List B} {b : B}
    (hb : accept h oid bs = some b) : h b = oid ∧ b ∈ bs := by
  induction bs with
  | nil => simp [accept] at hb
  | cons x xs ih =>
    simp only [accept] at hb
    split_ifs at hb with hx
    · cases hb
      exact ⟨hx, List.mem_cons_self⟩
    · obtain ⟨h1, h2⟩ := ih hb
      exact ⟨h1, List.mem_cons_of_mem _ h2⟩

/-- With no collision among the answers, what the agent keeps is the object pushed. -/
theorem accept_original {h : B → O} {orig : B} {bs : List B} {b : B}
    (nc : ∀ x ∈ bs, h x = h orig → x = orig)
    (hb : accept h (h orig) bs = some b) : b = orig := by
  obtain ⟨h1, h2⟩ := accept_spec hb
  exact nc b h2 h1

end Accept

section Serve

variable {B O C P : Type*} [DecidableEq O]

/-- The objects the box may serve: each blob of a commit the served tips reach, read as a pointer
(oid and size). -/
def named (reach : List C) (blobs : C → List P) (pointer : P → Option (O × ℕ)) : List (O × ℕ) :=
  (reach.flatMap blobs).filterMap pointer

/-- The box: for an oid a served pointer names, the first candidate (a set of parts read whole)
whose bytes hash to the oid and come to the pointer's size; nothing for any other. -/
def serve (h : B → O) (len : B → ℕ) (names : List (O × ℕ)) (cands : O → List B) (oid : O) :
    Option B :=
  match names.find? (fun p => decide (p.1 = oid)) with
  | none => none
  | some (_, n) => (cands oid).find? (fun b => decide (h b = oid ∧ len b = n))

theorem serve_spec {h : B → O} {len : B → ℕ} {reach : List C} {blobs : C → List P}
    {pointer : P → Option (O × ℕ)} {cands : O → List B} {oid : O} {b : B}
    (hs : serve h len (named reach blobs pointer) cands oid = some b) :
    h b = oid ∧ b ∈ cands oid ∧ ∃ c ∈ reach, ∃ p ∈ blobs c, pointer p = some (oid, len b) := by
  unfold serve at hs
  split at hs
  · cases hs
  · rename_i o n hf
    have hfm := List.mem_of_find?_eq_some hf
    have hfo : o = oid := by simpa using List.find?_some hf
    have hb := List.find?_some hs
    simp only [decide_eq_true_eq] at hb
    refine ⟨hb.1, List.mem_of_find?_eq_some hs, ?_⟩
    obtain ⟨x, hx, hpx⟩ := List.mem_filterMap.1 hfm
    obtain ⟨c, hc, hxc⟩ := List.mem_flatMap.1 hx
    refine ⟨c, hc, x, hxc, ?_⟩
    rw [hpx, hfo, hb.2]

/-- Parts sent again: each fetched part goes out while it hashes to the part hash it was verified
under; the first that does not ends the answer. -/
def stream {Q H : Type*} [DecidableEq H] (g : Q → H) : List H → List Q → List Q
  | [], _ => []
  | _, [] => []
  | w :: ws, f :: fs => if g f = w then f :: stream g ws fs else []

/-- With no collision between what is fetched and what was verified, what is sent is a prefix of
the verified parts. -/
theorem stream_prefix {Q H : Type*} [DecidableEq H] (g : Q → H) (ps qs : List Q)
    (nc : ∀ q ∈ qs, ∀ p ∈ ps, g q = g p → q = p) : stream g (ps.map g) qs <+: ps := by
  induction ps generalizing qs with
  | nil => simp [stream]
  | cons p ps ih =>
    cases qs with
    | nil => simp [stream]
    | cons q qs =>
      simp only [List.map_cons, stream]
      split_ifs with hq
      · have : q = p := nc q List.mem_cons_self p List.mem_cons_self hq
        subst this
        exact (List.prefix_cons_inj q).2
          (ih qs fun a ha b hb => nc a (List.mem_cons_of_mem _ ha) b (List.mem_cons_of_mem _ hb))
      · exact List.nil_prefix

/-- Not cut short, it is every verified part: the whole hashes to the oid as it did. -/
theorem stream_whole {Q H O : Type*} [DecidableEq H] (g : Q → H) (h : List Q → O) (ps qs : List Q)
    (nc : ∀ q ∈ qs, ∀ p ∈ ps, g q = g p → q = p)
    (hlen : (stream g (ps.map g) qs).length = ps.length) :
    h (stream g (ps.map g) qs) = h ps := by
  rw [(stream_prefix g ps qs nc).eq_of_length hlen]

end Serve

section Place

variable {B K M : Type*} [DecidableEq K] [LinearOrder M]

/-- What a box holds of the repository's objects: sealed (storage, encrypted) or in the clear. -/
inductive Item (B : Type*) where
  | sealed (b : B)
  | plain (b : B)

def Item.isSealed {B : Type*} : Item B → Bool
  | .sealed _ => true
  | .plain _ => false

/-- The repository's records (keys in the records' order: sequence number, then id) and what each
says (public or not); the records in storage; each box's items; the boxes that may still hold a
public copy, which going private did not reach; the records the users Worker ordered
(`visibility.rs`: its current record is the newest of them). -/
structure St (B K M : Type*) where
  all : Finset M
  storage : Finset M
  pub : M → Bool
  items : K → List (Item B)
  stale : Set K
  ord : Finset M

/-- The repository is public: its newest record says so. -/
def St.isPublic (s : St B K M) : Prop := ∃ h : s.all.Nonempty, s.pub (s.all.max' h) = true

/-- A device's view, synced: every record in storage, and whichever boxes' records it read. -/
def St.view (s : St B K M) (S : Finset M) : Prop := s.storage ⊆ S ∧ S ⊆ s.all

/-- The Worker's current record says public only while the repository is public. -/
def St.OrdInv (s : St B K M) : Prop := ∀ h : s.ord.Nonempty, s.pub (s.ord.max' h) = true → s.isPublic

/-- Every record saying private is in storage (going private writes its record there,
`repo::move_to`), a box holds an object in the clear only while the repository is public or
if going private did not reach it, and the Worker's current record, one of the records, says
public only while the repository is. -/
def St.Inv (s : St B K M) : Prop :=
  (∀ m ∈ s.all, s.pub m = false → m ∈ s.storage) ∧ s.storage ⊆ s.all ∧
    (∀ k, (∃ b, Item.plain b ∈ s.items k) → s.isPublic ∨ k ∈ s.stale) ∧ s.OrdInv ∧ s.ord ⊆ s.all

theorem max_eq_of_mem {S A : Finset M} (hS : S ⊆ A) (hne : S.Nonempty) (hA : A.Nonempty)
    (hm : A.max' hA ∈ S) : S.max' hne = A.max' hA :=
  le_antisymm (Finset.max'_subset hne hS) (Finset.le_max' S _ hm)

omit [DecidableEq K] in
/-- A synced view of a private repository says private: the newest record is in storage, so it is
the newest the device read (`Fresh::may_publish` with no ordered record). -/
theorem view_private {s : St B K M} (hi : s.Inv) (hp : ¬ s.isPublic) {S : Finset M}
    (hv : s.view S) (hne : S.Nonempty) : s.pub (S.max' hne) = false := by
  have hA : s.all.Nonempty := hne.mono hv.2
  have hnew : s.pub (s.all.max' hA) = false := by
    cases h : s.pub (s.all.max' hA)
    · rfl
    · exact absurd ⟨hA, h⟩ hp
  have hmem : s.all.max' hA ∈ S := hv.1 (hi.1 _ (Finset.max'_mem _ _) hnew)
  rw [max_eq_of_mem hv.2 hne hA hmem]
  exact hnew

/-- The steps. An object sealed, anywhere; an object in the clear on a box, only by a device whose
synced view says public (`plain`, a repository with no ordered record) or whose fresh read of the
Worker's current record says public (`plainOrdered`, `visibility::may_publish`: one box away stops
nothing); a newer record (going public or private, a description), ordered by the Worker unless
none of the repository's records is (`Fresh::record`), and, going private, the clear copies
deleted from the boxes reached; a repository's first ordered record, the newest of a synced view
(`register`); going private again, which deletes the clear copies from the boxes it reaches
now. -/
inductive Step : St B K M → St B K M → Prop where
  | sealed (s : St B K M) (k : K) (b : B) :
      Step s { s with items := Function.update s.items k (.sealed b :: s.items k) }
  | plain (s : St B K M) (k : K) (b : B) (S : Finset M) (hv : s.view S) (hne : S.Nonempty)
      (hp : s.pub (S.max' hne) = true) :
      Step s { s with items := Function.update s.items k (.plain b :: s.items k) }
  | plainOrdered (s : St B K M) (k : K) (b : B) (hne : s.ord.Nonempty)
      (hp : s.pub (s.ord.max' hne) = true) :
      Step s { s with items := Function.update s.items k (.plain b :: s.items k) }
  | record (s : St B K M) (m : M) (p : Bool) (reached : K → Bool) (hnew : ∀ x ∈ s.all, x < m)
      (ordered : Bool) (hord : ordered = false → s.ord = ∅) :
      Step s
        { all := insert m s.all
          storage := if p then s.storage else insert m s.storage
          pub := Function.update s.pub m p
          items := fun k =>
            if p = false ∧ reached k = true then (s.items k).filter Item.isSealed else s.items k
          stale := if p then s.stale else s.stale ∪ {k | reached k = false}
          ord := if ordered then insert m s.ord else s.ord }
  | register (s : St B K M) (S : Finset M) (hv : s.view S) (hne : S.Nonempty) (hord : s.ord = ∅) :
      Step s { s with ord := {S.max' hne} }
  | clean (s : St B K M) (reached : K → Bool) (hp : ¬ s.isPublic) :
      Step s
        { s with
          items := fun k => if reached k = true then (s.items k).filter Item.isSealed else s.items k
          stale := s.stale \ {k | reached k = true} }

theorem no_plain_filter (l : List (Item B)) (b : B) : Item.plain b ∉ l.filter Item.isSealed := by
  intro h
  simp [List.mem_filter, Item.isSealed] at h

theorem plain_of_update {items : K → List (Item B)} {k k' : K} {x : Item B} {b : B}
    (h : Item.plain b ∈ Function.update items k (x :: items k) k') :
    Item.plain b = x ∧ k' = k ∨ Item.plain b ∈ items k' := by
  by_cases hk : k' = k
  · subst hk
    simp only [Function.update_self, List.mem_cons] at h
    rcases h with h | h
    · exact Or.inl ⟨h, rfl⟩
    · exact Or.inr h
  · rw [Function.update_of_ne hk] at h
    exact Or.inr h

/-- The newest of a set to which a record newer than all of `A ⊇ O` was added is that record. -/
theorem max_insert_newest {O A : Finset M} {m : M} (hOA : O ⊆ A) (hnew : ∀ x ∈ A, x < m)
    (h : (insert m O).Nonempty) : (insert m O).max' h = m := by
  apply le_antisymm
  · apply Finset.max'_le
    intro y hy
    rcases Finset.mem_insert.1 hy with rfl | hy
    · exact le_rfl
    · exact (hnew y (hOA hy)).le
  · exact Finset.le_max' _ m (Finset.mem_insert_self m O)

/-- Every step keeps the invariant. -/
theorem inv_step {s t : St B K M} (hi : s.Inv) (hs : Step s t) : t.Inv := by
  obtain ⟨hpriv, hsto, hplain, hord, hsub⟩ := hi
  cases hs with
  | sealed k b =>
    refine ⟨hpriv, hsto, fun k' ⟨b', hb'⟩ => hplain k' ⟨b', ?_⟩, hord, hsub⟩
    rcases plain_of_update hb' with ⟨h, _⟩ | h
    · cases h
    · exact h
  | plain k b S hv hne hp =>
    refine ⟨hpriv, hsto, fun k' ⟨b', hb'⟩ => ?_, hord, hsub⟩
    rcases plain_of_update hb' with ⟨_, _⟩ | h
    · by_contra hn
      push_neg at hn
      have := view_private ⟨hpriv, hsto, hplain, hord, hsub⟩ hn.1 hv hne
      rw [hp] at this
      cases this
    · exact hplain k' ⟨b', h⟩
  | plainOrdered k b hne hp =>
    refine ⟨hpriv, hsto, fun k' ⟨b', hb'⟩ => ?_, hord, hsub⟩
    rcases plain_of_update hb' with ⟨_, _⟩ | h
    · exact Or.inl (hord hne hp)
    · exact hplain k' ⟨b', h⟩
  | record m p reached hnew ordered hfirst =>
    have hA : (insert m s.all).Nonempty := Finset.insert_nonempty m s.all
    have hmax : (insert m s.all).max' hA = m := max_insert_newest subset_rfl hnew hA
    have hm : m ∉ s.all := fun h => lt_irrefl m (hnew m h)
    refine ⟨?_, ?_, ?_, ?_, ?_⟩
    · intro x hx hpx
      change Function.update s.pub m p x = false at hpx
      rcases Finset.mem_insert.1 hx with rfl | hx
      · simp only [Function.update_self] at hpx
        subst hpx
        simp
      · have hne : x ≠ m := fun h => hm (h ▸ hx)
        rw [Function.update_of_ne hne] at hpx
        have := hpriv x hx hpx
        split_ifs <;> simp [this]
    · show (if p = true then s.storage else insert m s.storage) ⊆ insert m s.all
      by_cases hp : p = true
      · rw [ite_eq_left hp]
        exact hsto.trans (Finset.subset_insert m s.all)
      · rw [ite_eq_right hp]
        exact Finset.insert_subset_insert m hsto
    · intro k ⟨b, hb⟩
      cases p with
      | true =>
        left
        refine ⟨hA, ?_⟩
        simp only [hmax, Function.update_self]
      | false =>
        right
        simp only at hb ⊢
        split_ifs at hb with hk
        · exact absurd hb (no_plain_filter _ b)
        · exact Or.inr (by simpa using hk)
    · intro hne hpo
      cases ordered with
      | true =>
        simp only [ite_true] at hne hpo
        rw [max_insert_newest hsub hnew hne, Function.update_self] at hpo
        refine ⟨hA, ?_⟩
        simp only [hmax, Function.update_self, hpo]
      | false =>
        simp only [hfirst rfl] at hne
        exact absurd hne (by simp)
    · cases ordered with
      | true => exact Finset.insert_subset_insert m hsub
      | false => exact hsub.trans (Finset.subset_insert m s.all)
  | register S hv hne hfirst =>
    refine ⟨hpriv, hsto, hplain, ?_, ?_⟩
    · intro h1 hp
      by_contra hn
      have := view_private ⟨hpriv, hsto, hplain, hord, hsub⟩ hn hv hne
      simp only [Finset.max'_singleton] at hp
      rw [hp] at this
      cases this
    · exact Finset.singleton_subset_iff.2 (hv.2 (Finset.max'_mem S hne))
  | clean reached hp =>
    refine ⟨hpriv, hsto, fun k ⟨b, hb⟩ => ?_, hord, hsub⟩
    by_cases hk : reached k = true
    · simp only [hk, ite_true] at hb
      exact absurd hb (no_plain_filter _ b)
    · simp only [hk] at hb
      rcases hplain k ⟨b, hb⟩ with h | h
      · exact absurd h hp
      · exact Or.inr ⟨h, hk⟩

omit [DecidableEq K] in
/-- A repository with no records, nothing in the clear on any box and nothing ordered. -/
theorem inv_init (items : K → List (Item B)) (hs : ∀ k b, Item.plain b ∉ items k) :
    (St.mk (∅ : Finset M) ∅ (fun _ => false) items (∅ : Set K) ∅).Inv :=
  ⟨by simp, by simp, fun k ⟨b, hb⟩ => absurd hb (hs k b), fun h => absurd h (by simp), by simp⟩

theorem inv_run {s t : St B K M} (hi : s.Inv) (hr : Relation.ReflTransGen Step s t) : t.Inv := by
  induction hr with
  | refl => exact hi
  | tail _ hst ih => exact inv_step ih hst

/-- After any run: while the repository is private, no box that going private reached holds any of
its objects in the clear, whether written on a synced view or on the Worker's current record. -/
theorem no_plain_private {s t : St B K M} (hi : s.Inv) (hr : Relation.ReflTransGen Step s t)
    (hp : ¬ t.isPublic) {k : K} (hk : k ∉ t.stale) (b : B) : Item.plain b ∉ t.items k := by
  intro hb
  rcases (inv_run hi hr).2.2.1 k ⟨b, hb⟩ with h | h
  · exact hp h
  · exact hk h

end Place

end Git.Lfs
