# The compute crates (docs/design/compute.md): the box's binary, or their tests
{
  pkgs,
  lib,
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
        (lib.fileset.maybeMissing (dir + "/tests"))
      ];
    };
  members =
    (rust.workspace {
      commonty-compute-core = crate ./core;
      commonty-compute-box = crate ./box;
      commonty-compute-program = crate ./program;
      commonty-games-box = crate ../games/box;
      commonty-accounts-core = crate ../accounts/core;
      commonty-games-core = crate ../games/core;
    }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-compute-tests" (
    map
      (name: {
        inherit name;
        path = (rust.tested members.${name}).test;
      })
      [
        "commonty-compute-core"
        "commonty-compute-box"
        "commonty-compute-program"
      ]
  )
else
  members.commonty-compute-program.build // { meta.mainProgram = "commonty-compute-box"; }
