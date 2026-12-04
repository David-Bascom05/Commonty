import Mathlib

/-!
Where boxes are (docs/design/storage.md, Placement). The placement proofs
(`PlacementRule`, `PlacementDistinct`) take each place's region and home as given. Here is
where a device gets them: only from statements it checks (`storage/store/src/locate.rs`).

* A statement claim box `b` is in region `r` and home `h`. A device takes it only when the
  signature checks under the Worker's key.
* A name claim box `b`'s home is `h`. A device takes it only when its signer is one of the
  owner's signers and the signature checks under that signer's key.
* `Sound verify k signed`: a signature checks under `k` only on what `k`'s holder signed (the
  scheme is unforgeable). A hypothesis, as `SigSound` in `Integrity`.

Boxes, and anyone else, may send any statements and names, forged or moved to another box.

* `region_signed_by_worker`: a region a device uses for a box is one the Worker signed for that
  very box.
* `home_signed`: a home a device uses for a box is the owner's name for it, signed by one of the
  owner's signers, or the home the Worker signed for that box.
* `box_cannot_place_itself`: so when nothing the Worker or the owner signed mentions a box, the
  box is in no region and no home a device takes (the code's "unknown"), whatever it sends.
-/

namespace Storage.Located

variable {B K S : Type} [DecidableEq B]

/-- What the Worker signs: a box, its region and its home. -/
structure Where (B : Type) where
  box : B
  region : String
  home : String
deriving DecidableEq

/-- A statement as it arrives: what it claims, and a signature. -/
structure Statement (B S : Type) where
  claim : Where B
  sig : S

/-- An owner's name for a box's home, with the key that claims to have signed it. -/
structure Name (B K S : Type) where
  box : B
  home : String
  signer : K
  sig : S

/-- An unforgeable signature: it checks under `k` only on what `k`'s holder signed. -/
def Sound {M : Type} (verify : K → M → S → Bool) (k : K) (signed : M → Prop) : Prop :=
  ∀ m σ, verify k m σ = true → signed m

/-- The statements a device takes for box `b`. -/
def takenFor (verify : K → Where B → S → Bool) (worker : K) (b : B)
    (ss : List (Statement B S)) : List (Statement B S) :=
  ss.filter (fun s => verify worker s.claim s.sig && decide (s.claim.box = b))

/-- The region a device uses for `b`: the first statement it takes (the code takes the newest). -/
def regionOf (verify : K → Where B → S → Bool) (worker : K) (b : B)
    (ss : List (Statement B S)) : Option String :=
  ((takenFor verify worker b ss).head?).map (fun s => s.claim.region)

/-- The names a device takes for `b`: signed by one of the owner's signers. -/
def namesFor (verifyName : K → B × String → S → Bool) (owner : K → Prop) [DecidablePred owner]
    (b : B) (ns : List (Name B K S)) : List (Name B K S) :=
  ns.filter (fun n => decide (owner n.signer) && verifyName n.signer (n.box, n.home) n.sig
    && decide (n.box = b))

/-- The home a device uses for `b`: the owner's name when there is one, else the Worker's. -/
def homeOf (verify : K → Where B → S → Bool) (verifyName : K → B × String → S → Bool)
    (worker : K) (owner : K → Prop) [DecidablePred owner] (b : B)
    (ss : List (Statement B S)) (ns : List (Name B K S)) : Option String :=
  match (namesFor verifyName owner b ns).head? with
  | some n => some n.home
  | none => ((takenFor verify worker b ss).head?).map (fun s => s.claim.home)

theorem mem_takenFor {verify : K → Where B → S → Bool} {worker : K} {b : B}
    {ss : List (Statement B S)} {s : Statement B S} (h : s ∈ takenFor verify worker b ss) :
    verify worker s.claim s.sig = true ∧ s.claim.box = b := by
  unfold takenFor at h
  simp only [List.mem_filter, Bool.and_eq_true, decide_eq_true_eq] at h
  exact h.2

/-- A region a device uses for a box is one the Worker signed for that very box. -/
theorem region_signed_by_worker (verify : K → Where B → S → Bool) (worker : K)
    (signed : Where B → Prop) (hs : Sound verify worker signed) (b : B)
    (ss : List (Statement B S)) (r : String) (h : regionOf verify worker b ss = some r) :
    ∃ w, signed w ∧ w.box = b ∧ w.region = r := by
  unfold regionOf at h
  rcases hh : (takenFor verify worker b ss).head? with _ | s
  · simp [hh] at h
  · simp only [hh, Option.map_some, Option.some.injEq] at h
    have hm := mem_takenFor (List.mem_of_mem_head? hh)
    exact ⟨s.claim, hs _ _ hm.1, hm.2, h⟩

/-- A home a device uses for a box is the owner's name for it, signed by one of the owner's
signers, or the home the Worker signed for that box. -/
theorem home_signed (verify : K → Where B → S → Bool) (verifyName : K → B × String → S → Bool)
    (worker : K) (signed : Where B → Prop) (hs : Sound verify worker signed)
    (owner : K → Prop) [DecidablePred owner] (named : K → B × String → Prop)
    (hn : ∀ k, owner k → Sound verifyName k (named k)) (b : B)
    (ss : List (Statement B S)) (ns : List (Name B K S)) (h : String)
    (hh : homeOf verify verifyName worker owner b ss ns = some h) :
    (∃ k, owner k ∧ named k (b, h)) ∨ (∃ w, signed w ∧ w.box = b ∧ w.home = h) := by
  unfold homeOf at hh
  rcases hn' : (namesFor verifyName owner b ns).head? with _ | n
  · rw [hn'] at hh
    right
    rcases ht : (takenFor verify worker b ss).head? with _ | s
    · simp [ht] at hh
    · simp only [ht, Option.map_some, Option.some.injEq] at hh
      have hm := mem_takenFor (List.mem_of_mem_head? ht)
      exact ⟨s.claim, hs _ _ hm.1, hm.2, hh⟩
  · rw [hn'] at hh
    simp only [Option.some.injEq] at hh
    left
    have hm := List.mem_of_mem_head? hn'
    unfold namesFor at hm
    simp only [List.mem_filter, Bool.and_eq_true, decide_eq_true_eq] at hm
    obtain ⟨_, ⟨⟨ho, hv⟩, hb⟩⟩ := hm
    refine ⟨n.signer, ho, ?_⟩
    have := hn n.signer ho _ _ hv
    rw [hb, hh] at this
    exact this

/-- When nothing the Worker signed is about box `b`, and no signer of the owner named its home,
a device places `b` in no region and no home, whatever statements and names arrive. -/
theorem box_cannot_place_itself (verify : K → Where B → S → Bool)
    (verifyName : K → B × String → S → Bool) (worker : K) (signed : Where B → Prop)
    (hs : Sound verify worker signed) (owner : K → Prop) [DecidablePred owner]
    (named : K → B × String → Prop) (hn : ∀ k, owner k → Sound verifyName k (named k)) (b : B)
    (hw : ∀ w, signed w → w.box ≠ b) (ho : ∀ k h, owner k → ¬ named k (b, h))
    (ss : List (Statement B S)) (ns : List (Name B K S)) :
    regionOf verify worker b ss = none ∧ homeOf verify verifyName worker owner b ss ns = none := by
  constructor
  · rcases h : regionOf verify worker b ss with _ | r
    · rfl
    · obtain ⟨w, hsw, hb, _⟩ := region_signed_by_worker verify worker signed hs b ss r h
      exact absurd hb (hw w hsw)
  · rcases h : homeOf verify verifyName worker owner b ss ns with _ | x
    · rfl
    · rcases home_signed verify verifyName worker signed hs owner named hn b ss ns x h with
        ⟨k, hk, hnk⟩ | ⟨w, hsw, hb, _⟩
      · exact absurd hnk (ho k x hk)
      · exact absurd hb (hw w hsw)

end Storage.Located
