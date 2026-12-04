import Storage.Basic

/-!
Property 9: boxes and the Worker learn sizes, counts and locations, and nothing else.

An owner's stored state is a key and a list of bundles (after chunking, dedup and packing):
each bundle's plaintext, ratio and sibling list. Bundle `b` is encrypted on the device, split
into pieces, and piece `j` goes to `pl[j]`. A bundle is named by a fingerprint keyed to the
owner.

A box sees, for each piece it holds: the bundle's name, the piece's index, the piece's bytes and
the signed sibling list. The Worker sees names and sibling lists.

The encryption assumption, stated as the hypothesis structure `Hiding` (symbolic, in the style
of Dolev-Yao, the usual idealisation of IND-CPA encryption and a PRF):
* what a box can observe of a piece's bytes depends on the plaintext only through its length
  (and on the bundle's position, ratio and piece index), not on the plaintext or the key;
* what it can observe of a keyed name depends only on the bundle's position (names are
  indistinguishable from fresh labels), not on the key or content.

* `box_view_independent`: two owner states with the same bundle sizes, ratios and sibling lists
  give every box an identical view, whatever their keys and plaintexts.
* `worker_view_independent`: the same for the Worker.

"Plaintext" here is the bundle as sealed: chunks compressed, then each padded to its Padmé
length (storage/core pad.rs) and encrypted. So a bundle's length is the sum of its chunks'
padded compressed sizes: what a box learns of a chunk's compressibility is that padded size,
the top O(log log L) bits of the compressed length (CRIME-style probing, mixing chosen data
into a chunk with secret data and watching sizes, gets only those bits). The theorem is
unchanged: it already lets boxes learn sizes.

This is a snapshot statement. See README.md, Findings: over time a box also sees when pieces arrive,
are read and are removed.
-/

namespace Storage.BoxView

variable {Key Pt Blob Name ObsB ObsN : Type*}

/-- One bundle as stored: plaintext, ratio, sibling list. -/
structure Bundle (Pt : Type*) where
  plaintext : Pt
  ratio : Ratio
  placement : Placement

structure Owner (Key Pt : Type*) where
  key : Key
  bundles : List (Bundle Pt)

/-- The storage pipeline's outputs: the bytes of piece `j` of the encrypted bundle at position
`b`, and the bundle's keyed name. -/
structure Pipeline (Key Pt Blob Name : Type*) where
  piece : Key → ℕ → Pt → Ratio → ℕ → Blob
  name : Key → ℕ → Name
  len : Pt → ℕ

/-- The encryption assumption (see the module doc). -/
structure Hiding (P : Pipeline Key Pt Blob Name) (ObsB ObsN : Type*) where
  obsBlob : Blob → ObsB
  obsName : Name → ObsN
  blob_hides : ∀ k k' b pt pt' r j, P.len pt = P.len pt' →
    obsBlob (P.piece k b pt r j) = obsBlob (P.piece k' b pt' r j)
  name_hides : ∀ k k' b, obsName (P.name k b) = obsName (P.name k' b)

/-- A box is a (region, home, box) path. -/
abbrev BoxPath := List ℕ

def boxOf (p : Place) : BoxPath := Place.domain .box p

/-- One entry of a box's view: name, piece index, piece bytes as observed, sibling list. -/
structure Entry (ObsB ObsN : Type*) where
  name : ObsN
  index : ℕ
  blob : ObsB
  siblings : Placement

/-- The indices of a sibling list that live on box `β`. -/
def onBox (β : BoxPath) (pl : Placement) : List ℕ :=
  (List.range pl.length).filter fun j => (pl[j]?).map boxOf = some β

def boxViewAux (P : Pipeline Key Pt Blob Name) (H : Hiding P ObsB ObsN) (k : Key) (β : BoxPath) :
    ℕ → List (Bundle Pt) → List (Entry ObsB ObsN)
  | _, [] => []
  | b, x :: rest =>
      (onBox β x.placement).map (fun j =>
        { name := H.obsName (P.name k b), index := j,
          blob := H.obsBlob (P.piece k b x.plaintext x.ratio j), siblings := x.placement }) ++
      boxViewAux P H k β (b + 1) rest

