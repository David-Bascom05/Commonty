import Lean

namespace DependencyClosure

abbrev Graph := List (String × List String)

def nodes (graph : Graph) : List String := graph.map Prod.fst

def dependencies (graph : Graph) (node : String) : List String :=
  ((graph.find? (fun entry => entry.1 == node)).map Prod.snd).getD []

-- The executable guard checks every recorded edge, not a hand-selected list
-- of paths changed by a commit. The caller obtains edges from the immutable
-- Nix store; completeness of that interface is part of the runner boundary.
def closed (graph : Graph) : Bool :=
  (nodes graph).all fun node =>
    (dependencies graph node).all fun dependency => (nodes graph).contains dependency

def rootsPresent (graph : Graph) (roots : List String) : Bool :=
  roots.all fun root => (nodes graph).contains root

def accepts (graph : Graph) (roots : List String) : Bool :=
  closed graph && rootsPresent graph roots

inductive Reachable (graph : Graph) : String → String → Prop where
  | root (node : String) : Reachable graph node node
  | dependency {start node dependency : String} :
      Reachable graph start node → dependency ∈ dependencies graph node →
      Reachable graph start dependency

theorem closed_has_dependencies (graph : Graph) (h : closed graph = true)
    (node : String) (hn : node ∈ nodes graph)
    (dependency : String) (hd : dependency ∈ dependencies graph node) :
    dependency ∈ nodes graph := by
  simp only [closed, List.all_eq_true] at h
  have included := h node hn
  simpa using included dependency hd

theorem no_reachable_dependency_omitted (graph : Graph) (roots : List String)
    (accepted : accepts graph roots = true) (root : String) (rootMember : root ∈ roots)
    (dependency : String) (reachable : Reachable graph root dependency) :
    dependency ∈ nodes graph := by
  have hc : closed graph = true := (Bool.and_eq_true_iff.mp accepted).1
  have hr : rootsPresent graph roots = true := (Bool.and_eq_true_iff.mp accepted).2
  have rootPresent : root ∈ nodes graph := by
    simp only [rootsPresent, List.all_eq_true] at hr
    simpa using hr root rootMember
  induction reachable with
  | root => exact rootPresent
  | dependency previous edge ih => exact closed_has_dependencies graph hc _ ih _ edge

-- A check may only read nodes in the verified closure. Equal keyed content
-- for that closure gives equal bytes for every possible dependency, including
-- ones the check did not read in its previous execution. This is stronger
-- than recording only the files observed in one successful trace.
theorem unchanged_closure_preserves_dependency_bytes
    (graph : Graph) (roots : List String) (accepted : accepts graph roots = true)
    (before after : String → ByteArray)
    (unchanged : ∀ node ∈ nodes graph, before node = after node)
    (root dependency : String) (rootMember : root ∈ roots)
    (reachable : Reachable graph root dependency) :
    before dependency = after dependency := by
  exact unchanged dependency
    (no_reachable_dependency_omitted graph roots accepted root rootMember dependency reachable)

end DependencyClosure
