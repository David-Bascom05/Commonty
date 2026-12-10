{
  lib,
  pkgs,
  # the check runs every test of the crate; the package alone skips them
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
    lib.getAttrs [ "commonty-movies-core" "commonty-movies-store" "commonty-movies-convert" ]
      (rust.workspace {
        commonty-movies-core = crate ./core [ ./core/tests ];
        commonty-movies-store = crate ./store [ ./store/tests ];
        commonty-movies-convert = crate ./convert [ ./convert/tests ];
      }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-movies-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = (rust.tested m).test;
    }) members
  )
else
  members.commonty-movies-core.build
