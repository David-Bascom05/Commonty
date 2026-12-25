# Monty's docs knowledge (docs/design/monty.md, Docs knowledge): its tests, or the library
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../../rust.nix { inherit pkgs lib; };
  member =
    (rust.workspace { }).workspaceMembers.commonty-monty-docs;
in
if runTests then (rust.tested member).test else member.build
