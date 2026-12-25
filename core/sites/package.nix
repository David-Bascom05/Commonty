# The sites crate's tests (docs/design/sites.md); with `testing`, the server the
# VM test measures, never in a build for members
{
  pkgs,
  lib,
  testing ? false,
  # the box's program (os/services/sites)
  forBox ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  members = (rust.workspace { }).workspaceMembers;
in
if testing then
  members.commonty-sites-testing.build
else if forBox then
  members.commonty-sites-box.build.overrideAttrs { meta.mainProgram = "commonty-site-box"; }
else
  pkgs.linkFarm "commonty-sites-tests" (
    lib.genAttrs [ "commonty-sites" "commonty-sites-box" "commonty-site-names" ] (n: (rust.tested members.${n}).test)
  )
