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
    lib.getAttrs [ "commonty-storage-core" "commonty-storage" "commonty-storage-net" ]
      (rust.workspace {
        commonty-storage-core = crate ./core [ ./core/tests ];
        commonty-storage = crate ./store [
          ./store/tests
          ./store/benches
        ];
        commonty-storage-net = crate ./net [ ./net/tests ];
      }).workspaceMembers;
  net = members.commonty-storage-net;
in
if runTests then
  pkgs.linkFarm "commonty-storage-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = (rust.tested m).test;
    }) members
  )
else
  net.build
  // {
    meta = (net.build.meta or { }) // {
      mainProgram = "commonty-storage";
    };
  }
