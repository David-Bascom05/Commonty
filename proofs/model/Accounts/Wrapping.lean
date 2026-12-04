import Mathlib

/-!
accounts.md "What is proved", item 4: nobody reaches an account's files without one of its
ways in (a device, a security key or passkey, its password, its recovery key): not admins,
boxes, the Worker or Cloudflare.

Key wrapping (storage.md, Keys; core/accounts/NOTES.md, Signing in): an account's keys come in
generations; the newest is sealed to each way's key and to the recovery key, each generation
seals the one before, and files are sealed under a generation. A device's key is its own; a
security key's or passkey's key pair is made from what it gives back (hmac-secret, PRF), the
password's from OPAQUE's export key (`HonestD`). Boxes, the Worker, Cloudflare and admins hold
only sealed blobs, public keys, signatures and logs, and their own secrets.

The model is symbolic (Dolev-Yao), as `Storage.Generations`: a secret is learned only by
holding it, by opening a seal addressed to a secret already known, or by deriving it from
secrets known (`D`, the key derivations). Accounts are any type `A`; other parties' secrets
(admins', boxes', the Workers', Cloudflare's) belong to no account.

* `needs_way`: with every seal of an account's secret addressed to one of that account's
  secrets (`SealedWithin`) and every derivation of one taking one in (`DerivesWithin`), an
  adversary holding of the account's secrets only ways in learns one of its secrets only if it
  holds one of its ways.
* `files_need_way`: so it opens one of the account's files only if it holds one of its ways.
* `others_cannot_open`: an adversary holding every secret of every other party (every other
  account, every admin key, every box, the Workers, Cloudflare) and everything stored opens
  none of the account's files.
* `honest_within`, `honestD_within`: what clients write and how they derive keys satisfy the
  two hypotheses, whatever any other party adds sealing secrets of no account.
* `device_opens`, `authenticator_opens`, `password_opens`, `recovery_opens`: each way in does
  open the account's current files from what clients write (so the hypotheses leave the files
  reachable).

