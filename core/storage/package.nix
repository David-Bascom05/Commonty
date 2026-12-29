{
  lib,
  pkgs,
  # the check runs every test of every crate; the package alone skips them
  runTests ? false,
  # the speed checks alone (store/tests/speed.rs), one at a time
  speedTests ? false,
  # the programs made quickly, for a check of what they say (core/rust.nix)
  quick ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  members =
    lib.getAttrs [ "commonty-storage-core" "commonty-storage" "commonty-storage-convert" "commonty-storage-ffmpeg" "commonty-storage-media" "commonty-storage-net" ]
      (rust.workspace { }).workspaceMembers;
  net = members.commonty-storage-net;
in
if speedTests then
  (members.commonty-storage.build.override {
    runTests = true;
    testPreRun = "set -o pipefail";
    testCrateFlags = [
      "--ignored"
      "--test-threads=1"
      "--nocapture"
      "speed_"
    ];
  }).test
else if runTests then
  pkgs.linkFarm "commonty-storage-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      # the power cut tests run the store under strace (store/tests/powercut.rs)
      path = ((rust.tested m).override { testInputs = [ pkgs.strace ]; }).test;
    }) members
  )
else if quick then
  net.quick
else
  net.build
  // {
    meta = (net.build.meta or { }) // {
      mainProgram = "commonty-storage";
    };
  }
