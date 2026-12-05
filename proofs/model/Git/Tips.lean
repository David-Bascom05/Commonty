import Mathlib

/-!
A branch's tip from its signed records (`commonty-git-core` `tips.rs`). Each push adds a record
`(id, seq, prev, settles, live)`; the tip is the record last in the order "seq, then id", and the
conflicts are the live records other than the tip that no record follows or settles.

The record id (the hash of its signed bytes, 32 bytes compared as `id_less` does) is any type
with a linear order; `Bytes` is the 32-byte lexicographic order itself. `seq` is a natural
number: `next_seq` refusing past u64's end only refuses more. A record counts only if signed by
a signer the account lists; that check is the predicate `valid`.

* `winner_set`, `winner_perm`: the tip depends only on the set of records held, not on their
  order or repeats.
* `no_rollback`: holding more records never gives a tip behind the one fewer records gave.
* `served_signed`: the tip of the valid records is one of them, and valid.
* `box_monotone`, `box_signed`: a box that keeps every valid record it checked never serves a
  tip behind one it served before, and only serves valid records it was sent.
* `reader_monotone`: a reader that refuses an answer behind its mark accepts only answers each
  not behind every earlier one, whatever its source sends.
* `conflict_not_winner`: a conflict is never the tip.
-/

namespace Git.Tips

variable {I : Type*} [LinearOrder I]

/-- Record ids as stored: 32 bytes, compared byte by byte. -/
abbrev Bytes := Lex (Fin 32 → Fin 256)

noncomputable example : LinearOrder Bytes := inferInstance

structure Tip (I : Type*) where
  id : I
  seq : ℕ
  prev : Option I
  settles : List I
  live : Bool

structure Mark (I : Type*) where
  seq : ℕ
  id : I

def mark (t : Tip I) : Mark I := ⟨t.seq, t.id⟩

def mkey (m : Mark I) : Lex (ℕ × I) := toLex (m.seq, m.id)

def key (t : Tip I) : Lex (ℕ × I) := mkey (mark t)

def after (x y : Tip I) : Prop := y.seq < x.seq ∨ (x.seq = y.seq ∧ y.id < x.id)

instance (x y : Tip I) : Decidable (after x y) := by unfold after; infer_instance

def notBehind (seen now : Mark I) : Prop :=
  seen.seq < now.seq ∨ (now.seq = seen.seq ∧ ¬ now.id < seen.id)

instance (s n : Mark I) : Decidable (notBehind s n) := by unfold notBehind; infer_instance

