import Mathlib
import Storage.Generations

/-!
Checkpoints of the account chain (docs/design/storage.md, Checkpoints;
storage/store/src/account.rs, `checkpoint`, `compacted`, `replaces_anchored`).

A checkpoint is a link the root in force signs at generation `c`. It seals `c` again to each of
its devices and the recovery key, and seals every older generation's keys under `c` (the
archive). Readers then keep only the chain from the checkpoint on: the blobs the links before it
wrote are no longer read. In the symbolic model of `Storage.Generations`, the compacted store
holds the archive (`prev g c` for every older generation `g`), the checkpoint's seals of `c`, and
every blob about a generation above `c` (written after the checkpoint, kept as it was).

* `checkpoint_keeps_readable`: every generation a holder of a checkpoint member's secret (one of
  its devices, or the recovery key) could learn from the whole chain, it learns from the
  compacted one: old data stays readable.
* `checkpoint_keeps_revocation`: a device revoked before the checkpoint learns no generation from
  `c` on from the compacted store, together with the generations it had: the revoke holds.
* `anchored_root_binding`: a chain taken from a checkpoint stands on a root the holder already
  trusted (the first root, the root in force of the chain held, or the root the users log holds),
  and every later root in force is reached from it by hand-overs the root in force signed. So a
  key of an attacker's own makes no chain anyone takes, whatever its length.

Assumptions as in `Storage.Generations`: ideal sealing, stated by the shape of `Knows`; seals
are addressed to devices and the recovery key, never to a generation (`SealsToHolders`).
-/

namespace Storage.Checkpoint

open Storage.Generations

/-- The compacted store of a checkpoint at generation `c`, sealed to `members`, with `older` the
generations before `c` it archives, and `pub` the whole store it came from. -/
def Compacted (pub : Set Blob) (c : ℕ) (members : Set Secret) (older : Set ℕ) : Set Blob :=
  {b | (∃ g ∈ older, b = .prev g c) ∨ (∃ m ∈ members, b = .seal m c) ∨
    (∃ d g, b = .seal d g ∧ c < g ∧ b ∈ pub) ∨ (∃ lo hi, b = .prev lo hi ∧ c < lo ∧ b ∈ pub)}

/-- Seals go to the holders of device and recovery secrets, never to a generation. -/
def SealsToHolders (pub : Set Blob) : Prop := ∀ d g, Blob.seal d g ∈ pub → ∀ g', d ≠ .gen g'

/-- Held secrets are devices' or the recovery key: generations are learned, never held. -/
def NoGenHeld (held : Set Secret) : Prop := ∀ s ∈ held, ∀ g, s ≠ .gen g

/-- What is learned and is no generation was held. -/
theorem held_of_not_gen {held : Set Secret} {pub : Set Blob} {s : Secret}
    (hk : Knows held pub s) (hs : ∀ g, s ≠ .gen g) : s ∈ held := by
  cases hk with
  | own h => exact h
  | unwrap _ _ => exact absurd rfl (hs _)
  | back _ _ => exact absurd rfl (hs _)

/-- Generations above the checkpoint are learned from the compacted store as from the whole:
the blobs about them are kept. -/
theorem above_kept {held : Set Secret} {pub : Set Blob} {c : ℕ} {members : Set Secret}
    {older : Set ℕ} (hdown : PrevDown pub) (hheld : NoGenHeld held) (hto : SealsToHolders pub)
    {s : Secret} (hk : Knows held pub s) :
    ∀ g, s = .gen g → c < g → Knows held (Compacted pub c members older) (.gen g) := by
  induction hk with
  | own h => intro g hg _; exact absurd hg (hheld _ h g)
  | @unwrap d g hb hd _ =>
    intro g' hg' hc
    cases hg'
    have hdh : d ∈ held := held_of_not_gen hd (hto d g hb)
    exact Knows.unwrap (Or.inr (Or.inr (Or.inl ⟨d, g, rfl, hc, hb⟩))) (Knows.own hdh)
  | @back lo hi hb _ ih =>
    intro g hg hc
    cases hg
    have hlt := hdown lo hi hb
    exact Knows.back (Or.inr (Or.inr (Or.inr ⟨lo, hi, rfl, hc, hb⟩))) (ih hi rfl (by omega))

