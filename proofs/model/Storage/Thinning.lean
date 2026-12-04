import Storage.Basic

/-!
Property 6: thinning history never removes the newest version or anything in the full-keep
window.

The default policy: every version for 30 days, then one a day for a year, then one a month.
A version is kept when it is inside the full-keep window, or when it is the newest of its
bucket: its day while it is under a year old, its month after. Buckets are fixed calendar
slots (`time / day`, `time / month`), so repeated runs agree with each other.

* `thin_sublist`: the result is a sublist of the input (a subset, order kept).
* `thin_keeps_newest`: the newest version is kept.
* `thin_keeps_window`: every version inside the window is kept.
* `thin_idem`: thinning twice at the same time is thinning once.
* `thin_keeps_bucket`: every bucket that had a version still has one.
* `byRate_*`: the default chooses by size and change rate (Rust `history::default_policy`):
  a large file saved at least `often` times in the last `window` seconds is thinned by the
  policy, anything else kept whole. Whichever it chooses, the guarantees above hold: the
  newest and the window are kept, the result is a sublist, and choosing again is the same.
-/

namespace Storage.Thinning

structure Policy where
  /-- Keep everything younger than this (30 days). -/
  fullKeep : ℕ
  /-- One a day until this age (a year), one a month after. -/
  dailyUntil : ℕ
  day : ℕ
  month : ℕ

def defaultPolicy : Policy :=
  { fullKeep := 30 * 86400, dailyUntil := 365 * 86400, day := 86400, month := 30 * 86400 }

structure Version where
  id : ℕ
  /-- Seconds. -/
  time : ℕ
deriving DecidableEq

/-- The slot a version competes in: its day while younger than `dailyUntil`, its month after. -/
def bucket (p : Policy) (now : ℕ) (t : ℕ) : Bool × ℕ :=
  if now - t ≤ p.dailyUntil then (false, t / p.day) else (true, t / p.month)

def inWindow (p : Policy) (now : ℕ) (v : Version) : Prop := now - v.time ≤ p.fullKeep

/-- Newest of its bucket among `vs`. -/
def newestInBucket (p : Policy) (now : ℕ) (vs : List Version) (v : Version) : Prop :=
  ∀ w ∈ vs, bucket p now w.time = bucket p now v.time → w.time ≤ v.time

def keep (p : Policy) (now : ℕ) (vs : List Version) (v : Version) : Prop :=
  inWindow p now v ∨ newestInBucket p now vs v

instance (p : Policy) (now : ℕ) (vs : List Version) (v : Version) : Decidable (keep p now vs v) := by
  unfold keep inWindow newestInBucket; infer_instance

/-- The thinning function. -/
def thin (p : Policy) (now : ℕ) (vs : List Version) : List Version :=
  vs.filter fun v => decide (keep p now vs v)

theorem thin_sublist (p : Policy) (now : ℕ) (vs : List Version) : (thin p now vs).Sublist vs :=
  List.filter_sublist

theorem thin_subset (p : Policy) (now : ℕ) (vs : List Version) (v : Version)
    (h : v ∈ thin p now vs) : v ∈ vs :=
  (thin_sublist p now vs).subset h

theorem mem_thin (p : Policy) (now : ℕ) (vs : List Version) (v : Version) :
    v ∈ thin p now vs ↔ v ∈ vs ∧ keep p now vs v := by
  simp [thin]

/-- The newest version (any version no other is newer than) is kept. -/
theorem thin_keeps_newest (p : Policy) (now : ℕ) (vs : List Version) (v : Version) (hv : v ∈ vs)
    (hnew : ∀ w ∈ vs, w.time ≤ v.time) : v ∈ thin p now vs :=
  (mem_thin p now vs v).mpr ⟨hv, Or.inr fun w hw _ => hnew w hw⟩

/-- Every version inside the full-keep window is kept. -/
theorem thin_keeps_window (p : Policy) (now : ℕ) (vs : List Version) (v : Version) (hv : v ∈ vs)
    (hw : now - v.time ≤ p.fullKeep) : v ∈ thin p now vs :=
  (mem_thin p now vs v).mpr ⟨hv, Or.inl hw⟩

/-- With the default policy: every version under 30 days old is kept. -/
theorem default_keeps_30_days (now : ℕ) (vs : List Version) (v : Version) (hv : v ∈ vs)
    (hw : now - v.time ≤ 30 * 86400) : v ∈ thin defaultPolicy now vs :=
  thin_keeps_window _ now vs v hv hw

