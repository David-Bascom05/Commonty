import Std
set_option autoImplicit false
set_option relaxedAutoImplicit false
/-!
The box's side of remote computers (docs/design/compute.md, Remote
computers), as `core/compute/box/src/order.rs` and `host.rs` do it.

- Orders: the box takes an order only if its sequence is above every one it
  took before (`order::verify` with the kept `State.sequence`). So no order is
  taken twice, and those taken are in the controller's order.
- Users: a new computer gets the lowest user of the box's range that no
  computer holds, trashed ones included (`host::free_uid`); a user is freed
  only when its computer is purged. So no two computers ever share a user,
  and every user is from the range the egress rules match.
- Disks only grow (`Computer::resize`).
- One NIC per private network, at most four (`Computer::check`): each
  network is checked against the ones before it, so none is named twice.
-/
namespace Compute.Box

/-! ## Orders, each taken once -/

/-- Take sequence `s` with `last` kept: the new kept value, and whether
    it was taken. -/
def take (last s : Nat) : Nat × Bool :=
  if last < s then (s, true) else (last, false)

/-- The sequences taken from a stream, from a kept `last`. -/
def taken : Nat → List Nat → List Nat
  | _, [] => []
  | last, s :: rest =>
    if last < s then s :: taken s rest else taken last rest

theorem taken_above (last : Nat) (l : List Nat) : ∀ x ∈ taken last l, last < x := by
  induction l generalizing last with
  | nil => simp [taken]
  | cons s rest ih =>
    intro x hx
    unfold taken at hx
    split at hx
    · next h =>
      simp only [List.mem_cons] at hx
      rcases hx with rfl | hx
      · exact h
      · exact Nat.lt_trans h (ih s x hx)
    · exact ih last x hx

/-- What is taken is strictly increasing: every order once, in order,
    whatever the controller (or anyone replaying its envelopes) sends. -/
theorem taken_increasing (last : Nat) (l : List Nat) : (taken last l).Pairwise (· < ·) := by
  induction l generalizing last with
  | nil => simp [taken]
  | cons s rest ih =>
    unfold taken
    split
    · exact List.Pairwise.cons (fun x hx => taken_above s rest x hx) (ih s)
    · exact ih last

theorem taken_once (last : Nat) (l : List Nat) : (taken last l).Nodup :=
  (taken_increasing last l).imp (fun h => Nat.ne_of_lt h)

/-! ## A user per computer, never shared -/

