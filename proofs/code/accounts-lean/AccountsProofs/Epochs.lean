import AccountsProofs.Keys
open Aeneas Aeneas.Std Result

set_option linter.deprecated false

namespace AccountsCore

/-! The key hierarchy's rules on the extracted Rust (docs/design/storage.md,
Key hierarchy): the epoch chain a device walks (`content::reaches`), the
anti-rollback of seen heads (`content::monotone`), sealing under the current
epoch only (`content::may_seal`) and an album's per-reference grant
(`content::granted`). Keys are names here (digests of key identities); the
cryptography that makes a sealed link open only under its `from` key is an
assumption of the runtime, not of these proofs. -/

theorem epochs_spec_ok {α : Type} {f : Result α} {P : α → Prop} (h : f ⦃ r => P r ⦄) :
    ∃ r, f = ok r ∧ P r := by
  cases f with
  | ret r => exact ⟨r, rfl, (WP.spec_ok r).1 h⟩
  | vis e k => exact absurd h (by simp [WP.spec_vis])
  | div => exact absurd h (by simp [WP.spec_div])

/-- The walk, on lists: from the key reached so far, each link whose `from`
is that key moves on to its `to`. -/
def Walk : List content.Link → Key → Key → Bool
  | [], _, _ => false
  | l :: ls, known, want =>
    if l.from = known then (if l.to = want then true else Walk ls l.to want)
    else Walk ls known want

@[step]
theorem content.reaches_loop_spec (links : Slice content.Link) (want known : Key) (i : Usize)
    (hi : i.val ≤ links.length) :
    content.reaches_loop links want known i ⦃ r => r = Walk (links.val.drop i.val) known want ⦄ := by
  unfold content.reaches_loop
  simp only []
  split
  · step as ⟨ l, hl ⟩
    have hd : links.val.drop i.val = l :: links.val.drop (i.val + 1) := by
      rw [hl]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      step as ⟨ b1, hb1 ⟩
      split
      · rename_i hb1t
        rw [WP.spec_ok, hd]; simp [Walk, hb.1 hbt, hb1.1 hb1t]
      · rename_i hb1f
        step as ⟨ i2, hi2 ⟩
        step as ⟨ r, hr ⟩
        rw [hr, hd, hi2]
        have hne : ¬ l.to = want := fun h => hb1f (hb1.2 h)
        simp [Walk, hb.1 hbt, hne]
    · rename_i hbf
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi2]
      have hne : ¬ l.from = known := fun h => hbf (hb.2 h)
      simp [Walk, hne]
  · have : links.val.drop i.val = [] := by simp; scalar_tac
    rw [WP.spec_ok, this]; rfl
termination_by links.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- `reaches` is: the wanted key is the one held, or the walk gets there. -/
@[step]
theorem content.reaches_spec (links : Slice content.Link) (held want : Key) :
    content.reaches links held want ⦃ r => r = (decide (held = want) || Walk links.val held want) ⦄ := by
  unfold content.reaches
  step as ⟨ b, hb ⟩
  split
  · rename_i hbt
    rw [WP.spec_ok]; simp [hb.1 hbt]
  · rename_i hbf
    step as ⟨ r, hr ⟩
    rw [hr]
    have hne : ¬ held = want := fun h => hbf (hb.2 h)
    simp [hne]

/-- Readability through the chain: a new epoch's link to the key the
manifest was sealed under keeps every key reached from that one reached
from the new key. So moving the manifest on loses nothing, and a member
holding only the newest key reads all history. -/
theorem Walk_extend (ls : List content.Link) (new old want : Key) (h : Walk ls old want = true ∨ old = want) :
    Walk (⟨new, old⟩ :: ls) new want = true := by
  rcases h with h | h
  · by_cases e : old = want
    · simp [Walk, e]
    · simp [Walk, e, h]
  · simp [Walk, h]

/-- Epoch secrecy of the chain: when every link seals an older epoch's key
under a newer one's, nothing is reached that is newer than the key held. A
member removed before epoch `e`, holding only keys before `e`, reaches no
key of `e` or after. -/
theorem Walk_backwards (ep : Key → Nat) (ls : List content.Link) (known want : Key)
    (down : ∀ l ∈ ls, ep l.to < ep l.from) (h : Walk ls known want = true) :
    ep want < ep known := by
  induction ls generalizing known with
  | nil => simp [Walk] at h
  | cons l ls ih =>
    have dl := down l (by simp)
    have rest : ∀ l ∈ ls, ep l.to < ep l.from := fun x hx => down x (by simp [hx])
    simp only [Walk] at h
    split at h
    · rename_i hf
      split at h
      · rename_i ht; subst ht; rw [← hf]; exact dl
      · have := ih l.to rest h; rw [← hf]; omega
    · exact ih known rest h

