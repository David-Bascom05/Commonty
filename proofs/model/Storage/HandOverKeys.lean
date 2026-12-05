import Mathlib

/-!
Keys after replacing the recovery key (docs/design/storage.md, Replacing the recovery key;
storage/store/src/account.rs: hand_over, append; storage/core/src/account.rs: seals_ok and the
recovery rule in chain_ok).

As in `Storage.Generations`, the model is symbolic: a secret is learned only by holding it, by
opening a seal addressed to a secret already known, or by opening a previous-generation seal
with the newer generation. Roots are numbered: `root 0` is the old recovery key, `root 1` the
new one.

A link names its generation, its devices, its recovery half and whom its generation is sealed
to. The chain rule the code enforces: every key a link seals to is its recovery half or one of
its devices (`SealsOk`), and the recovery half changes only at a hand-over (`RecoveryStays`).

* `sealed_only_to_new_root`: every link from a hand-over to `root 1` on, until another hand-over,
  seals its generation to `root 1` and its devices only: every generation made after the
  hand-over is sealed only to the new root plus the devices.
* `old_root_learns_nothing_new`: a holder of the old key, of every generation before the
  hand-over and of everything the boxes store learns no generation at or after it.
* `hand_over_safe`: so once every current bundle is under such a generation, the old key opens
  none of them, whatever it copied before.
* `new_root_reaches_all`: the new key alone reaches every generation, as the old one did.
-/

namespace Storage.HandOverKeys

inductive Secret where
  | device (d : ℕ)
  | root (n : ℕ)
  | gen (g : ℕ)
deriving DecidableEq

inductive Blob where
  | seal (dest : Secret) (g : ℕ)
  | prev (lo hi : ℕ)
  | bundle (b : ℕ) (g : ℕ)

inductive Knows (held : Set Secret) (pub : Set Blob) : Secret → Prop
  | own {s : Secret} : s ∈ held → Knows held pub s
  | unwrap {dest : Secret} {g : ℕ} : Blob.seal dest g ∈ pub → Knows held pub dest →
      Knows held pub (.gen g)
  | back {lo hi : ℕ} : Blob.prev lo hi ∈ pub → Knows held pub (.gen hi) → Knows held pub (.gen lo)

def Opens (held : Set Secret) (pub : Set Blob) (b g : ℕ) : Prop :=
  Blob.bundle b g ∈ pub ∧ Knows held pub (.gen g)

structure Link where
  gen : ℕ
  devices : Finset ℕ
  recovery : Secret
  handsOver : Bool
  sealedTo : Finset Secret

/-- Every key a link seals to is its recovery half or one of its devices. -/
def SealsOk (l : Link) : Prop := ∀ dest ∈ l.sealedTo, dest = l.recovery ∨ ∃ d ∈ l.devices, dest = .device d

/-- The recovery half changes only at a hand-over. -/
def RecoveryStays (links : List Link) : Prop :=
  ∀ j (hj : j + 1 < links.length), (links[j + 1]).handsOver = false →
    (links[j + 1]).recovery = (links[j]).recovery

/-- From a hand-over at link `i` to the new root on, up to the next hand-over, each link seals
to the new root and its devices only. -/
theorem sealed_only_to_new_root {links : List Link} (hseal : ∀ l ∈ links, SealsOk l)
    (hrec : RecoveryStays links) {i : ℕ} (hi : i < links.length)
    (hnew : (links[i]).recovery = .root 1) :
    ∀ n (hj : i + n < links.length),
      (∀ m, 0 < m → m ≤ n → ∀ (hm : i + m < links.length), (links[i + m]).handsOver = false) →
      ∀ dest ∈ (links[i + n]).sealedTo, dest = .root 1 ∨ ∃ d ∈ (links[i + n]).devices, dest = .device d := by
  intro n
  induction n with
  | zero =>
    intro hj _ dest hd
    rcases hseal _ (List.getElem_mem hi) dest (by simpa using hd) with h | h
    · left; rw [h]; simpa using hnew
    · right; simpa using h
  | succ n ih =>
    intro hj hno dest hd
    -- the recovery half at i + n + 1 is the one at i
    have hsame : ∀ m (hm : i + m < links.length), m ≤ n + 1 → (links[i + m]).recovery = .root 1 := by
      intro m
      induction m with
      | zero => intro _ _; simpa using hnew
      | succ m ihm =>
        intro hm hle
        have hstay : (links[i + (m + 1)]'hm).recovery = (links[i + m]'(by omega)).recovery :=
          hrec (i + m) (by omega) (hno (m + 1) (by omega) hle hm)
        rw [hstay]; exact ihm (by omega) (by omega)
    rcases hseal _ (List.getElem_mem hj) dest hd with h | h
    · left; rw [h]; exact hsame (n + 1) hj le_rfl
    · right; exact h

