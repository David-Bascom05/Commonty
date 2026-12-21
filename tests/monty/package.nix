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
  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./src
      ./tests
      ./eval
      ./fixtures
      ./bench
    ];
  };
  members =
    (rust.workspace {
      commonty-monty-score = src;
      commonty-monty-bench = lib.fileset.toSource {
        root = ./bench;
        fileset = lib.fileset.unions [
          ./bench/Cargo.toml
          ./bench/src
        ];
      };
    }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-monty-eval-tests" [
    {
      name = "score";
      path = (rust.tested members.commonty-monty-score).test;
    }
    {
      name = "bench";
      path = (rust.tested members.commonty-monty-bench).test;
    }
  ]
else
  members.commonty-monty-score.build
