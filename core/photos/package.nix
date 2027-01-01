{
  lib,
  pkgs,
  # the check runs every test of the crate; the package alone skips them
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  models = import ../ai/models.nix { inherit (pkgs) fetchurl; };
  members =
    lib.getAttrs [
      "commonty-photos-core"
      "commonty-photos-monty"
      "commonty-photos-codecs"
      "commonty-photos-render"
      "commonty-photos-look"
      "commonty-photos-select"
      "commonty-photos-remove"
      "commonty-photos-store"
      "commonty-photos-import"
    ]
      (rust.workspace { }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-photos-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = (rust.tested m).test.overrideAttrs (_: {
        COMMONTY_TEST_SAM_MODEL = models.sam;
        COMMONTY_TEST_OWL_MODEL = models.owl;
        COMMONTY_TEST_OWL_PIECES = models.owlPieces;
      });
    }) members
  )
else
  members.commonty-photos-core.build