/-- Old data stays readable: whoever holds a member's secret learns from the compacted store
every generation it could learn from the whole chain. -/
theorem checkpoint_keeps_readable {held : Set Secret} {pub : Set Blob} {c : ℕ}
    {members : Set Secret} {older : Set ℕ} (hdown : PrevDown pub) (hheld : NoGenHeld held)
    (hto : SealsToHolders pub) (harch : ∀ g < c, g ∈ older) {m : Secret} (hm : m ∈ members)
    (hmh : m ∈ held) {g : ℕ} (hk : Knows held pub (.gen g)) :
    Knows held (Compacted pub c members older) (.gen g) := by
  have hc : Knows held (Compacted pub c members older) (.gen c) :=
    Knows.unwrap (Or.inr (Or.inl ⟨m, hm, rfl⟩)) (Knows.own hmh)
  rcases lt_trichotomy g c with hlt | rfl | hgt
  · exact Knows.back (Or.inl ⟨g, harch g hlt, rfl⟩) hc
  · exact hc
  · exact above_kept hdown hheld hto hk g rfl hgt

/-- The compacted store's previous-generation seals all go down. -/
theorem compacted_down {pub : Set Blob} {c : ℕ} {members : Set Secret} {older : Set ℕ}
    (hdown : PrevDown pub) (holder : ∀ g ∈ older, g < c) :
    PrevDown (Compacted pub c members older) := by
  intro lo hi hb
  rcases hb with ⟨g, hg, he⟩ | ⟨m, _, he⟩ | ⟨d, g, he, _, _⟩ | ⟨lo', hi', he, _, hp⟩
  · simp only [Blob.prev.injEq] at he; obtain ⟨rfl, rfl⟩ := he; exact holder _ hg
  · cases he
  · cases he
  · simp only [Blob.prev.injEq] at he; obtain ⟨rfl, rfl⟩ := he; exact hdown _ _ hp

/-- The revoke holds through a checkpoint: devices revoked at `gr`, before the checkpoint at
`c`, with the generations they had, learn no generation from `c` on from the compacted store,
when the checkpoint is sealed to no revoked device (it lists only the devices in) and the seals
after it are the client's (`SealedAfter`, `Generations.honest_seals`). -/
theorem checkpoint_keeps_revocation {revoked : Set ℕ} {gr c : ℕ} {held : Set Secret}
    {pub : Set Blob} {members : Set Secret} {older : Set ℕ}
    (hheld : ∀ s ∈ held, Revoked revoked gr s) (hseal : SealedAfter revoked gr pub)
    (hdown : PrevDown pub) (hmembers : ∀ m ∈ members, ¬ Revoked revoked gr m)
    (holder : ∀ g ∈ older, g < c) (hgr : gr < c) {g : ℕ} (hg : c ≤ g) :
    ¬ Knows held (Compacted pub c members older) (.gen g) := by
  intro hk
  have hsealC : SealedAfter revoked gr (Compacted pub c members older) := by
    intro dest g' hb hg' hr
    rcases hb with ⟨_, _, he⟩ | ⟨m, hm, he⟩ | ⟨d, g'', he, _, hp⟩ | ⟨_, _, he, _, _⟩
    · cases he
    · simp only [Blob.seal.injEq] at he; obtain ⟨rfl, rfl⟩ := he; exact hmembers _ hm hr
    · simp only [Blob.seal.injEq] at he; obtain ⟨rfl, rfl⟩ := he; exact hseal _ _ hp hg' hr
    · cases he
  have := revoked_learns_nothing_new hheld hsealC (compacted_down hdown holder) hk
  exact absurd (show g ≤ gr from this) (by omega)

/-- A chain as the rule for taking it sees it: where it starts (the first root's own link, or a
checkpoint some key signed) and its hand-overs after, each the key that signed it and the root
it names. -/
structure Chain where
  base : Option ℕ
  handOvers : List (ℕ × ℕ)

/-- The root the chain starts from: the first root, or the checkpoint's signer. -/
def Chain.start (owner : ℕ) (ch : Chain) : ℕ := ch.base.getD owner

