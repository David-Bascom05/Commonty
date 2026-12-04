{
  lib,
  pkgs,
  # the check runs every test of every crate; the package alone skips them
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
  members =
    lib.getAttrs [ "commonty-accounts-core" "commonty-accounts-worker" "commonty-accounts" ]
      (rust.workspace {
        commonty-accounts-core = crate ./core [ ./core/tests ];
        commonty-accounts-worker = crate ./worker [ ./worker/tests ];
        commonty-accounts = crate ./client [ ];
      }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-accounts-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = (rust.tested m).test;
    }) members
  )
else
  pkgs.symlinkJoin {
    name = "commonty-accounts-0.1.0";
    paths = lib.mapAttrsToList (_: m: m.build) members;
  }