theorem after_iff (x y : Tip I) : after x y ↔ key y < key x := by
  simp only [after, key, mkey, mark, Prod.Lex.toLex_lt_toLex]
  constructor
  · rintro (h | ⟨h, h'⟩)
    · exact Or.inl h
    · exact Or.inr ⟨h.symm, h'⟩
  · rintro (h | ⟨h, h'⟩)
    · exact Or.inl h
    · exact Or.inr ⟨h.symm, h'⟩

theorem notBehind_iff (s n : Mark I) : notBehind s n ↔ mkey s ≤ mkey n := by
  rw [← not_lt]
  simp only [notBehind, mkey, Prod.Lex.toLex_lt_toLex]
  rcases lt_trichotomy n.seq s.seq with h | h | h
  · constructor
    · rintro (h' | ⟨h', _⟩) <;> omega
    · intro h'; exact absurd (Or.inl h) h'
  · constructor
    · rintro (h' | ⟨_, h'⟩)
      · omega
      · rintro (h'' | ⟨_, h''⟩)
        · omega
        · exact h' h''
    · intro h'
      exact Or.inr ⟨h, fun h'' => h' (Or.inr ⟨h, h''⟩)⟩
  · constructor
    · intro _
      rintro (h' | ⟨h', _⟩) <;> omega
    · intro _; exact Or.inl h

theorem notBehind_trans {a b c : Mark I} (h₁ : notBehind a b) (h₂ : notBehind b c) :
    notBehind a c := by
  rw [notBehind_iff] at *
  exact h₁.trans h₂

omit [LinearOrder I] in
theorem mark_eq_of_key_eq {x y : Tip I} (h : key x = key y) : mark x = mark y := by
  have h' : (x.seq, x.id) = (y.seq, y.id) := toLex.injective h
  simp only [Prod.mk.injEq] at h'
  simp [mark, h'.1, h'.2]

omit [LinearOrder I] in
/-- Distinct ids never tie. -/
theorem key_ne_of_id_ne {x y : Tip I} (h : x.id ≠ y.id) : key x ≠ key y := by
  intro h'
  have := congrArg Mark.id (mark_eq_of_key_eq h')
  exact h (by simpa [mark] using this)

/-- One step of `winner`'s loop: the later of the best so far and the next record. -/
def pick (b x : Tip I) : Tip I := if after x b then x else b

/-- `winner`: the last record in the order "seq, then id", scanning from the first. -/
def winner : List (Tip I) → Option (Tip I)
  | [] => none
  | t :: ts => some (ts.foldl pick t)

theorem foldl_pick_spec (ts : List (Tip I)) (b : Tip I) :
    ts.foldl pick b ∈ b :: ts ∧ ∀ x ∈ b :: ts, key x ≤ key (ts.foldl pick b) := by
  induction ts generalizing b with
  | nil => simp
  | cons t ts ih =>
    simp only [List.foldl_cons]
    obtain ⟨hm, hmax⟩ := ih (pick b t)
    have hb : key b ≤ key (pick b t) := by
      unfold pick; split_ifs with h
      · exact le_of_lt ((after_iff t b).1 h)
      · exact le_rfl
    have ht : key t ≤ key (pick b t) := by
      unfold pick; split_ifs with h
      · exact le_rfl
      · exact not_lt.1 (fun h' => h ((after_iff t b).2 h'))
    refine ⟨?_, ?_⟩
    · rcases List.mem_cons.1 hm with h | h
      · rw [h]; unfold pick; split_ifs <;> simp
      · simp [h]
    · intro x hx
      rcases List.mem_cons.1 hx with rfl | hx
      · exact hb.trans (hmax _ (List.mem_cons_self ..))
      rcases List.mem_cons.1 hx with rfl | hx
      · exact ht.trans (hmax _ (List.mem_cons_self ..))
      · exact hmax _ (List.mem_cons_of_mem _ hx)

theorem winner_spec {l : List (Tip I)} {w : Tip I} (h : winner l = some w) :
    w ∈ l ∧ ∀ x ∈ l, key x ≤ key w := by
  cases l with
  | nil => simp [winner] at h
  | cons t ts =>
    simp only [winner, Option.some.injEq] at h
    subst h
    exact foldl_pick_spec ts t

theorem winner_exists {l : List (Tip I)} (h : l ≠ []) : ∃ w, winner l = some w := by
  cases l with
  | nil => exact absurd rfl h
  | cons t ts => exact ⟨_, rfl⟩

/-- Item 1: lists holding the same records (in any order, any number of times) give tips with
one `(seq, id)`. -/
theorem winner_set {l l' : List (Tip I)} (hs : ∀ x, x ∈ l ↔ x ∈ l') {w w' : Tip I}
    (h : winner l = some w) (h' : winner l' = some w') : mark w = mark w' := by
  obtain ⟨hm, hmax⟩ := winner_spec h
  obtain ⟨hm', hmax'⟩ := winner_spec h'
  exact mark_eq_of_key_eq
    (le_antisymm (hmax' _ ((hs w).1 hm)) (hmax _ ((hs w').2 hm')))

theorem winner_perm {l l' : List (Tip I)} (hp : l.Perm l') :
    (winner l).map mark = (winner l').map mark := by
  by_cases hl : l = []
  · subst hl
    rw [List.perm_nil.1 hp.symm]
  · have hl' : l' ≠ [] := fun h => hl (List.perm_nil.1 (h ▸ hp))
    obtain ⟨w, hw⟩ := winner_exists hl
    obtain ⟨w', hw'⟩ := winner_exists hl'
    rw [hw, hw', Option.map_some, Option.map_some,
      winner_set (fun x => hp.mem_iff) hw hw']

/-- With ids naming records (a record held twice counts once), the tip itself is the same. -/
theorem winner_set_eq {l l' : List (Tip I)} (hs : ∀ x, x ∈ l ↔ x ∈ l')
    (hid : ∀ x ∈ l, ∀ y ∈ l, x.id = y.id → x = y) :
    winner l = winner l' := by
  by_cases hl : l = []
  · subst hl
    have : l' = [] := List.eq_nil_iff_forall_not_mem.2 (fun x hx => by simpa using (hs x).2 hx)
    rw [this]
  · have hl' : l' ≠ [] := by
      intro h; subst h
      obtain ⟨x, hx⟩ := List.exists_mem_of_ne_nil l hl
      simpa using (hs x).1 hx
    obtain ⟨w, hw⟩ := winner_exists hl
    obtain ⟨w', hw'⟩ := winner_exists hl'
    have hm := winner_set hs hw hw'
    rw [hw, hw', hid w (winner_spec hw).1 w' ((hs w').2 (winner_spec hw').1)
      (congrArg Mark.id hm)]

/-- Item 2: holding more records never gives an older tip. -/
theorem no_rollback {S T : List (Tip I)} (hST : S ⊆ T) {a : Tip I} (ha : winner S = some a) :
    ∃ b, winner T = some b ∧ notBehind (mark a) (mark b) := by
  have haS := (winner_spec ha).1
  have hT : T ≠ [] := List.ne_nil_of_mem (hST haS)
  obtain ⟨b, hb⟩ := winner_exists hT
  exact ⟨b, hb, (notBehind_iff _ _).2 ((winner_spec hb).2 a (hST haS))⟩

/-- Item 3: the tip of the records that check is one of them, and checks. -/
theorem served_signed (valid : Tip I → Bool) {S : List (Tip I)} {w : Tip I}
    (h : winner (S.filter valid) = some w) : w ∈ S ∧ valid w = true :=
  List.mem_filter.1 (winner_spec h).1

/-- A push numbered one past the tip it saw becomes the tip. -/
theorem next_push_wins {l : List (Tip I)} {w t : Tip I} (hw : winner l = some w)
    (ht : t.seq = w.seq + 1) : winner (l ++ [t]) = some t := by
  obtain ⟨w', hw'⟩ := winner_exists (l := l ++ [t]) (by simp)
  obtain ⟨hm, hmax⟩ := winner_spec hw'
  rw [hw']
  rcases List.mem_append.1 hm with hm | hm
  · exfalso
    have h1 := (winner_spec hw).2 w' hm
    have h2 := hmax t (by simp)
    have h3 : key w < key t := by
      simp only [key, mkey, mark, Prod.Lex.toLex_lt_toLex]; omega
    exact absurd (h3.trans_le (h2.trans h1)) (lt_irrefl _)
  · simp only [List.mem_singleton] at hm; rw [hm]

/-- What a box holds after checking a batch: everything it held, and the batch's valid
records. -/
def take (valid : Tip I → Bool) (held inc : List (Tip I)) : List (Tip I) :=
  held ++ inc.filter valid

def run (valid : Tip I → Bool) (held : List (Tip I)) (bs : List (List (Tip I))) :
    List (Tip I) :=
  bs.foldl (take valid) held

omit [LinearOrder I] in
theorem run_append (valid : Tip I → Bool) (held : List (Tip I)) (bs bs' : List (List (Tip I))) :
    run valid held (bs ++ bs') = run valid (run valid held bs) bs' := by
  simp [run, List.foldl_append]

omit [LinearOrder I] in
theorem run_grows (valid : Tip I → Bool) (held : List (Tip I)) (bs : List (List (Tip I))) :
    held ⊆ run valid held bs := by
  induction bs generalizing held with
  | nil => exact List.Subset.refl _
  | cons b bs ih =>
    intro x hx
    exact ih (take valid held b) (List.mem_append_left _ hx)

omit [LinearOrder I] in
theorem run_mem (valid : Tip I → Bool) (bs : List (List (Tip I))) {held : List (Tip I)}
    {x : Tip I} (hx : x ∈ run valid held bs) :
    x ∈ held ∨ (x ∈ bs.flatten ∧ valid x = true) := by
  induction bs generalizing held with
  | nil => exact Or.inl hx
  | cons b bs ih =>
    rcases ih hx with h | ⟨h, hv⟩
    · rcases List.mem_append.1 h with h | h
      · exact Or.inl h
      · obtain ⟨h, hv⟩ := List.mem_filter.1 h
        exact Or.inr ⟨List.mem_flatten.2 ⟨b, List.mem_cons_self .., h⟩, hv⟩
    · exact Or.inr ⟨List.mem_flatten.2 (by
        obtain ⟨l, hl, hx⟩ := List.mem_flatten.1 h
        exact ⟨l, List.mem_cons_of_mem _ hl, hx⟩), hv⟩

/-- Item 4: whatever batches arrive, the box never serves a tip behind one it served before. -/
theorem box_monotone (valid : Tip I → Bool) (held : List (Tip I))
    (bs bs' : List (List (Tip I))) {a : Tip I} (ha : winner (run valid held bs) = some a) :
    ∃ b, winner (run valid held (bs ++ bs')) = some b ∧ notBehind (mark a) (mark b) := by
  rw [run_append]
  exact no_rollback (run_grows valid _ bs') ha

/-- A box that starts empty serves only valid records it was sent. -/
theorem box_signed (valid : Tip I → Bool) (bs : List (List (Tip I))) {w : Tip I}
    (h : winner (run valid [] bs) = some w) : w ∈ bs.flatten ∧ valid w = true := by
  rcases run_mem valid bs (winner_spec h).1 with h | h
  · simp at h
  · exact h

/-- The reader's rule: no mark yet takes anything; otherwise only answers not behind it. -/
def accepts : Option (Mark I) → Mark I → Bool
  | none, _ => true
  | some s, m => decide (notBehind s m)

/-- The answers a reader accepts from a source sending `ms`, moving its mark to each. -/
def read : Option (Mark I) → List (Mark I) → List (Mark I)
  | _, [] => []
  | seen, m :: ms => if accepts seen m then m :: read (some m) ms else read seen ms

theorem read_after (seen : Option (Mark I)) (ms : List (Mark I)) :
    ∀ m ∈ read seen ms, accepts seen m = true := by
  induction ms generalizing seen with
  | nil => simp [read]
  | cons m ms ih =>
    intro x hx
    simp only [read] at hx
    split_ifs at hx with h
    · rcases List.mem_cons.1 hx with rfl | hx
      · exact h
      · have := ih (some m) x hx
        cases seen with
        | none => rfl
        | some s =>
          simp only [accepts, decide_eq_true_eq] at h this ⊢
          exact notBehind_trans h this
    · exact ih seen x hx

/-- Item 5: whatever a lying source sends, every answer the reader accepts is not behind its
mark, nor behind any answer it accepted before. -/
theorem reader_monotone (seen : Option (Mark I)) (ms : List (Mark I)) :
    (∀ m ∈ read seen ms, accepts seen m = true) ∧ (read seen ms).Pairwise notBehind := by
  refine ⟨read_after seen ms, ?_⟩
  induction ms generalizing seen with
  | nil => simp [read]
  | cons m ms ih =>
    simp only [read]
    split_ifs
    · refine List.Pairwise.cons (fun x hx => ?_) (ih (some m))
      simpa [accepts] using read_after (some m) ms x hx
    · exact ih seen

/-- A record a later one followed or settled. -/
def superseded (l : List (Tip I)) (t : Tip I) : Prop :=
  ∃ u ∈ l, u.prev = some t.id ∨ t.id ∈ u.settles

instance (l : List (Tip I)) (t : Tip I) : Decidable (superseded l t) := by
  unfold superseded; infer_instance

/-- Live records nothing followed or settled, other than the tip. -/
def conflicts (l : List (Tip I)) : List (Tip I) :=
  match winner l with
  | none => []
  | some w => l.filter fun t => decide (t.id ≠ w.id ∧ t.live = true ∧ ¬ superseded l t)

theorem conflict_spec {l : List (Tip I)} {w c : Tip I} (hw : winner l = some w)
    (hc : c ∈ conflicts l) :
    c ∈ l ∧ c.id ≠ w.id ∧ c.live = true ∧ ¬ superseded l c := by
  simp only [conflicts, hw] at hc
  obtain ⟨hm, h⟩ := List.mem_filter.1 hc
  simp only [decide_eq_true_eq] at h
  exact ⟨hm, h⟩

/-- Item 6: a conflict is never the tip, nor shares its `(seq, id)`. -/
theorem conflict_not_winner {l : List (Tip I)} {w c : Tip I} (hw : winner l = some w)
    (hc : c ∈ conflicts l) : c ≠ w ∧ mark c ≠ mark w := by
  have hid := (conflict_spec hw hc).2.1
  refine ⟨fun h => hid (h ▸ rfl), fun h => hid ?_⟩
  simpa [mark] using congrArg Mark.id h

end Git.Tips