/-- Keeping is stable under thinning: what was kept is kept again. -/
theorem keep_thin (p : Policy) (now : ℕ) (vs : List Version) (v : Version)
    (h : keep p now vs v) : keep p now (thin p now vs) v := by
  rcases h with h | h
  · exact Or.inl h
  · exact Or.inr fun w hw hb => h w (thin_subset p now vs w hw) hb

/-- Thinning twice at the same time is thinning once. -/
theorem thin_idem (p : Policy) (now : ℕ) (vs : List Version) :
    thin p now (thin p now vs) = thin p now vs := by
  unfold thin
  apply List.filter_eq_self.mpr
  intro v hv
  rw [List.mem_filter] at hv
  simp only [decide_eq_true_eq] at hv ⊢
  exact keep_thin p now vs v hv.2

/-- Every bucket that had a version keeps one: the newest of the bucket. -/
theorem thin_keeps_bucket (p : Policy) (now : ℕ) (vs : List Version) (v : Version) (hv : v ∈ vs) :
    ∃ w ∈ thin p now vs, bucket p now w.time = bucket p now v.time ∧ v.time ≤ w.time := by
  let B := vs.filter fun w => bucket p now w.time = bucket p now v.time
  have hvB : v ∈ B := by simp [B, hv]
  obtain ⟨w, hwB, hmax⟩ : ∃ w ∈ B, ∀ u ∈ B, u.time ≤ w.time := by
    have hne : B.toFinset.Nonempty := ⟨v, List.mem_toFinset.mpr hvB⟩
    obtain ⟨w, hw, hmax⟩ := B.toFinset.exists_max_image Version.time hne
    exact ⟨w, List.mem_toFinset.mp hw, fun u hu => hmax u (List.mem_toFinset.mpr hu)⟩
  simp only [B, List.mem_filter, decide_eq_true_eq] at hwB
  refine ⟨w, (mem_thin p now vs w).mpr ⟨hwB.1, Or.inr fun u hu hb => ?_⟩, hwB.2, ?_⟩
  · exact hmax u (by simp [B, hu, hb, hwB.2])
  · exact hmax v hvB

/-! ### Choosing by change rate -/

/-- Versions saved in the last `window` seconds (Rust `count_since`, `since = now - window`
floored at 0). -/
def recent (window now : ℕ) (vs : List Version) : ℕ :=
  (vs.filter fun v => decide (now - window ≤ v.time)).length

/-- The default for a file: thinned by `p` when it is large and changes often, else kept. -/
def byRate (p : Policy) (large : Bool) (window often now : ℕ) (vs : List Version) :
    List Version :=
  if large = true ∧ often ≤ recent window now vs then thin p now vs else vs

theorem byRate_sublist (p : Policy) (large : Bool) (window often now : ℕ) (vs : List Version) :
    (byRate p large window often now vs).Sublist vs := by
  unfold byRate; split
  · exact thin_sublist p now vs
  · exact List.Sublist.refl vs

theorem byRate_keeps_newest (p : Policy) (large : Bool) (window often now : ℕ)
    (vs : List Version) (v : Version) (hv : v ∈ vs) (hnew : ∀ w ∈ vs, w.time ≤ v.time) :
    v ∈ byRate p large window often now vs := by
  unfold byRate; split
  · exact thin_keeps_newest p now vs v hv hnew
  · exact hv

theorem byRate_keeps_window (p : Policy) (large : Bool) (window often now : ℕ)
    (vs : List Version) (v : Version) (hv : v ∈ vs) (hw : now - v.time ≤ p.fullKeep) :
    v ∈ byRate p large window often now vs := by
  unfold byRate; split
  · exact thin_keeps_window p now vs v hv hw
  · exact hv

/-- Choosing again at the same time changes nothing, though thinning may have taken the file
below the rate: what was thinned is already thin. -/
theorem byRate_idem (p : Policy) (large : Bool) (window often now : ℕ) (vs : List Version) :
    byRate p large window often now (byRate p large window often now vs) =
      byRate p large window often now vs := by
  by_cases h : large = true ∧ often ≤ recent window now vs
  · have e : byRate p large window often now vs = thin p now vs := by simp [byRate, h]
    rw [e]
    unfold byRate; split
    · exact thin_idem p now vs
    · rfl
  · have e : byRate p large window often now vs = vs := by simp [byRate, h]
    rw [e, e]

/-- The default policy and the Rust window: a file under the rate is never thinned. -/
theorem byRate_rare_kept (p : Policy) (large : Bool) (window often now : ℕ) (vs : List Version)
    (h : recent window now vs < often) : byRate p large window often now vs = vs := by
  unfold byRate; split
  · rename_i h'; exact absurd h'.2 (Nat.not_le.mpr h)
  · rfl

end Storage.Thinning
