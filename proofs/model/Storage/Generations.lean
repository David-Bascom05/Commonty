import Mathlib

/-!
Owner key generations: revoke and recovery (storage/store/src/account.rs, keys.rs).

Devices hold their own secrets, never the master key. The account's keys come in generations:
each generation's keys are sealed to the devices that get them and to the recovery key, and each
generation seals the one before, so newer keys open older data. A revoke moves to a new
generation sealed only to the devices that remain and to the recovery key. Since 2026-12-09
nothing is re-encrypted for it (storage.md, Key hierarchy, Revoking): bundles from before stay
under their generations, and everything written after is under the new one or later.

The model is symbolic (Dolev-Yao): a secret is learned only by holding it, by opening a seal
addressed to a secret already known, or by opening the previous-generation seal with the newer
generation. The adversary holds every revoked device's secret, every generation those devices
ever had (all up to the revoke's generation `gr`), and everything every box stores (`pub`).

* `revoked_learns_nothing_new`: what the adversary can learn is only what it held: revoked
  devices' secrets and generations up to `gr`; never the recovery key, never a later generation.
* `revoke_safe`: nothing the adversary holds opens a bundle sealed under a generation above
  `gr`: everything written after the revoke (`lazy_revoke_safe`), or, after the optional
  re-encryption, every current bundle.
* `honest_seals`: the seals the client writes after a revoke satisfy the hypothesis.
* `recovery_reaches_all`: the recovery key reaches every generation up to the newest, given the
  newest is sealed to it and each generation seals the one before.
* `device_reaches_older`: the same for a device holding any generation. Generations need not
  be consecutive: the root, taking the account back, moves past every generation a branch made.

Assumption: the sealing and AEAD primitives are ideal (a seal opens only with its recipient's
secret), stated by the shape of `Knows`, not as an axiom.
-/

namespace Storage.Generations

/-- Secrets: a device's own (X25519) secret, the recovery key's, a generation's keys. -/
inductive Secret where
  | device (d : ℕ)
  | recovery
  | gen (g : ℕ)
deriving DecidableEq

/-- What boxes store about keys and data. -/
inductive Blob where
  /-- generation `g`'s keys sealed to the holder of `dest` -/
  | seal (dest : Secret) (g : ℕ)
  /-- generation `lo`'s keys sealed under a later generation `hi`'s (the next one, or one the
  root moved to past several) -/
  | prev (lo hi : ℕ)
  /-- bundle `b` sealed under generation `g` -/
  | bundle (b : ℕ) (g : ℕ)

/-- Everything learnable from the secrets `held` and the stored blobs `pub`. -/
inductive Knows (held : Set Secret) (pub : Set Blob) : Secret → Prop
  | own {s : Secret} : s ∈ held → Knows held pub s
  | unwrap {dest : Secret} {g : ℕ} : Blob.seal dest g ∈ pub → Knows held pub dest →
      Knows held pub (.gen g)
  | back {lo hi : ℕ} : Blob.prev lo hi ∈ pub → Knows held pub (.gen hi) → Knows held pub (.gen lo)

/-- A bundle opens for whoever knows the generation it is sealed under. -/
def Opens (held : Set Secret) (pub : Set Blob) (b g : ℕ) : Prop :=
  Blob.bundle b g ∈ pub ∧ Knows held pub (.gen g)

/-- What the revoked devices may hold: their own secrets and generations up to `gr`. -/
def Revoked (revoked : Set ℕ) (gr : ℕ) : Secret → Prop
  | .device d => d ∈ revoked
  | .recovery => False
  | .gen g => g ≤ gr

/-- After the revoke, no generation above `gr` is sealed to anything the revoked devices hold:
only to devices that remain and to the recovery key. -/
def SealedAfter (revoked : Set ℕ) (gr : ℕ) (pub : Set Blob) : Prop :=
  ∀ dest g, Blob.seal dest g ∈ pub → gr < g → ¬ Revoked revoked gr dest

/-- Every previous-generation seal seals an older generation under a newer one. -/
def PrevDown (pub : Set Blob) : Prop := ∀ lo hi, Blob.prev lo hi ∈ pub → lo < hi

theorem revoked_learns_nothing_new {revoked : Set ℕ} {gr : ℕ} {held : Set Secret}
    {pub : Set Blob} (hheld : ∀ s ∈ held, Revoked revoked gr s)
    (hseal : SealedAfter revoked gr pub) (hdown : PrevDown pub) {s : Secret}
    (hk : Knows held pub s) :
    Revoked revoked gr s := by
  induction hk with
  | own h => exact hheld _ h
  | @unwrap d g hb _ ih =>
    show g ≤ gr
    by_contra hg
    exact hseal d g hb (by omega) ih
  | @back lo hi hb _ ih =>
    show lo ≤ gr
    have : hi ≤ gr := ih
    have := hdown lo hi hb
    omega

/-- The revoke property (accounts.md, What is proved 5): once every current bundle is sealed
under a generation above the revoke's, nothing the revoked devices hold opens one, whatever
the boxes hold. -/
theorem revoke_safe {revoked : Set ℕ} {gr : ℕ} {held : Set Secret} {pub : Set Blob}
    (hheld : ∀ s ∈ held, Revoked revoked gr s) (hseal : SealedAfter revoked gr pub)
    (hdown : PrevDown pub)
    (current : Set (ℕ × ℕ)) (rewritten : ∀ bg ∈ current, gr < bg.2) :
    ∀ bg ∈ current, ¬ Opens held pub bg.1 bg.2 := by
  intro bg hbg ⟨_, hk⟩
  have : bg.2 ≤ gr := revoked_learns_nothing_new hheld hseal hdown hk
  have := rewritten bg hbg
  omega

/-- Lazy revocation: with nothing re-encrypted, every bundle written after the revoke (sealed
under a generation above `gr`, as every write after it is) opens for nothing the revoked devices
hold. Bundles from before may open for them, with the pieces a box gives them: the accepted
residual of storage.md, Key hierarchy, Revoking. -/
theorem lazy_revoke_safe {revoked : Set ℕ} {gr : ℕ} {held : Set Secret} {pub : Set Blob}
    (hheld : ∀ s ∈ held, Revoked revoked gr s) (hseal : SealedAfter revoked gr pub)
    (hdown : PrevDown pub) {b g : ℕ} (after : gr < g) : ¬ Opens held pub b g :=
  revoke_safe hheld hseal hdown {(b, g)} (fun bg hbg => by rw [Set.mem_singleton_iff.1 hbg]; exact after)
    (b, g) rfl

/-- A link of the account as the client writes it: a generation, the devices after it, and the
recipients its generation is sealed to (all devices and the recovery key when the generation
moves; a new device otherwise). -/
structure Link where
  gen : ℕ
  devices : Finset ℕ
  sealedTo : Finset Secret

/-- The client's seals: each link seals its generation to its recipients, every one of which
is a device of the link or the recovery key. -/
def SealsOf (links : List Link) : Set Blob :=
  {b | ∃ l ∈ links, ∃ dest ∈ l.sealedTo, b = .seal dest l.gen}

theorem honest_seals {revoked : Set ℕ} {gr : ℕ} {links : List Link}
    (recipients : ∀ l ∈ links, ∀ dest ∈ l.sealedTo, dest = .recovery ∨ ∃ d ∈ l.devices, dest = .device d)
    (after : ∀ l ∈ links, gr < l.gen → ∀ d ∈ l.devices, d ∉ revoked)
    (pub : Set Blob) (hpub : ∀ dest g, Blob.seal dest g ∈ pub → Blob.seal dest g ∈ SealsOf links) :
    SealedAfter revoked gr pub := by
  intro dest g hb hg hr
  obtain ⟨l, hl, dest', hto', heq⟩ := hpub dest g hb
  simp only [Blob.seal.injEq] at heq
  obtain ⟨rfl, rfl⟩ := heq
  rcases recipients l hl dest hto' with rfl | ⟨d, hd, rfl⟩
  · exact hr
  · exact after l hl hg d hd hr

/-- A device (or anyone) knowing generation `G` knows every generation of the chain below it:
each generation `g` the account used before `G` is sealed under a later one. -/
theorem device_reaches_older {held : Set Secret} {pub : Set Blob} {G : ℕ} {gens : Set ℕ}
    (hchain : ∀ g ∈ gens, g < G → ∃ h, g < h ∧ h ≤ G ∧ (h = G ∨ h ∈ gens) ∧ Blob.prev g h ∈ pub)
    (hk : Knows held pub (.gen G)) :
    ∀ g ∈ gens, g ≤ G → Knows held pub (.gen g) := by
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

/-- Recovery (storage.md, What is proved 11; accounts.md, Losing things): the recovery key
alone reaches every generation, when the newest is sealed to it (every generation the client
makes is) and each earlier one is sealed under a later one. -/
theorem recovery_reaches_all {pub : Set Blob} {G : ℕ} {gens : Set ℕ}
    (hnew : Blob.seal .recovery G ∈ pub)
    (hchain : ∀ g ∈ gens, g < G → ∃ h, g < h ∧ h ≤ G ∧ (h = G ∨ h ∈ gens) ∧ Blob.prev g h ∈ pub) :
    ∀ g ∈ gens, g ≤ G → Knows {Secret.recovery} pub (.gen g) :=
  device_reaches_older hchain (Knows.unwrap hnew (Knows.own rfl))

end Storage.Generations
