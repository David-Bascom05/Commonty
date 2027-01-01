{
  lib,
  pkgs,
  # the check runs every test of the crate; the package alone skips them
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  members =
    lib.getAttrs [
      "commonty-photos-core"
      "commonty-photos-monty"
      "commonty-photos-codecs"
      "commonty-photos-types"
      "commonty-photos-render"
      "commonty-photos-select"
      "commonty-photos-store"
      "commonty-photos-import"
    ]
      (rust.workspace { }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-photos-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      # HEIC on Linux is decoded by the person's own ffmpeg (types/src/system/linux.rs)
      path = ((rust.tested m).override { testInputs = [ pkgs.ffmpeg-headless ]; }).test;
    }) members
  )
else
  members.commonty-photos-core.build