/-- The same on the extracted `reaches`: a key newer than the one held is
never reached. -/
theorem content.reaches_never_forward (ep : Key → Nat) (links : Slice content.Link) (held want : Key)
    (down : ∀ l ∈ links.val, ep l.to < ep l.from) (newer : ep held < ep want) :
    content.reaches links held want = ok false := by
  obtain ⟨r, hr, hspec⟩ := epochs_spec_ok (content.reaches_spec links held want)
  rw [hr, hspec]
  have hne : ¬ held = want := by intro e; subst e; omega
  have hw : Walk links.val held want = false := by
    cases hw : Walk links.val held want
    · rfl
    · have := Walk_backwards ep links.val held want down hw; omega
  simp [hne, hw]

/-! ## Albums: a grant per referenced object -/

@[step]
theorem content.granted_loop_spec (refs : Slice Key) (o : Key) (i : Usize) (hi : i.val ≤ refs.length) :
    content.granted_loop refs o i ⦃ r => r = true ↔ o ∈ refs.val.drop i.val ⦄ := by
  unfold content.granted_loop
  simp only []
  split
  · step as ⟨ a, ha ⟩
    have hd : refs.val.drop i.val = a :: refs.val.drop (i.val + 1) := by
      rw [ha]; exact List.drop_eq_getElem_cons (by scalar_tac)
    step as ⟨ b, hb ⟩
    split
    · rename_i hbt
      rw [WP.spec_ok, hd]; simp [hb.1 hbt]
    · rename_i hbf
      step as ⟨ i2, hi2 ⟩
      step as ⟨ r, hr ⟩
      rw [hr, hd, hi2]
      have hne : ¬ a = o := fun h => hbf (hb.2 h)
      simp only [List.mem_cons]
      constructor
      · intro h; exact Or.inr h
      · rintro (h | h)
        · exact absurd h.symm hne
        · exact h
  · have : refs.val.drop i.val = [] := by simp; scalar_tac
    rw [WP.spec_ok, this]; simp
termination_by refs.length - i.val
decreasing_by all_goals scalar_decr_tac

/-- An album's reader is served exactly the objects its references name. -/
@[step]
theorem content.granted_spec (refs : Slice Key) (o : Key) :
    content.granted refs o ⦃ r => r = true ↔ o ∈ refs.val ⦄ := by
  unfold content.granted
  step as ⟨ r, hr ⟩
  simpa using hr

/-- Taking a photo out of an album ends its grant: with no reference left
to an object, the album's readers are refused it. -/
theorem content.ungranted_without_reference (refs : Slice Key) (o : Key) (gone : o ∉ refs.val) :
    content.granted refs o = ok false := by
  obtain ⟨r, hr, hspec⟩ := epochs_spec_ok (content.granted_spec refs o)
  rw [hr]
  cases r
  · rfl
  · exact absurd (hspec.1 rfl) gone

/-! ## Anti-rollback and sealing under the current epoch -/

/-- A head a device takes in place of one it saw is no older: sequence and
policy positions do not go back, and within the key set neither does the
epoch, nor the generation within the epoch. -/
theorem content.monotone_no_rollback {seen next : content.Head}
    (h : content.monotone seen next = ok true) :
    seen.sequence.val ≤ next.sequence.val ∧ seen.names.val ≤ next.names.val ∧ seen.access.val ≤ next.access.val ∧
      (access.same_where seen.keyset next.keyset = ok true →
        seen.epoch.val ≤ next.epoch.val ∧ (seen.epoch = next.epoch → seen.generation.val ≤ next.generation.val)) := by
  unfold content.monotone at h
  by_cases h1 : next.sequence < seen.sequence
  · simp [h1] at h
  by_cases h2 : next.names < seen.names
  · simp [h1, h2] at h
  by_cases h3 : next.access < seen.access
  · simp [h1, h2, h3] at h
  simp only [h1, h2, h3, ↓reduceIte] at h
  refine ⟨by scalar_tac, by scalar_tac, by scalar_tac, ?_⟩
  intro same
  rw [same, bind_ok] at h
  simp only [↓reduceIte] at h
  by_cases h4 : next.epoch < seen.epoch
  · simp [h4] at h
  simp only [h4, ↓reduceIte] at h
  refine ⟨by scalar_tac, ?_⟩
  intro e
  by_cases h5 : next.generation < seen.generation
  · rw [if_pos e.symm, if_pos h5] at h
    simp at h
  · clear h e; scalar_tac

/-- A writer seals under the current epoch and generation, never an older
key it still holds. -/
theorem content.may_seal_current {ce cg e g : Std.U64} (h : content.may_seal ce cg e g = ok true) :
    e = ce ∧ g = cg := by
  unfold content.may_seal at h
  split at h
  · rename_i he; simp at h; exact ⟨he, h⟩
  · simp at h

end AccountsCore
