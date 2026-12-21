/-!
The scheduling pass (docs/design/projects.md, Scheduling). The code is
`core/projects/src/schedule.rs`: `set_aside` (the loop rule) and `plan` (the topological pass over
the follows graph that gives every automatic issue its start).

Days are working-day indices: the team's calendar numbers its working days in order, so "the
next working day after `d` plus `n` working days" is plain addition on those numbers. A relation
`r` says `r.fr` (the follower) starts after `r.to` (what it follows) finishes plus `r.lag` working
days; as an edge it goes from `r.to` to `r.fr`.

- `setAside_ends`: after the loop rule nothing kept closes a loop, so the pass has an order.
- `loop_loses_one`: every closed walk of relations has at least one relation set aside.
- `kept_sub`: the loop rule only sets relations aside, it never makes one.
- `pick_on_cycle`, `pick_highest`: what each step sets aside is a relation on a loop, the one with
  the highest id among them (the same choice on every device, as it depends on the relations only).
- `follower_after`: in any order that lists what an issue follows before it, the issue starts no
  earlier than each predecessor's start plus its duration plus the lag.
- `notBefore_kept`: every issue the pass reaches starts no earlier than its "not before".
- Both definitions end: `pass` is structural recursion on the order, and `setAside` runs with
  fuel equal to the number of relations, which `setAside_ends` shows is enough.

Not modelled: parents spanning their children, the calendar's numbering itself (working days and
holidays), negative lags, manual issues (they take their own dates and are not moved).
-/

namespace Projects.Schedule

open Classical

structure Rel where
  id : Nat
  /-- the follower -/
  fr : Nat
  /-- what it follows -/
  to : Nat
  lag : Nat
  deriving DecidableEq

