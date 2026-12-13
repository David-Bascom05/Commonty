import DependencyClosure
open Lean DependencyClosure

private def parseGraph (value : Json) : Except String (Graph × List String) := do
  let roots ← (← value.getObjVal? "roots").getArr?
  let roots ← roots.toList.mapM Json.getStr?
  let entries ← (← value.getObjVal? "nodes").getArr?
  let graph ← entries.toList.mapM fun entry => do
    let path ← (← entry.getObjVal? "path").getStr?
    let refs ← (← entry.getObjVal? "references").getArr?
    let refs ← refs.toList.mapM Json.getStr?
    pure (path, refs)
  if roots.isEmpty || graph.isEmpty then throw "empty closure"
  if (nodes graph).eraseDups.length != graph.length then throw "duplicate closure node"
  pure (graph, roots)

def main (args : List String) : IO UInt32 := do
  match args with
  | [path] =>
    let text ← IO.FS.readFile path
    match Json.parse text >>= parseGraph with
    | .error error => IO.eprintln error; pure 1
    | .ok (graph, roots) =>
      if accepts graph roots then
        IO.println "Complete transitive dependency closure verified."
        pure 0
      else
        IO.eprintln "Dependency closure omits a root or a dependency."
        pure 1
  | _ => IO.eprintln "usage: closure-guard closure.json"; pure 2
