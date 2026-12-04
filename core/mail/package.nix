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
    lib.getAttrs [ "commonty-mail-core" "commonty-mail" "commonty-mail-box" ]
      (rust.workspace {
        commonty-mail-core = crate ./core [ ./core/tests ];
        commonty-mail = crate ./seal [
          ./seal/tests
          ./seal/examples
        ];
        commonty-mail-box = crate ./box [ ./box/tests ];
      }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-mail-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = (rust.tested m).test;
    }) members
  )
else
  members.commonty-mail-box.build
  // {
    meta = (members.commonty-mail-box.build.meta or { }) // {
      mainProgram = "commonty-mail-box";
    };
  }