/-- `Reach K a b`: kept relations lead from `a` to `b` (each step from a relation's `to` to its `fr`). -/
inductive Reach (K : List Rel) : Nat → Nat → Prop
  | refl (a : Nat) : Reach K a a
  | step {b : Nat} (r : Rel) : r ∈ K → Reach K r.fr b → Reach K r.to b

/-- The relation closes a loop among the kept ones. -/
def OnCycle (K : List Rel) (r : Rel) : Prop := r ∈ K ∧ Reach K r.fr r.to

/-- The relation with the highest id in a list. -/
def best : List Rel → Option Rel
  | [] => none
  | r :: rs => match best rs with
    | none => some r
    | some b => if b.id ≤ r.id then some r else some b

theorem best_mem : ∀ (l : List Rel) (b : Rel), best l = some b → b ∈ l
  | [], _, h => by simp [best] at h
  | r :: rs, b, h => by
    simp only [best] at h
    split at h
    · cases h; exact List.mem_cons_self
    · rename_i c hc
      split at h
      · cases h; exact List.mem_cons_self
      · cases h; exact List.mem_cons_of_mem _ (best_mem rs _ hc)

theorem best_none : ∀ (l : List Rel), best l = none → l = []
  | [], _ => rfl
  | r :: rs, h => by
    simp only [best] at h
    split at h
    · cases h
    · split at h <;> cases h

theorem best_max : ∀ (l : List Rel) (b : Rel), best l = some b → ∀ r ∈ l, r.id ≤ b.id
  | [], _, h => by simp [best] at h
  | r :: rs, b, h => by
    intro x hx
    simp only [best] at h
    split at h
    · rename_i hn
      cases h
      rcases List.mem_cons.1 hx with rfl | hx
      · exact Nat.le_refl _
      · rw [best_none rs hn] at hx; cases hx
    · rename_i c hc
      have ih := best_max rs c hc
      split at h
      · rename_i hle
        cases h
        rcases List.mem_cons.1 hx with rfl | hx
        · exact Nat.le_refl _
        · exact Nat.le_trans (ih x hx) hle
      · rename_i hle
        cases h
        rcases List.mem_cons.1 hx with rfl | hx
        · exact Nat.le_of_lt (Nat.lt_of_not_le hle)
        · exact ih x hx

/-- The kept relations that close a loop. -/
noncomputable def cyc (K : List Rel) : List Rel := K.filter (fun r => decide (OnCycle K r))

/-- One step of the loop rule: the on-loop relation with the highest id is set aside. -/
noncomputable def step (K : List Rel) : List Rel :=
  match best (cyc K) with
  | none => K
  | some b => K.erase b

noncomputable def iter : Nat → List Rel → List Rel
  | 0, K => K
  | n + 1, K => iter n (step K)

/-- The loop rule: as many steps as there are relations. -/
noncomputable def setAside (rels : List Rel) : List Rel := iter rels.length rels

theorem pick_on_cycle (K : List Rel) (b : Rel) (h : best (cyc K) = some b) : b ∈ K ∧ OnCycle K b := by
  have hm := best_mem _ _ h
  simp only [cyc, List.mem_filter, decide_eq_true_eq] at hm
  exact ⟨hm.1, hm.2⟩

theorem pick_highest (K : List Rel) (b : Rel) (h : best (cyc K) = some b) (r : Rel) (hr : OnCycle K r) :
    r.id ≤ b.id :=
  best_max _ _ h r (by simp only [cyc, List.mem_filter, decide_eq_true_eq]; exact ⟨hr.1, hr⟩)

/-- Nothing kept closes a loop. -/
def NoLoop (K : List Rel) : Prop := ∀ r ∈ K, ¬ OnCycle K r

theorem noLoop_of_none (K : List Rel) (h : best (cyc K) = none) : NoLoop K := by
  intro r hr hc
  have he := best_none _ h
  have hm : r ∈ cyc K := by simp only [cyc, List.mem_filter, decide_eq_true_eq]; exact ⟨hr, hc⟩
  rw [he] at hm
  cases hm

theorem iter_fix (K : List Rel) (h : step K = K) : ∀ n, iter n K = K
  | 0 => rfl
  | n + 1 => by simp only [iter, h]; exact iter_fix K h n

theorem iter_noLoop : ∀ (n : Nat) (K : List Rel), K.length ≤ n → NoLoop (iter n K)
  | 0, K, h => by
    have : K = [] := List.eq_nil_of_length_eq_zero (Nat.le_zero.1 h)
    subst this
    intro r hr; cases hr
  | n + 1, K, h => by
    simp only [iter]
    cases hb : best (cyc K) with
    | none =>
      have hs : step K = K := by simp only [step, hb]
      rw [hs, iter_fix K hs]
      exact noLoop_of_none K hb
    | some b =>
      have hs : step K = K.erase b := by simp only [step, hb]
      rw [hs]
      apply iter_noLoop n
      rw [List.length_erase_of_mem (pick_on_cycle K b hb).1]
      omega

theorem setAside_ends (rels : List Rel) : NoLoop (setAside rels) :=
  iter_noLoop _ _ (Nat.le_refl _)

theorem step_sub (K : List Rel) : step K ⊆ K := by
  unfold step
  split
  · exact List.Subset.refl _
  · exact List.erase_subset

theorem iter_sub : ∀ (n : Nat) (K : List Rel), iter n K ⊆ K
  | 0, _ => List.Subset.refl _
  | n + 1, K => List.Subset.trans (iter_sub n (step K)) (step_sub K)

theorem kept_sub (rels : List Rel) : setAside rels ⊆ rels := iter_sub _ _

/-- `Path ws a b`: the relations `ws`, in order, lead from `a` to `b`. -/
inductive Path : List Rel → Nat → Nat → Prop
  | nil (a : Nat) : Path [] a a
  | cons {b : Nat} (r : Rel) (ws : List Rel) : Path ws r.fr b → Path (r :: ws) r.to b

theorem path_reach (K : List Rel) : ∀ {ws : List Rel} {a b : Nat}, Path ws a b → (∀ w ∈ ws, w ∈ K) → Reach K a b
  | _, _, _, .nil a, _ => .refl a
  | _, _, _, .cons r _ h, hk =>
    .step r (hk r List.mem_cons_self) (path_reach K h (fun w hw => hk w (List.mem_cons_of_mem _ hw)))

/-- A closed walk `r :: ws` (it returns to where `r` starts) of relations from the list has a
relation the loop rule set aside. -/
theorem loop_loses_one (rels : List Rel) (r : Rel) (ws : List Rel) (closed : Path ws r.fr r.to) :
    ∃ w ∈ r :: ws, w ∉ setAside rels :=
  Classical.byContradiction fun h => by
    have all : ∀ w ∈ r :: ws, w ∈ setAside rels := fun w hw =>
      Classical.byContradiction fun hn => h ⟨w, hw, hn⟩
    have hr := all r List.mem_cons_self
    exact setAside_ends rels r hr
      ⟨hr, path_reach _ closed (fun w hw => all w (List.mem_cons_of_mem _ hw))⟩

/-! The pass, over an order of the issues that lists what each follows before it (a topological
order of the kept relations, which `setAside_ends` makes exist). -/

section Pass

variable (K : List Rel) (dur nb : Nat → Nat)

/-- The earliest start of `x`: its "not before", and each kept relation it follows. -/
def bound (s : Nat → Nat) (x : Nat) : List Rel → Nat
  | [] => nb x
  | r :: rs => if r.fr = x then max (s r.to + dur r.to + r.lag) (bound s x rs) else bound s x rs

theorem bound_nb (s : Nat → Nat) (x : Nat) : ∀ l : List Rel, nb x ≤ bound dur nb s x l
  | [] => Nat.le_refl _
  | r :: rs => by
    simp only [bound]
    split
    · exact Nat.le_trans (bound_nb s x rs) (Nat.le_max_right _ _)
    · exact bound_nb s x rs

theorem bound_rel (s : Nat → Nat) : ∀ (l : List Rel) (r : Rel), r ∈ l →
    s r.to + dur r.to + r.lag ≤ bound dur nb s r.fr l
  | [], _, h => by cases h
  | q :: qs, r, h => by
    simp only [bound]
    rcases List.mem_cons.1 h with rfl | h
    · simp only [ite_true]; exact Nat.le_max_left _ _
    · split
      · exact Nat.le_trans (bound_rel s qs r h) (Nat.le_max_right _ _)
      · exact bound_rel s qs r h

def upd (s : Nat → Nat) (x v : Nat) : Nat → Nat := fun y => if y = x then v else s y

/-- Each issue of the order in turn takes its earliest start. -/
def pass : List Nat → (Nat → Nat) → (Nat → Nat)
  | [], s => s
  | x :: xs, s => pass xs (upd s x (bound dur nb s x K))

theorem pass_other : ∀ (order : List Nat) (s : Nat → Nat) (y : Nat), y ∉ order → pass K dur nb order s y = s y
  | [], _, _, _ => rfl
  | x :: xs, s, y, h => by
    simp only [pass]
    rw [pass_other xs _ y (fun hy => h (List.mem_cons_of_mem _ hy))]
    have : y ≠ x := fun e => h (e ▸ List.mem_cons_self)
    simp [upd, this]

theorem pass_append : ∀ (l₁ l₂ : List Nat) (s : Nat → Nat),
    pass K dur nb (l₁ ++ l₂) s = pass K dur nb l₂ (pass K dur nb l₁ s)
  | [], _, _ => rfl
  | _ :: xs, l₂, _ => pass_append xs l₂ _

/-- The value the pass gives `x` when `x` is listed once: its bound at the moment it is reached. -/
theorem pass_at (pre post : List Nat) (x : Nat) (s : Nat → Nat) (hx : x ∉ post) :
    pass K dur nb (pre ++ x :: post) s x = bound dur nb (pass K dur nb pre s) x K := by
  rw [pass_append]
  simp only [pass]
  rw [pass_other K dur nb post _ x hx]
  simp [upd]

theorem follower_after (pre post : List Nat) (s : Nat → Nat) (r : Rel) (hr : r ∈ K)
    (nd : (pre ++ r.fr :: post).Nodup) (hto : r.to ∈ pre) :
    pass K dur nb (pre ++ r.fr :: post) s r.to + dur r.to + r.lag ≤ pass K dur nb (pre ++ r.fr :: post) s r.fr := by
  rw [List.nodup_append] at nd
  obtain ⟨_, ndr, disj⟩ := nd
  rw [List.nodup_cons] at ndr
  have hfr : r.fr ∉ post := ndr.1
  have hne : r.to ≠ r.fr := disj r.to hto r.fr List.mem_cons_self
  have hpost : r.to ∉ post := fun h => disj r.to hto r.to (List.mem_cons_of_mem _ h) rfl
  rw [pass_at K dur nb pre post r.fr s hfr]
  have hto' : pass K dur nb (pre ++ r.fr :: post) s r.to = pass K dur nb pre s r.to := by
    rw [pass_append]
    simp only [pass]
    rw [pass_other K dur nb post _ r.to hpost]
    simp [upd, hne]
  rw [hto']
  exact bound_rel dur nb _ K r hr

theorem notBefore_kept (order : List Nat) (s : Nat → Nat) (x : Nat) (hx : x ∈ order) (nd : order.Nodup) :
    nb x ≤ pass K dur nb order s x := by
  obtain ⟨pre, post, rfl⟩ := List.append_of_mem hx
  rw [List.nodup_append] at nd
  have hpost : x ∉ post := (List.nodup_cons.1 nd.2.1).1
  rw [pass_at K dur nb pre post x s hpost]
  exact bound_nb dur nb _ x K

end Pass

end Projects.Schedule
