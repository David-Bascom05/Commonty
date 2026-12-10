set_option autoImplicit false
set_option relaxedAutoImplicit false
/-!
The notify-only key on a phone (docs/design/feed.md, Notify-only key;
`core/feed`'s notify.rs, the app's notify.rs, Notify.kt).

Keys come one way: a space's key of an epoch gives its reader key, the
reader key gives its preview key, and nothing gives anything back. A phone
keeps, without the person, its notify key and preview keys. Ciphertexts are
storage's (data under a space or file key, and keys wrapped under a space or
device key) or previews (words under a preview or notify key, with no key
inside).

Proved here:
* from the notify store and every ciphertext there is, only notify and
  preview keys can be had, so no storage ciphertext opens (`never_storage`);
* a preview is sent only to a device the account lists when it is sent, and
  a device taken out gets none after, short of being added again
  (`revoked_gets_no_previews`);
* a revoke moves each space's epoch on, so a preview made after it is under a
  preview key the taken-out phone's store never holds, even if the ciphertext
  reaches it some other way (`revoked_cannot_open`).
-/
namespace Transport.Notify

abbrev Dev := Nat
abbrev Space := Nat
abbrev Epoch := Nat

inductive Key where
  /-- a space's key of an epoch: storage -/
  | space (s : Space) (e : Epoch)
  /-- a file's or a chunk's own key -/
  | file (f : Nat)
  /-- the device key, behind the person -/
  | device (d : Dev)
  /-- a shared space's reader key of an epoch -/
  | reader (s : Space) (e : Epoch)
  /-- the preview key, made from the reader key -/
  | preview (s : Space) (e : Epoch)
  /-- a phone's notify key -/
  | notify (d : Dev)
  deriving DecidableEq

/-- what a key gives by derivation: one way only -/
def derive : Key → List Key
  | .space s e => [.reader s e]
  | .reader s e => [.preview s e]
  | _ => []

inductive Ct where
  /-- storage's contents under a space or file key -/
  | data (k : Key)
  /-- a key sealed under another: file keys, the epoch chain, the ring -/
  | wrap (under inner : Key)
  /-- a preview's words sealed to a key; no key inside -/
  | note (to : Key)
  /-- the Worker's or mail service's seal around a preview -/
  | outer (to : Key) (inner : Ct)

/-- the keys storage and the account wrap under: never a notify or preview key -/
def storageKey : Key → Prop
  | .space _ _ | .file _ | .device _ => True
  | _ => False

/-- what storage and the services make: wraps only under storage's keys -/
def wf : Ct → Prop
  | .wrap under _ => storageKey under
  | .outer _ c => wf c
  | _ => True