/-- The lowest user in `lo..hi` not held. -/
def freeUid (lo hi : Nat) (held : List Nat) : Option Nat :=
  (List.range' lo (hi + 1 - lo)).find? (fun u => !held.contains u)

theorem freeUid_spec (lo hi : Nat) (held : List Nat) (u : Nat)
    (h : freeUid lo hi held = some u) : u ∉ held ∧ lo ≤ u ∧ u ≤ hi := by
  unfold freeUid at h
  have hp := List.find?_some h
  have hm := List.mem_of_find?_eq_some h
  simp at hp
  rw [List.mem_range'_1] at hm
  refine ⟨hp, hm.1, ?_⟩
  omega

/-- The box's computers: (computer, user), trashed ones included. -/
abbrev Held := List (Nat × Nat)

def create (lo hi : Nat) (h : Held) (c : Nat) : Held :=
  if h.any (fun p => p.1 = c) then h
  else match freeUid lo hi (h.map Prod.snd) with
    | none => h
    | some u => (c, u) :: h

def purge (h : Held) (c : Nat) : Held := h.filter (fun p => p.1 ≠ c)

inductive Ev where
  | create (c : Nat)
  | purge (c : Nat)

def step (lo hi : Nat) (h : Held) : Ev → Held
  | .create c => create lo hi h c
  | .purge c => purge h c

/-- No two computers share a user, and every user is the range's. -/
def Good (lo hi : Nat) (h : Held) : Prop :=
  (h.map Prod.snd).Nodup ∧ ∀ p ∈ h, lo ≤ p.2 ∧ p.2 ≤ hi

theorem filter_snd_nodup (q : Nat × Nat → Bool) (l : Held)
    (h : (l.map Prod.snd).Nodup) : ((l.filter q).map Prod.snd).Nodup := by
  induction l with
  | nil => simp
  | cons x xs ih =>
    simp only [List.map_cons, List.nodup_cons] at h
    by_cases hq : q x = true
    · simp only [List.filter_cons, hq, ite_true, List.map_cons, List.nodup_cons]
      refine ⟨?_, ih h.2⟩
      intro hm
      apply h.1
      simp only [List.mem_map, List.mem_filter] at hm ⊢
      obtain ⟨y, ⟨hy, _⟩, he⟩ := hm
      exact ⟨y, hy, he⟩
    · simp only [List.filter_cons, hq]
      exact ih h.2

theorem step_good (lo hi : Nat) (h : Held) (e : Ev) (g : Good lo hi h) :
    Good lo hi (step lo hi h e) := by
  cases e with
  | create c =>
    simp only [step, create]
    split
    · exact g
    · split
      · exact g
      · next u hu =>
        have s := freeUid_spec lo hi _ u hu
        refine ⟨List.nodup_cons.mpr ⟨s.1, g.1⟩, ?_⟩
        intro p hp
        simp only [List.mem_cons] at hp
        rcases hp with rfl | hp
        · exact s.2
        · exact g.2 p hp
  | purge c =>
    refine ⟨filter_snd_nodup _ h g.1, ?_⟩
    intro p hp
    exact g.2 p (List.mem_filter.mp hp).1

/-- From an empty box, whatever computers are made and purged, no two ever
    share a user, and each user is one the egress rules match. -/
theorem users_never_shared (lo hi : Nat) (evs : List Ev) :
    Good lo hi (evs.foldl (step lo hi) []) := by
  suffices ∀ s, Good lo hi s → Good lo hi (evs.foldl (step lo hi) s) from
    this [] ⟨List.nodup_nil, by simp⟩
  induction evs with
  | nil => intro s g; exact g
  | cons e es ih => intro s g; exact ih _ (step_good lo hi s e g)

/-! ## Disks only grow -/

structure Disks where
  root : Nat
  home : Nat

def resizeOk (old new : Disks) : Bool := old.root ≤ new.root && old.home ≤ new.home

/-- Over any run of accepted resizes, neither disk is ever smaller than it
    was made. -/
theorem disks_only_grow (d : Disks) (rs : List Disks) :
    let final := rs.foldl (fun cur n => if resizeOk cur n then n else cur) d
    d.root ≤ final.root ∧ d.home ≤ final.home := by
  induction rs generalizing d with
  | nil => simp
  | cons n rest ih =>
    simp only [List.foldl_cons]
    split
    · next h =>
      simp only [resizeOk, Bool.and_eq_true, decide_eq_true_eq] at h
      have := ih n
      exact ⟨Nat.le_trans h.1 this.1, Nat.le_trans h.2 this.2⟩
    · exact ih d

/-! ## A NIC per private network -/

def maxNetworks : Nat := 4

/-- `Computer::check`'s loop: each network against those before it. -/
def nicsOk : List Nat → List Nat → Bool
  | _, [] => true
  | before, n :: rest => if n ∈ before then false else nicsOk (n :: before) rest

theorem nicsOk_spec : ∀ (l before : List Nat), nicsOk before l = true →
    l.Nodup ∧ ∀ x ∈ l, x ∉ before
  | [], _, _ => by simp
  | n :: rest, before, h => by
    unfold nicsOk at h
    split at h
    · exact absurd h (by simp)
    · next hn =>
      obtain ⟨hnd, hout⟩ := nicsOk_spec rest (n :: before) h
      refine ⟨List.nodup_cons.mpr ⟨fun hm => hout n hm (by simp), hnd⟩, ?_⟩
      intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact hn
      · exact fun hb => hout x hx (List.mem_cons_of_mem _ hb)

def networksOk (l : List Nat) : Bool := decide (l.length ≤ maxNetworks) && nicsOk [] l

/-- A computer the box takes is on each network once, so each network has
    one NIC (one port, one link), and on at most four. -/
theorem networks_one_nic_each (l : List Nat) (h : networksOk l = true) :
    l.Nodup ∧ l.length ≤ maxNetworks := by
  unfold networksOk at h
  rw [Bool.and_eq_true] at h
  exact ⟨(nicsOk_spec l [] h.2).1, of_decide_eq_true h.1⟩

end Compute.Box
