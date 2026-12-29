{
  lib,
  pkgs,
  # the check runs every test of the crate; the package alone skips them
  runTests ? false,
  # the program of the VM test (tests/backup), never in a package for members
  testing ? false,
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
  members = rust.workspace {
    commonty-backup = crate ./. [ ./tests ];
    commonty-storage-core = crate ../storage/core [ ];
    commonty-storage = crate ../storage/store [ ];
  };
  backup = members.workspaceMembers.commonty-backup;
in
if testing then
  (rust.workspace { }).workspaceMembers.commonty-backup-testing.build
else if runTests then
  # the used-block maps are checked against each filesystem's own tools on
  # image files (tests/filesystems.rs); here a missing tool fails the test
  ((rust.tested backup).override {
    testInputs = with pkgs; [
      dosfstools
      e2fsprogs
      ntfs3g
      xfsprogs
      btrfs-progs
      cryptsetup
      util-linux
    ];
    testPreRun = "set -o pipefail; export COMMONTY_BACKUP_TOOLS=require";
  }).test
else
  backup.build