/-- what a holder of `store` can come to know from the ciphertexts `cts` -/
inductive Knows (store : List Key) (cts : List Ct) : Key → Prop where
  | held (k : Key) : k ∈ store → Knows store cts k
  | derived (k k' : Key) : Knows store cts k → k' ∈ derive k → Knows store cts k'
  | unwrapped (u k : Key) : Ct.wrap u k ∈ cts → Knows store cts u → Knows store cts k

/-- a notify-store key -/
def notifyOnly : Key → Prop
  | .notify _ | .preview _ _ => True
  | _ => False

theorem derive_notifyOnly (k k' : Key) (h : notifyOnly k) (h' : k' ∈ derive k) : notifyOnly k' := by
  cases k <;> simp [notifyOnly, derive] at h h' ⊢

/-- From the notify store, whatever ciphertexts are about, only notify and
preview keys can be had. -/
theorem knows_notifyOnly (store : List Key) (cts : List Ct)
    (hs : ∀ k ∈ store, notifyOnly k) (hc : ∀ c ∈ cts, wf c) :
    ∀ k, Knows store cts k → notifyOnly k := by
  intro k h
  induction h with
  | held k hk => exact hs k hk
  | derived k k' _ hd ih => exact derive_notifyOnly k k' ih hd
  | unwrapped u k hw _ ih =>
    have := hc _ hw
    cases u <;> simp [wf, storageKey, notifyOnly] at this ih

/-- what opens a ciphertext -/
def opensWith : Ct → Key → Prop
  | .data k, k' => k = k'
  | .wrap u _, k' => u = k'
  | .note to, k' => to = k'
  | .outer to _, k' => to = k'

/-- storage's ciphertexts: data under a space or file key -/
def storageCt : Ct → Prop
  | .data (.space _ _) | .data (.file _) => True
  | _ => False

/-- The notify key never decrypts storage: no storage ciphertext opens with
anything the notify store yields. -/
theorem never_storage (store : List Key) (cts : List Ct)
    (hs : ∀ k ∈ store, notifyOnly k) (hc : ∀ c ∈ cts, wf c)
    (c : Ct) (hsc : storageCt c) (k : Key) (hk : Knows store cts k) : ¬ opensWith c k := by
  have hn := knows_notifyOnly store cts hs hc k hk
  intro ho
  cases c with
  | data k0 =>
    simp only [opensWith] at ho
    subst ho
    cases k0 <;> simp [storageCt, notifyOnly] at hsc hn
  | wrap _ _ => simp [storageCt] at hsc
  | note _ => simp [storageCt] at hsc
  | outer _ _ => simp [storageCt] at hsc

/-! Sending previews. The Worker (and the mail service) send a preview to
a device only while the newest chain lists it; a revoke takes it out and
moves every space's epoch on. -/

structure St where
  /-- the devices the account's newest chain lists -/
  devices : List Dev
  /-- each space's epoch now -/
  epoch : Space → Epoch
  /-- what each phone's notify store holds -/
  stores : Dev → List Key
  /-- previews sent: to whom, under which preview key -/
  sent : List (Dev × Key)

inductive Ev where
  /-- a device added to the account -/
  | add (d : Dev)
  /-- a device taken out: a new epoch for every space -/
  | revoke (d : Dev)
  /-- an unlocked phone keeps its store: its notify key and the preview keys
  of the spaces' epochs now; only a listed device can unlock -/
  | keep (d : Dev) (spaces : List Space)
  /-- a member's app seals a preview of `s`; it goes to every listed device -/
  | note (s : Space)

def step (st : St) : Ev → St
  | .add d => { st with devices := d :: st.devices }
  | .revoke d => { st with devices := st.devices.filter (fun x => decide (x ≠ d)),
                           epoch := fun s => st.epoch s + 1 }
  | .keep d spaces =>
    if d ∈ st.devices then
      { st with stores := fun x => if x = d then .notify d :: spaces.map (fun s => .preview s (st.epoch s)) else st.stores x }
    else st
  | .note s => { st with sent := st.devices.map (fun d => (d, .preview s (st.epoch s))) ++ st.sent }

def run (st : St) : List Ev → St
  | [] => st
  | e :: es => run (step st e) es

def readds (d : Dev) : Ev → Prop
  | .add d' => d' = d
  | _ => False

theorem sent_listed (st : St) (e : Ev) (d : Dev) (k : Key) (h : (d, k) ∈ (step st e).sent) :
    (d, k) ∈ st.sent ∨ d ∈ st.devices := by
  cases e with
  | add _ => exact Or.inl h
  | revoke _ => exact Or.inl h
  | keep d' sp =>
    by_cases hc : d' ∈ st.devices
    · simp only [step, hc, ite_true] at h; exact Or.inl h
    · simp only [step, hc, ite_false] at h; exact Or.inl h
  | note s =>
    simp only [step, List.mem_append, List.mem_map] at h
    rcases h with ⟨x, hx, he⟩ | h
    · simp only [Prod.mk.injEq] at he
      exact Or.inr (he.1 ▸ hx)
    · exact Or.inl h

theorem unlisted_stays (st : St) (e : Ev) (d : Dev) (h : d ∉ st.devices) (g : ¬ readds d e) :
    d ∉ (step st e).devices := by
  cases e with
  | add d' =>
    simp only [step, List.mem_cons]
    rintro (rfl | h')
    · exact g rfl
    · exact h h'
  | revoke d' =>
    simp only [step, List.mem_filter]
    exact fun h' => h h'.1
  | keep d' sp =>
    by_cases hc : d' ∈ st.devices
    · simp only [step, hc, ite_true]; exact h
    · simp only [step, hc, ite_false]; exact h
  | note _ => exact h

/-- A device taken out gets no previews: after its revoke, every run of
events that does not add it again sends it nothing new. -/
theorem revoked_gets_no_previews (d : Dev) :
    ∀ (es : List Ev) (st : St), d ∉ st.devices → (∀ e ∈ es, ¬ readds d e) →
      ∀ k, (d, k) ∈ (run st es).sent → (d, k) ∈ st.sent := by
  intro es
  induction es with
  | nil => intro st _ _ k h; exact h
  | cons e es ih =>
    intro st hd hg k h
    have he : ¬ readds d e := hg e (List.mem_cons_self ..)
    have hrest : ∀ e' ∈ es, ¬ readds d e' := fun e' m => hg e' (List.mem_cons_of_mem _ m)
    have h1 := ih (step st e) (unlisted_stays st e d hd he) hrest k h
    rcases sent_listed st e d k h1 with h2 | h3
    · exact h2
    · exact absurd h3 hd

theorem after_revoke (st : St) (d : Dev) (es : List Ev) (hg : ∀ e ∈ es, ¬ readds d e) (k : Key)
    (h : (d, k) ∈ (run st (.revoke d :: es)).sent) : (d, k) ∈ (step st (.revoke d)).sent := by
  apply revoked_gets_no_previews d es (step st (.revoke d))
  · simp [step, List.mem_filter]
  · exact hg
  · exact h

/-- epochs only move on -/
theorem epoch_mono (st : St) (e : Ev) (s : Space) : st.epoch s ≤ (step st e).epoch s := by
  cases e with
  | add _ => exact Nat.le_refl _
  | revoke _ => exact Nat.le_succ _
  | keep d sp =>
    by_cases hc : d ∈ st.devices
    · simp only [step, hc, ite_true]; exact Nat.le_refl _
    · simp only [step, hc, ite_false]; exact Nat.le_refl _
  | note _ => exact Nat.le_refl _

/-- what a taken-out device's store holds stays below the epoch of the revoke -/
def below (st : St) (d : Dev) (bound : Space → Epoch) : Prop :=
  ∀ s e, Key.preview s e ∈ st.stores d → e < bound s

theorem below_stays (st : St) (e : Ev) (d : Dev) (bound : Space → Epoch)
    (hd : d ∉ st.devices) (hb : below st d bound) : below (step st e) d bound := by
  intro s ep hk
  cases e with
  | add _ => exact hb s ep hk
  | revoke _ => exact hb s ep hk
  | keep d' sp =>
    by_cases hc : d' ∈ st.devices
    · simp only [step, hc, ite_true] at hk
      by_cases hx : d = d'
      · subst hx; exact absurd hc hd
      · simp only [hx, ite_false] at hk; exact hb s ep hk
    · simp only [step, hc, ite_false] at hk; exact hb s ep hk
  | note _ => exact hb s ep hk

/-- A preview made after a device's revoke is under a key its store never
holds: the revoke moved every epoch past whatever it kept. -/
theorem revoked_cannot_open (st : St) (d : Dev)
    (hkept : ∀ s e, Key.preview s e ∈ st.stores d → e ≤ st.epoch s) :
    ∀ (es : List Ev), (∀ e ∈ es, ¬ readds d e) →
      let st' := run (step st (.revoke d)) es
      ∀ s, Key.preview s (st'.epoch s) ∉ st'.stores d := by
  intro es hg
  -- the store stays below the revoke's new epochs, and epochs only grow
  have key : ∀ (es : List Ev) (cur : St), d ∉ cur.devices → (∀ e ∈ es, ¬ readds d e) →
      below cur d (fun s => st.epoch s + 1) → (∀ s, st.epoch s + 1 ≤ cur.epoch s) →
      below (run cur es) d (fun s => st.epoch s + 1) ∧ (∀ s, st.epoch s + 1 ≤ (run cur es).epoch s) := by
    intro es
    induction es with
    | nil => intro cur _ _ hb he; exact ⟨hb, he⟩
    | cons e es ih =>
      intro cur hd hg hb he
      have g1 : ¬ readds d e := hg e (List.mem_cons_self ..)
      exact ih (step cur e) (unlisted_stays cur e d hd g1) (fun e' m => hg e' (List.mem_cons_of_mem _ m))
        (below_stays cur e d _ hd hb) (fun s => Nat.le_trans (he s) (epoch_mono cur e s))
  have h0 : d ∉ (step st (.revoke d)).devices := by simp [step, List.mem_filter]
  have hb0 : below (step st (.revoke d)) d (fun s => st.epoch s + 1) := by
    intro s e hk
    exact Nat.lt_succ_of_le (hkept s e hk)
  have he0 : ∀ s, st.epoch s + 1 ≤ (step st (.revoke d)).epoch s := fun s => Nat.le_refl _
  obtain ⟨hb, he⟩ := key es _ h0 hg hb0 he0
  intro _ s hk
  exact absurd (hb s _ hk) (Nat.not_lt.mpr (he s))

end Transport.Notify
