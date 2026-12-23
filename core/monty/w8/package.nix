# What Passwords, Music, Dictation and the AI app publish to Monty (docs/design/monty.md, W8): its tests, or the library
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
      commonty-monty-w8 = src ./. [
        ./Cargo.toml
        ./src
        ./tests
      ];
    }).workspaceMembers.commonty-monty-w8;
in
if runTests then (rust.tested member).test else member.build
