# The Files folder's core (docs/design/files-drive.md): its tests, or the library
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  member = (rust.workspace { }).workspaceMembers.commonty-drive;
in
if runTests then (rust.tested member).test else member.build