/-- Everything box `β` sees of an owner's storage. -/
def boxView (P : Pipeline Key Pt Blob Name) (H : Hiding P ObsB ObsN) (β : BoxPath)
    (o : Owner Key Pt) : List (Entry ObsB ObsN) :=
  boxViewAux P H o.key β 0 o.bundles

/-- Everything the Worker sees: names and sibling lists. -/
def workerViewAux (P : Pipeline Key Pt Blob Name) (H : Hiding P ObsB ObsN) (k : Key) :
    ℕ → List (Bundle Pt) → List (ObsN × Placement)
  | _, [] => []
  | b, x :: rest => (H.obsName (P.name k b), x.placement) :: workerViewAux P H k (b + 1) rest

def workerView (P : Pipeline Key Pt Blob Name) (H : Hiding P ObsB ObsN) (o : Owner Key Pt) :
    List (ObsN × Placement) :=
  workerViewAux P H o.key 0 o.bundles

/-- What the design says leaks: per bundle, its size, ratio and sibling list. -/
def leak (P : Pipeline Key Pt Blob Name) (o : Owner Key Pt) : List (ℕ × Ratio × Placement) :=
  o.bundles.map fun x => (P.len x.plaintext, x.ratio, x.placement)

theorem boxViewAux_eq (P : Pipeline Key Pt Blob Name) (H : Hiding P ObsB ObsN) (k k' : Key)
    (β : BoxPath) : ∀ (b : ℕ) (xs ys : List (Bundle Pt)),
    xs.map (fun x => (P.len x.plaintext, x.ratio, x.placement)) =
      ys.map (fun x => (P.len x.plaintext, x.ratio, x.placement)) →
    boxViewAux P H k β b xs = boxViewAux P H k' β b ys
  | _, [], [], _ => rfl
  | _, [], _ :: _, h => by simp at h
  | _, _ :: _, [], h => by simp at h
  | b, x :: xs, y :: ys, h => by
      simp only [List.map_cons, List.cons.injEq, Prod.mk.injEq] at h
      obtain ⟨⟨hlen, hr, hpl⟩, hrest⟩ := h
      simp only [boxViewAux, hr, hpl, H.name_hides k k' b,
        boxViewAux_eq P H k k' β (b + 1) xs ys hrest]
      congr 1
      apply List.map_congr_left
      intro j _
      rw [H.blob_hides k k' b x.plaintext y.plaintext y.ratio j hlen]

/-- Property 9: two owners whose stored bundles have the same sizes, ratios and sibling lists
give every box the same view, whatever their keys and plaintexts. So a box's view is a function
of sizes, counts and locations only. -/
theorem box_view_independent (P : Pipeline Key Pt Blob Name) (H : Hiding P ObsB ObsN)
    (o₁ o₂ : Owner Key Pt) (hleak : leak P o₁ = leak P o₂) (β : BoxPath) :
    boxView P H β o₁ = boxView P H β o₂ :=
  boxViewAux_eq P H o₁.key o₂.key β 0 o₁.bundles o₂.bundles hleak

theorem workerViewAux_eq (P : Pipeline Key Pt Blob Name) (H : Hiding P ObsB ObsN) (k k' : Key) :
    ∀ (b : ℕ) (xs ys : List (Bundle Pt)),
    xs.map (fun x => (P.len x.plaintext, x.ratio, x.placement)) =
      ys.map (fun x => (P.len x.plaintext, x.ratio, x.placement)) →
    workerViewAux P H k b xs = workerViewAux P H k' b ys
  | _, [], [], _ => rfl
  | _, [], _ :: _, h => by simp at h
  | _, _ :: _, [], h => by simp at h
  | b, x :: xs, y :: ys, h => by
      simp only [List.map_cons, List.cons.injEq, Prod.mk.injEq] at h
      obtain ⟨⟨_, _, hpl⟩, hrest⟩ := h
      simp only [workerViewAux, hpl, H.name_hides k k' b,
        workerViewAux_eq P H k k' (b + 1) xs ys hrest]

theorem worker_view_independent (P : Pipeline Key Pt Blob Name) (H : Hiding P ObsB ObsN)
    (o₁ o₂ : Owner Key Pt) (hleak : leak P o₁ = leak P o₂) :
    workerView P H o₁ = workerView P H o₂ :=
  workerViewAux_eq P H o₁.key o₂.key 0 o₁.bundles o₂.bundles hleak

end Storage.BoxView
