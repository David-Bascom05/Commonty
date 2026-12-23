# What an app publishes to Monty (docs/design/monty.md, W2): its tests, or the library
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
      commonty-monty-api = src ./. [
        ./Cargo.toml
        ./src
        ./tests
      ];
    }).workspaceMembers.commonty-monty-api;
in
if runTests then (rust.tested member).test else member.build
