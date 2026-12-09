import Std
set_option autoImplicit false
set_option relaxedAutoImplicit false
/-!
Every hosted workload in its own VM, and what a VM may reach
(docs/design/compute.md, Isolation and abuse). The box's VM runner starts a
VM only for a workload with none and refuses a VM that already holds one;
the egress verdict is `core/compute/core/src/egress.rs`'s, with the address
classes it computes from the IP.
-/
namespace Compute.Isolation

/-- Running VMs: which workload each holds. -/
abbrev Vms := List (Nat × Nat)   -- (vm, workload)

def holds (vms : Vms) (vm : Nat) : Bool := vms.any (fun p => p.1 = vm)
def placed (vms : Vms) (w : Nat) : Bool := vms.any (fun p => p.2 = w)

/-- Start workload `w` in VM `vm`: only a fresh VM, only a workload not
    already running. -/
def start (vms : Vms) (vm w : Nat) : Vms :=
  if holds vms vm || placed vms w then vms else (vm, w) :: vms

def stop (vms : Vms) (vm : Nat) : Vms := vms.filter (fun p => p.1 ≠ vm)

inductive Ev where
  | start (vm w : Nat)
  | stop (vm : Nat)

def step (vms : Vms) : Ev → Vms
  | .start vm w => start vms vm w
  | .stop vm => stop vms vm

/-- One workload per VM, one VM per workload. -/
def Isolated (vms : Vms) : Prop := (vms.map Prod.fst).Nodup ∧ (vms.map Prod.snd).Nodup

theorem holds_iff (vms : Vms) (vm : Nat) : holds vms vm = true ↔ vm ∈ vms.map Prod.fst := by
  simp [holds, List.mem_map]

theorem placed_iff (vms : Vms) (w : Nat) : placed vms w = true ↔ w ∈ vms.map Prod.snd := by
  simp [placed, List.mem_map]

theorem filter_map_nodup {f : Nat × Nat → Nat} (p : Nat × Nat → Bool) (l : Vms)
    (h : (l.map f).Nodup) : ((l.filter p).map f).Nodup := by
  induction l with
  | nil => simp
  | cons x xs ih =>
    simp only [List.map_cons, List.nodup_cons] at h
    by_cases hp : p x = true
    · simp only [List.filter_cons, hp, ite_true, List.map_cons, List.nodup_cons]
      refine ⟨?_, ih h.2⟩
      intro hm
      apply h.1
      simp only [List.mem_map, List.mem_filter] at hm ⊢
      obtain ⟨y, ⟨hy, _⟩, he⟩ := hm
      exact ⟨y, hy, he⟩
    · simp only [List.filter_cons, hp]
      exact ih h.2

theorem step_isolated (vms : Vms) (e : Ev) (h : Isolated vms) : Isolated (step vms e) := by
  cases e with
  | start vm w =>
    simp only [step, start]
    split
    · exact h
    · next hn =>
      simp only [Bool.or_eq_true, not_or, Bool.not_eq_true] at hn
      have h1 : vm ∉ vms.map Prod.fst := by
        intro hm; rw [← holds_iff] at hm; simp_all
      have h2 : w ∉ vms.map Prod.snd := by
        intro hm; rw [← placed_iff] at hm; simp_all
      exact ⟨List.nodup_cons.mpr ⟨h1, h.1⟩, List.nodup_cons.mpr ⟨h2, h.2⟩⟩
  | stop vm =>
    exact ⟨filter_map_nodup _ vms h.1, filter_map_nodup _ vms h.2⟩

/-- From no VMs, whatever starts and stops happen, no VM ever holds two
    workloads and no workload ever runs in two VMs on a box. -/
theorem always_isolated (evs : List Ev) : Isolated (evs.foldl step []) := by
  suffices ∀ s, Isolated s → Isolated (evs.foldl step s) from this [] ⟨List.nodup_nil, List.nodup_nil⟩
  induction evs with
  | nil => intro s h; exact h
  | cons e es ih => intro s h; exact ih _ (step_isolated s e h)

/-! ## Egress -/

inductive Dest where
  | home | box | fleet | otherPrivate | internet
  deriving DecidableEq

inductive Verdict where
  | allowed | notPublic | mail | mining
  deriving DecidableEq

def mailPorts : List Nat := [25]

def verdict (d : Dest) (port : Nat) (miningListed miningPort : Bool) : Verdict :=
  if d ≠ .internet then .notPublic
  else if port ∈ mailPorts then .mail
  else if miningListed || miningPort then .mining
  else .allowed

/-- A hosted VM reaches only the public internet: never its home's network,
    the box itself or the fleet, never port 25, never a listed mining pool. -/
theorem allowed_only_public (d : Dest) (port : Nat) (ml mp : Bool)
    (h : verdict d port ml mp = .allowed) :
    d = .internet ∧ port ∉ mailPorts ∧ ml = false ∧ mp = false := by
  unfold verdict at h
  by_cases hd : d = .internet <;> simp_all
  by_cases hp : port ∈ mailPorts <;> simp_all

end Compute.Isolation
