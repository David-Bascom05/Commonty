# Monty's docs knowledge (docs/design/monty.md, Docs knowledge): its tests, or the library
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
      commonty-monty-docs = src ./. [
        ./Cargo.toml
        ./src
        ./tests
      ];
    }).workspaceMembers.commonty-monty-docs;
in
if runTests then (rust.tested member).test else member.build
