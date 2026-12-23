# Monty's one registry: every app's manifest together (docs/design/monty.md): its tests, or the library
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
      commonty-monty-all = src ./. [
        ./Cargo.toml
        ./src
        ./tests
      ];
    }).workspaceMembers.commonty-monty-all;
in
if runTests then (rust.tested member).test else member.build
