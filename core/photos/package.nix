{
  lib,
  pkgs,
  # the check runs every test of the crate; the package alone skips them
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  crate =
    dir:
    lib.fileset.toSource {
      root = dir;
      fileset = lib.fileset.unions [
        (dir + "/Cargo.toml")
        (dir + "/src")
      ];
    };
  members =
    lib.getAttrs [ "commonty-photos-core" ]
      (rust.workspace {
        commonty-photos-core = crate ./core;
      }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-photos-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = (rust.tested m).test;
    }) members
  )
else
  members.commonty-photos-core.build
