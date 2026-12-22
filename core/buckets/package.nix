{
  lib,
  pkgs,
  # the check runs every test; the package alone skips them
  runTests ? false,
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
  buckets =
    (rust.workspace {
      commonty-accounts-core = crate ../accounts/core [ ];
      commonty-accounts-limited = crate ../accounts/limited [ ];
      commonty-buckets = crate ./. [ ./tests ];
    }).workspaceMembers.commonty-buckets;
in
if runTests then
  # the real S3 programs the client tests drive (tests/clients.rs)
  (rust.tested buckets).override {
    testInputs = [
      pkgs.awscli2
      pkgs.rclone
      pkgs.restic
      pkgs.nix
    ];
    testCrateFlags = [ "--include-ignored" ];
  }
else
  buckets.build
