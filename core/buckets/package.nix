{
  lib,
  pkgs,
  # the check runs every test; the package alone skips them
  runTests ? false,
  # the box's program that serves public buckets (os/services/buckets)
  forBox ? false,
  # the command-line client, commonty-s3
  forCli ? false,
  # the box's program that keeps a bucket of its own (os/services/build-cache)
  forCache ? false,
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
    (rust.workspace {
      commonty-accounts-core = crate ../accounts/core [ ];
      commonty-accounts-limited = crate ../accounts/limited [ ];
      commonty-buckets = crate ./. [ ./tests ];
      commonty-buckets-files = crate ./files [ ./files/tests ];
    }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-buckets-tests" [
    {
      name = "commonty-buckets";
      # the real programs the client tests drive (tests/clients.rs)
      path =
        ((rust.tested members.commonty-buckets).override {
          testInputs = [
            pkgs.awscli2
            pkgs.rclone
            pkgs.restic
            pkgs.nix
          ];
          testCrateFlags = [ "--include-ignored" ];
        }).test;
    }
    {
      name = "commonty-buckets-files";
      path = (rust.tested members.commonty-buckets-files).test;
    }
  ]
else if forBox then
  members.commonty-buckets-files.build.overrideAttrs { meta.mainProgram = "commonty-bucket-box"; }
else if forCache then
  members.commonty-buckets.build.overrideAttrs { meta.mainProgram = "commonty-s3-box"; }
else if forCli then
  members.commonty-buckets.build.overrideAttrs { meta.mainProgram = "commonty-s3"; }
else
  members.commonty-buckets.build
