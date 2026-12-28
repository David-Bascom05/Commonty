{
  lib,
  pkgs,
  # the check runs every test; the package alone skips them
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  members = (rust.workspace { }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-links-tests" [
    {
      name = "commonty-links";
      path = (rust.tested members.commonty-links).test;
    }
    {
      name = "commonty-links-boxes";
      path = (rust.tested members.commonty-links-boxes).test;
    }
  ]
else
  members.commonty-links-boxes.build.overrideAttrs { meta.mainProgram = "commonty-links-door"; }
