# What an app publishes to Monty (docs/design/monty.md, W2): its tests, or the library
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../../rust.nix { inherit pkgs lib; };
  member =
    (rust.workspace { }).workspaceMembers.commonty-monty-api;
in
if runTests then (rust.tested member).test else member.build
