# Friends (docs/design/people.md): its tests, or the library
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  member = (rust.workspace { }).workspaceMembers.commonty-people;
in
if runTests then (rust.tested member).test else member.build
