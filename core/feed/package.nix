# The live change feed (docs/design/feed.md): its tests, or the library
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  member =
    (rust.workspace { }).workspaceMembers.commonty-feed;
in
if runTests then (rust.tested member).test else member.build
