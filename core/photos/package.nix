{
  lib,
  pkgs,
  # the check runs every test of the crate; the package alone skips them
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  models = import ./models.nix { inherit (pkgs) fetchurl linkFarm; };
  tested =
    name: m:
    if name == "commonty-photos-portrait" then
      (rust.tested m).test.overrideAttrs { COMMONTY_TEST_PORTRAIT_MODELS = models; }
    else
      (rust.tested m).test;
  members =
    lib.getAttrs [
      "commonty-photos-core"
      "commonty-photos-monty"
      "commonty-photos-codecs"
      "commonty-photos-render"
      "commonty-photos-select"
      "commonty-photos-store"
      "commonty-photos-import"
      "commonty-photos-portrait"
      "commonty-photos-testing"
    ]
      (rust.workspace { }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-photos-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = tested name m;
    }) members
  )
else
  members.commonty-photos-core.build
