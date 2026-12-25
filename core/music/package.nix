{
  lib,
  pkgs,
  # the check runs every test of the crates; the package alone skips them
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  members =
    lib.getAttrs [ "commonty-music-core" "commonty-music-play" "commonty-music-store" "commonty-music-subsonic" "commonty-music-cast" ]
      (rust.workspace { }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-music-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = (rust.tested m).test;
    }) members
  )
else
  members.commonty-music-core.build