Assumptions: sealing and AEAD are ideal (a seal opens only with its recipient's secret) and a
key derivation's output is learned only from its inputs, stated by the shape of `Knows`, not as
axioms. Guessing is outside a symbolic model: a password is a way, so one guessed is one held;
guesses at the Worker are limited (`Accounts.Guess`), and a Worker that turns can guess offline
against its OPAQUE record, which the strength rule (10^12 guesses) answers. Sharing with another
account and organisations' MLS keys hand keys to other accounts' devices by the owner's choice;
they are not built and not modelled. Revoked devices are item 5 (`Storage.Generations`).
-/

namespace Accounts.Wrapping

variable {A : Type*}

inductive Secret (A : Type*) where
  /-- a device's own key, in its secure hardware -/
  | device (a : A) (d : ℕ)
  /-- what a security key or passkey gives back (hmac-secret, PRF) -/
  | authenticator (a : A) (k : ℕ)
  | password (a : A)
  | recovery (a : A)
  /-- the key pair made from an authenticator's answer -/
  | authKey (a : A) (k : ℕ)
  /-- the key pair made from OPAQUE's export key -/
  | passwordKey (a : A)
  | gen (a : A) (g : ℕ)
  | file (a : A) (f : ℕ)
  | admin (i : ℕ)
  | box (b : ℕ)
  | worker (i : ℕ)
  | cloudflare (i : ℕ)

def Secret.owner : Secret A → Option A
  | .device a _ | .authenticator a _ | .password a | .recovery a | .authKey a _
  | .passwordKey a | .gen a _ | .file a _ => some a
  | .admin _ | .box _ | .worker _ | .cloudflare _ => none

/-- The account's ways in. -/
def Way (a : A) : Secret A → Prop
  | .device a' _ | .authenticator a' _ | .password a' | .recovery a' => a' = a
  | _ => False

/-- What anyone stores: seals, and public things (keys, signatures, logs) carrying no secret. -/
inductive Blob (A : Type*) where
  /-- `s` sealed to the holder of `dest` -/
  | seal (dest s : Secret A)
  | clear (n : ℕ)

/-- Everything learnable from the secrets `held`, the stored blobs `pub` and derivations `D`
(`D S s`: `s` is computed from all of `S`). -/
inductive Knows (D : Set (Secret A) → Secret A → Prop) (held : Set (Secret A))
    (pub : Set (Blob A)) : Secret A → Prop
  | own {s : Secret A} : s ∈ held → Knows D held pub s
  | unwrap {dest s : Secret A} : Blob.seal dest s ∈ pub → Knows D held pub dest →
      Knows D held pub s
  | derive {S : Set (Secret A)} {s : Secret A} : D S s → (∀ t ∈ S, Knows D held pub t) →
      Knows D held pub s

/-- Every seal of an account's secret is addressed to a secret of the same account. -/
def SealedWithin (pub : Set (Blob A)) : Prop :=
  ∀ dest s a, Blob.seal dest s ∈ pub → s.owner = some a → dest.owner = some a

/-- Every derivation of an account's secret takes one of that account's secrets in. -/
def DerivesWithin (D : Set (Secret A) → Secret A → Prop) : Prop :=
  ∀ S s a, D S s → s.owner = some a → ∃ t ∈ S, t.owner = some a

theorem needs_way {D : Set (Secret A) → Secret A → Prop} {held : Set (Secret A)}
    {pub : Set (Blob A)} {a : A} (hheld : ∀ s ∈ held, s.owner = some a → Way a s)
    (hseal : SealedWithin pub) (hder : DerivesWithin D) {s : Secret A}
    (hk : Knows D held pub s) (ho : s.owner = some a) : ∃ w ∈ held, Way a w := by
  induction hk with
  | own h => exact ⟨_, h, hheld _ h ho⟩
  | unwrap hb _ ih => exact ih (hseal _ _ _ hb ho)
  | derive hd _ ih =>
    obtain ⟨t, ht, hto⟩ := hder _ _ _ hd ho
    exact ih t ht hto

/-- Item 4: whoever opens an account's file holds one of its ways in. -/
theorem files_need_way {D : Set (Secret A) → Secret A → Prop} {held : Set (Secret A)}
    {pub : Set (Blob A)} {a : A} (hheld : ∀ s ∈ held, s.owner = some a → Way a s)
    (hseal : SealedWithin pub) (hder : DerivesWithin D) {f : ℕ}
    (hk : Knows D held pub (.file a f)) : ∃ w ∈ held, Way a w :=
  needs_way hheld hseal hder hk rfl

/-- Item 4, for the parties it names: holding every other account's secrets, every admin key,
every box's, the Workers' and Cloudflare's secrets, and all that is stored, opens none of the
account's files. -/
theorem others_cannot_open {D : Set (Secret A) → Secret A → Prop} {pub : Set (Blob A)} {a : A}
    (hseal : SealedWithin pub) (hder : DerivesWithin D) (f : ℕ) :
    ¬ Knows D {s | s.owner ≠ some a} pub (.file a f) := by
  intro hk
  obtain ⟨w, hw, hway⟩ := files_need_way (fun s hs ho => absurd ho hs) hseal hder hk
  apply hw
  cases w <;> simp_all [Way, Secret.owner]

/-- How clients derive keys: a way's key pair from an authenticator's answer or the password
(through OPAQUE's export key). -/
inductive HonestD : Set (Secret A) → Secret A → Prop
  | auth (a : A) (k : ℕ) : HonestD {.authenticator a k} (.authKey a k)
  | opaque (a : A) : HonestD {.password a} (.passwordKey a)

theorem honestD_within : DerivesWithin (HonestD (A := A)) := by
  intro S s a hd ho
  cases hd <;> simp_all [Secret.owner]

/-- An account's keys as its client keeps them. -/
structure State where
  devices : List ℕ
  authenticators : List ℕ
  password : Bool
  /-- the newest generation -/
  cur : ℕ
  /-- generation `lo` sealed under `hi` -/
  chain : List (ℕ × ℕ)
  /-- file `f` sealed under generation `g` -/
  files : List (ℕ × ℕ)

/-- Whom the newest generation is sealed to: every way's key and the recovery key. -/
def recipients (a : A) (st : State) : Set (Secret A) :=
  {r | r = .recovery a ∨ (∃ d ∈ st.devices, r = .device a d) ∨
    (∃ k ∈ st.authenticators, r = .authKey a k) ∨ (st.password = true ∧ r = .passwordKey a)}

/-- What account `a`'s clients write. -/
def writes (a : A) (st : State) : Set (Blob A) :=
  {b | (∃ r ∈ recipients a st, b = .seal r (.gen a st.cur)) ∨
    (∃ p ∈ st.chain, b = .seal (.gen a p.2) (.gen a p.1)) ∨
    (∃ p ∈ st.files, b = .seal (.gen a p.2) (.file a p.1))}

/-- What everyone stores: every account's writes, and whatever else any party stores, sealing
secrets of no account (boxes' sealed secrets, the Workers' state) or public. -/
def stored (st : A → State) (other : Set (Blob A)) : Set (Blob A) :=
  {b | (∃ a, b ∈ writes a (st a)) ∨ b ∈ other}

theorem honest_within (st : A → State) (other : Set (Blob A))
    (hother : ∀ dest s, Blob.seal dest s ∈ other → s.owner = none) :
    SealedWithin (stored st other) := by
  intro dest s a hb ho
  rcases hb with ⟨a', hw⟩ | hb
  · rcases hw with ⟨r, hr, he⟩ | ⟨p, _, he⟩ | ⟨p, _, he⟩ <;>
      simp only [Blob.seal.injEq] at he <;> obtain ⟨rfl, rfl⟩ := he
    · simp only [Secret.owner, Option.some.injEq] at ho; subst ho
      rcases hr with rfl | ⟨d, _, rfl⟩ | ⟨k, _, rfl⟩ | ⟨_, rfl⟩ <;> rfl
    · exact ho
    · exact ho
  · simp [hother _ _ hb] at ho

theorem gen_opens {held : Set (Secret A)} {a : A} {st : State} {r : Secret A}
    (hr : r ∈ recipients a st) (hk : Knows HonestD held (writes a st) r) {f : ℕ}
    (hf : (f, st.cur) ∈ st.files) : Knows HonestD held (writes a st) (.file a f) :=
  .unwrap (dest := .gen a st.cur) (Or.inr (Or.inr ⟨_, hf, rfl⟩))
    (.unwrap (Or.inl ⟨r, hr, rfl⟩) hk)

theorem device_opens {a : A} {st : State} {d f : ℕ} (hd : d ∈ st.devices)
    (hf : (f, st.cur) ∈ st.files) : Knows HonestD {.device a d} (writes a st) (.file a f) :=
  gen_opens (Or.inr (Or.inl ⟨d, hd, rfl⟩)) (.own rfl) hf

theorem authenticator_opens {a : A} {st : State} {k f : ℕ} (hk : k ∈ st.authenticators)
    (hf : (f, st.cur) ∈ st.files) :
    Knows HonestD {.authenticator a k} (writes a st) (.file a f) :=
  gen_opens (Or.inr (Or.inr (Or.inl ⟨k, hk, rfl⟩)))
    (.derive (.auth a k) (fun _ ht => .own ht)) hf

theorem password_opens {a : A} {st : State} {f : ℕ} (hp : st.password = true)
    (hf : (f, st.cur) ∈ st.files) : Knows HonestD {.password a} (writes a st) (.file a f) :=
  gen_opens (Or.inr (Or.inr (Or.inr ⟨hp, rfl⟩))) (.derive (.opaque a) (fun _ ht => .own ht)) hf

theorem recovery_opens {a : A} {st : State} {f : ℕ} (hf : (f, st.cur) ∈ st.files) :
    Knows HonestD {.recovery a} (writes a st) (.file a f) :=
  gen_opens (Or.inl rfl) (.own rfl) hf

end Accounts.Wrapping
