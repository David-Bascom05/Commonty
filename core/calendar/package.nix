# Calendar (docs/design/calendar.md): its tests, or the library
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  member = (rust.workspace { }).workspaceMembers.commonty-calendar;
in
if runTests then (rust.tested member).test else member.build
