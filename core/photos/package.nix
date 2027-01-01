{
  lib,
  pkgs,
  # the check runs every test of the crate; the package alone skips them
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  models = import ../ai/models.nix { inherit (pkgs) fetchurl; };
  portrait = import ./models.nix { inherit (pkgs) fetchurl linkFarm; };
  tested =
    name: m:
    if name == "commonty-photos-portrait" then
      (rust.tested m).test.overrideAttrs { COMMONTY_TEST_PORTRAIT_MODELS = portrait; }
    else if name == "commonty-photos-look" then
      (rust.tested m).test.overrideAttrs {
        COMMONTY_TEST_SAM_MODEL = models.sam;
        COMMONTY_TEST_OWL_MODEL = models.owl;
        COMMONTY_TEST_OWL_PIECES = models.owlPieces;
      }
    else
      # HEIC on Linux is decoded by the person's own ffmpeg (types/src/system/linux.rs)
      ((rust.tested m).override { testInputs = [ pkgs.ffmpeg-headless ]; }).test;
  members =
    lib.getAttrs [
      "commonty-photos-core"
      "commonty-photos-monty"
      "commonty-photos-codecs"
      "commonty-photos-types"
      "commonty-photos-render"
      "commonty-photos-look"
      "commonty-photos-select"
      "commonty-photos-remove"
      "commonty-photos-pieces"
      "commonty-photos-collage"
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
