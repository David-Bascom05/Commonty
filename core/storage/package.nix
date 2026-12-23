{
  lib,
  pkgs,
  # the check runs every test of every crate; the package alone skips them
  runTests ? false,
  # the speed checks alone (store/tests/speed.rs), one at a time
  speedTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  crate =
    dir: extra:
    lib.fileset.toSource {
      root = dir;
      fileset = lib.fileset.unions (
        [
          (dir + "/Cargo.toml")
          (dir + "/src")
        ]
        ++ extra
      );
    };
  members =
    lib.getAttrs [ "commonty-storage-core" "commonty-storage" "commonty-storage-convert" "commonty-storage-ffmpeg" "commonty-storage-media" "commonty-storage-net" ]
      (rust.workspace {
        commonty-storage-core = crate ./core [ ./core/tests ];
        commonty-storage = crate ./store [
          ./store/tests
          ./store/benches
        ];
        commonty-storage-net = crate ./net [ ./net/tests ];
        commonty-transport = crate ../transport [ ];
        commonty-feed = crate ../feed [ ];
        commonty-storage-convert = crate ./convert [ ./convert/tests ];
        commonty-storage-ffmpeg = crate ./ffmpeg [ ./ffmpeg/tests ];
        commonty-storage-media = crate ./media [ ];
      }).workspaceMembers;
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
else
  net.build
  // {
    meta = (net.build.meta or { }) // {
      mainProgram = "commonty-storage";
    };
  }