/-- What a holder of the old key may hold: the old root and every generation before the
hand-over's generation `gh`. -/
def OldHolder (gh : ℕ) : Secret → Prop
  | .root n => n = 0
  | .gen g => g < gh
  | .device _ => False

/-- From the hand-over on, nothing is sealed to the old root (only to the new root and the
devices, which the old key's holder does not have). -/
def SealedAfter (gh : ℕ) (pub : Set Blob) : Prop :=
  ∀ dest g, Blob.seal dest g ∈ pub → gh ≤ g → dest = .root 1 ∨ ∃ d, dest = .device d

def PrevDown (pub : Set Blob) : Prop := ∀ lo hi, Blob.prev lo hi ∈ pub → lo < hi

theorem old_root_learns_nothing_new {gh : ℕ} {held : Set Secret} {pub : Set Blob}
    (hheld : ∀ s ∈ held, OldHolder gh s) (hseal : SealedAfter gh pub) (hdown : PrevDown pub)
    {s : Secret} (hk : Knows held pub s) : OldHolder gh s := by
  induction hk with
  | own h => exact hheld _ h
  | @unwrap d g hb _ ih =>
    show g < gh
    by_contra hg
    rcases hseal d g hb (by omega) with rfl | ⟨x, rfl⟩
    · exact absurd ih (by simp [OldHolder])
    · exact ih
  | @back lo hi hb _ ih =>
    show lo < gh
    have : hi < gh := ih
    have := hdown lo hi hb
    omega

/-- Once every current bundle is under a generation from the hand-over on, nothing the old
key's holder has, or copied before, opens one. -/
theorem hand_over_safe {gh : ℕ} {held : Set Secret} {pub : Set Blob}
    (hheld : ∀ s ∈ held, OldHolder gh s) (hseal : SealedAfter gh pub) (hdown : PrevDown pub)
    (current : Set (ℕ × ℕ)) (rewritten : ∀ bg ∈ current, gh ≤ bg.2) :
    ∀ bg ∈ current, ¬ Opens held pub bg.1 bg.2 := by
  intro bg hbg ⟨_, hk⟩
  have : bg.2 < gh := old_root_learns_nothing_new hheld hseal hdown hk
  have := rewritten bg hbg
  omega

/-- The new key alone reaches every generation: the newest is sealed to it and each earlier one
is sealed under a later one (the hand-over seals the generation before it). -/
theorem new_root_reaches_all {pub : Set Blob} {G : ℕ} {gens : Set ℕ}
    (hnew : Blob.seal (.root 1) G ∈ pub)
    (hchain : ∀ g ∈ gens, g < G → ∃ h, g < h ∧ h ≤ G ∧ (h = G ∨ h ∈ gens) ∧ Blob.prev g h ∈ pub) :
    ∀ g ∈ gens, g ≤ G → Knows {Secret.root 1} pub (.gen g) := by
  have hk : Knows {Secret.root 1} pub (.gen G) := Knows.unwrap hnew (Knows.own rfl)
  intro g hg hle
  induction h : G - g using Nat.strong_induction_on generalizing g with
  | _ n ih =>
    rcases Nat.lt_or_ge g G with hlt | hge
    · obtain ⟨h', hgh, hhG, hmem, hp⟩ := hchain g hg hlt
      refine Knows.back hp ?_
      rcases hmem with rfl | hm
      · exact hk
      · exact ih (G - h') (by omega) h' hm hhG rfl
    · have : g = G := by omega
      subst this; exact hk

/-- The client's seals after the hand-over, as `sealed_only_to_new_root` gives them, meet
`SealedAfter`: the blobs sealing a generation from the hand-over on are those links' seals. -/
theorem honest_seals {gh : ℕ} {links : List Link} (pub : Set Blob)
    (only : ∀ l ∈ links, gh ≤ l.gen → ∀ dest ∈ l.sealedTo, dest = .root 1 ∨ ∃ d ∈ l.devices, dest = .device d)
    (hpub : ∀ dest g, Blob.seal dest g ∈ pub → ∃ l ∈ links, l.gen = g ∧ dest ∈ l.sealedTo) :
    SealedAfter gh pub := by
  intro dest g hb hg
  obtain ⟨l, hl, rfl, hd⟩ := hpub dest g hb
  rcases only l hl hg dest hd with h | ⟨d, _, h⟩
  · exact Or.inl h
  · exact Or.inr ⟨d, h⟩

end Storage.HandOverKeys
