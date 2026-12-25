# What Projects publishes to Monty (docs/design/monty-w7.md): its tests, or the library
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../../rust.nix { inherit pkgs lib; };
  member =
    (rust.workspace { }).workspaceMembers.commonty-projects-monty;
in
if runTests then (rust.tested member).test else member.build
