{
  lib,
  pkgs,
  # the check runs every test of the crate; the package alone skips them
  runTests ? false,
  # the runner inside a game server's VM, instead of the rules
  runner ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  members =
    lib.getAttrs [ "commonty-games-core" "commonty-games-box" "commonty-games-mods" "commonty-games-runner" ]
      (rust.workspace { }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-games-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = (rust.tested m).test;
    }) members
  )
else if runner then
  members.commonty-games-runner.build
else
  members.commonty-games-core.build
