# Monty's decision-model evaluation (docs/design/monty.md, Evaluation): the
# set's checks, the scorer, the CI gate and the benchmark tool's tests. The
# crate's own folder holds the cases and fixtures it reads, so its source is
# the whole folder.
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../../core/rust.nix { inherit pkgs lib; };
  members =
    (rust.workspace { }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-monty-eval-tests" [
    {
      name = "score";
      path = (rust.tested members.commonty-decision-eval).test;
    }
    {
      name = "bench";
      path = (rust.tested members.commonty-decision-bench).test;
    }
  ]
else
  members.commonty-decision-eval.build
