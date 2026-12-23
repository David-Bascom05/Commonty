# What Projects publishes to Monty (docs/design/monty-w7.md): its tests, or the library
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../../rust.nix { inherit pkgs lib; };
  src = root: files: lib.fileset.toSource { inherit root; fileset = lib.fileset.unions files; };
  member =
    (rust.workspace {
      commonty-projects-monty = src ./. [
        ./Cargo.toml
        ./src
        ./tests
      ];
      commonty-monty-api = src ../../monty/api [
        ../../monty/api/Cargo.toml
        ../../monty/api/src
        ../../monty/api/tests
      ];
    }).workspaceMembers.commonty-projects-monty;
in
if runTests then (rust.tested member).test else member.build