/-- Each hand-over is signed by the root in force before it (`chain_ok`, `hand_over_ok`). -/
def SignedFrom : ℕ → List (ℕ × ℕ) → Prop
  | _, [] => True
  | r, (s, n) :: rest => s = r ∧ SignedFrom n rest

/-- The root in force after the hand-overs. -/
def rootAfter : ℕ → List (ℕ × ℕ) → ℕ
  | r, [] => r
  | _, (_, n) :: rest => rootAfter n rest

/-- `replaces_anchored`, `newer_anchored`, `base_anchored`: a chain is taken only from the first
root's own link, or from a checkpoint whose signer, or the root in force at the chain's head,
is the root in force of the chain held (`held`) or the users log's root (`anchor`). A root in
force at the head other than the checkpoint's co-signed a hand-over in the chain. -/
def Taken (owner held : ℕ) (anchor : Option ℕ) (ch : Chain) : Prop :=
  ch.base = none ∨ ch.base = some held ∨ (∃ a, anchor = some a ∧ ch.base = some a) ∨
    rootAfter (ch.start owner) ch.handOvers = held ∨
    (∃ a, anchor = some a ∧ rootAfter (ch.start owner) ch.handOvers = a)

/-- Roots reached from the trusted ones by hand-overs each signed by a root already reached. -/
inductive Reached (trusted : Set ℕ) : ℕ → Prop
  | trust {r} : r ∈ trusted → Reached trusted r
  | hand {r n} : Reached trusted r → (r, n) ∈ ({(r, n)} : Set (ℕ × ℕ)) → Reached trusted n

theorem reached_after {trusted : Set ℕ} :
    ∀ (r : ℕ) (hs : List (ℕ × ℕ)), Reached trusted r → SignedFrom r hs →
      Reached trusted (rootAfter r hs)
  | _, [], hr, _ => hr
  | r, (s, n) :: rest, hr, ⟨_, hrest⟩ =>
    reached_after n rest (Reached.hand (n := n) hr rfl) hrest

/-- The owner-root binding (the review's finding, 2026-12-14): the root in force of any chain
taken is reached, by hand-overs each signed by the root in force, from the first root, the root
in force of the chain held, or the users log's root. A checkpoint signed by any other key is
never taken, whatever it says or however long its chain is. -/
theorem anchored_root_binding {owner held : ℕ} {anchor : Option ℕ} {ch : Chain}
    (htaken : Taken owner held anchor ch) (hsigned : SignedFrom (ch.start owner) ch.handOvers) :
    Reached ({owner, held} ∪ {a | anchor = some a}) (rootAfter (ch.start owner) ch.handOvers) := by
  rcases htaken with h | h | ⟨a, ha, h⟩ | h | ⟨a, ha, h⟩
  · refine reached_after _ _ (Reached.trust ?_) hsigned
    unfold Chain.start; rw [h]; exact Or.inl (Or.inl rfl)
  · refine reached_after _ _ (Reached.trust ?_) hsigned
    unfold Chain.start; rw [h]; exact Or.inl (Or.inr rfl)
  · refine reached_after _ _ (Reached.trust ?_) hsigned
    unfold Chain.start; rw [h]; exact Or.inr ha
  · rw [h]; exact Reached.trust (Or.inl (Or.inr rfl))
  · rw [h]; exact Reached.trust (Or.inr ha)

/-- And no other key's checkpoint is taken: a base outside the trusted roots is refused. -/
theorem foreign_checkpoint_refused {owner held : ℕ} {anchor : Option ℕ} {ch : Chain} {k : ℕ}
    (hbase : ch.base = some k) (hk : k ≠ held) (ha : anchor ≠ some k)
    (hhead : rootAfter (ch.start owner) ch.handOvers ≠ held)
    (hheada : anchor ≠ some (rootAfter (ch.start owner) ch.handOvers)) :
    ¬ Taken owner held anchor ch := by
  rintro (h | h | ⟨a, ha', h⟩ | h | ⟨a, ha', h⟩)
  · rw [hbase] at h; cases h
  · rw [hbase] at h; exact hk (Option.some.inj h)
  · rw [hbase] at h; cases Option.some.inj h; exact ha ha'
  · exact hhead h
  · exact hheada (by rw [h]; exact ha')

end Storage.Checkpoint
