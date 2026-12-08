import Mathlib

/-!
Repository names (`commonty-git-core` `name.rs`, `commonty-git` `repo.rs`; docs/design/git.md,
Decided). A name is shown as its owner typed it (`MyApp`); everything of a repository is kept and
found under the name's key, the name lowercased, so names that differ by case alone are one
repository's. `k` is that key: any function, the facts below hold for every one.

An owner's repositories are the names they hold. Creating a repository is refused when a held
name has the new one's key; renaming is refused when another repository holds the new name's key,
and a rename to the same key (a new case) keeps the repository where it is.

* `unique`: after any run of creates, renames and deletes from none, no two of an owner's
  repositories have one key: no two fold to the same name.
* `find_any_case`: a name in any case (any name with the same key) finds exactly the repository
  held under that key.
* `create_refused`: creating `myapp` beside `MyApp` is refused.
-/

namespace Git.Names

variable {N K : Type*} [DecidableEq K] (k : N → K)

/-- A new repository, refused when a held one has its key. -/
def create (rs : List N) (n : N) : Option (List N) :=
  if k n ∈ rs.map k then none else some (n :: rs)

/-- The repository held under `o`'s key, renamed `n`: refused if none is held there, or another
repository holds `n`'s key. A new case for the same key is allowed. -/
def rename (rs : List N) (o n : N) : Option (List N) :=
  if k o ∉ rs.map k then none
  else if k n ≠ k o ∧ k n ∈ rs.map k then none
  else some (rs.map fun r => if k r = k o then n else r)

/-- The repository held under `o`'s key, deleted. -/
def delete (rs : List N) (o : N) : List N :=
  rs.filter fun r => k r ≠ k o

/-- The repository a name finds, in whatever case it is asked. -/
def find (rs : List N) (q : N) : Option N :=
  rs.find? fun r => k r = k q

inductive Op (N : Type*)
  | create (n : N)
  | rename (o n : N)
  | delete (o : N)

/-- One step: a refused change leaves the repositories as they were. -/
def step (rs : List N) : Op N → List N
  | .create n => (create k rs n).getD rs
  | .rename o n => (rename k rs o n).getD rs
  | .delete o => delete k rs o

/-- An owner's repositories after a run of changes, from none. -/
def run (ops : List (Op N)) : List N :=
  ops.foldl (step k) []

theorem create_refused {rs : List N} {n r : N} (hr : r ∈ rs) (hk : k r = k n) :
    create k rs n = none := by
  unfold create
  simp [List.mem_map.mpr ⟨r, hr, hk⟩]

theorem create_nodup {rs rs' : List N} {n : N} (h : (rs.map k).Nodup)
    (hc : create k rs n = some rs') : (rs'.map k).Nodup := by
  unfold create at hc
  split_ifs at hc with hn
  cases hc
  simpa [List.map_cons, List.nodup_cons] using And.intro hn h

theorem delete_nodup {rs : List N} {o : N} (h : (rs.map k).Nodup) :
    ((delete k rs o).map k).Nodup :=
  h.sublist ((List.filter_sublist).map k)

theorem rename_nodup {rs rs' : List N} {o n : N} (h : (rs.map k).Nodup)
    (hr : rename k rs o n = some rs') : (rs'.map k).Nodup := by
  unfold rename at hr
  split_ifs at hr with h1 h2
  cases hr
  -- the keys after: each key as it was, but `o`'s, which becomes `n`'s
  have hkeys : (rs.map fun r => if k r = k o then n else r).map k
      = (rs.map k).map fun x => if x = k o then k n else x := by
    simp only [List.map_map]
    apply List.map_congr_left
    intro r _
    by_cases hro : k r = k o <;> simp [hro]
  rw [hkeys]
  apply h.map_on
  intro x hx y hy hxy
  by_cases hxo : x = k o <;> by_cases hyo : y = k o
  · rw [hxo, hyo]
  · -- `o`'s key became `n`'s, and no other repository holds `n`'s key
    simp only [hxo, hyo, ite_true, ite_false] at hxy
    by_cases hno : k n = k o
    · exact absurd (hxy.symm.trans hno) hyo
    · exact absurd (hxy ▸ hy) (fun hm => h2 ⟨hno, hm⟩)
  · simp only [hxo, hyo, ite_true, ite_false] at hxy
    by_cases hno : k n = k o
    · exact absurd (hxy.trans hno) hxo
    · exact absurd (hxy ▸ hx) (fun hm => h2 ⟨hno, hm⟩)
  · simpa [hxo, hyo] using hxy

theorem step_nodup {rs : List N} (op : Op N) (h : (rs.map k).Nodup) :
    ((step k rs op).map k).Nodup := by
  cases op with
  | create n =>
    simp only [step]
    cases hc : create k rs n with
    | none => simpa using h
    | some rs' => simpa using create_nodup k h hc
  | rename o n =>
    simp only [step]
    cases hr : rename k rs o n with
    | none => simpa using h
    | some rs' => simpa using rename_nodup k h hr
  | delete o => exact delete_nodup k h

/-- No two of an owner's repositories fold to the same name, whatever was done. -/
theorem unique (ops : List (Op N)) : ((run k ops).map k).Nodup := by
  unfold run
  suffices ∀ rs : List N, (rs.map k).Nodup → ((ops.foldl (step k) rs).map k).Nodup from
    this [] List.nodup_nil
  induction ops with
  | nil => intro rs h; simpa using h
  | cons op ops ih => intro rs h; exact ih _ (step_nodup k op h)

/-- A name asked in any case finds the one repository held under its key. -/
theorem find_any_case {rs : List N} {n q : N} (h : (rs.map k).Nodup) (hn : n ∈ rs)
    (hq : k q = k n) : find k rs q = some n := by
  unfold find
  cases hf : rs.find? (fun r => decide (k r = k q)) with
  | none =>
    have := List.find?_eq_none.mp hf n hn
    simp [hq] at this
  | some r =>
    have hrm : r ∈ rs := List.mem_of_find?_eq_some hf
    have hrk : k r = k q := by simpa using List.find?_some hf
    rw [List.inj_on_of_nodup_map h hrm hn (hrk.trans hq)]

/-- After any run, every repository is found by its name in any case. -/
theorem run_find (ops : List (Op N)) {n q : N} (hn : n ∈ run k ops) (hq : k q = k n) :
    find k (run k ops) q = some n :=
  find_any_case k (unique k ops) hn hq

end Git.Names
