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
      commonty-control-core = crate ./core;
      commonty-control-worker = crate ./worker;
      commonty-control-agent = crate ./agent;
      # the simulator and what it runs beside them (docs/design/testing/control.md)
      commonty-control-sim = crate ./sim;
      commonty-sim = crate ../sim;
      commonty-compute-box = crate ../compute/box;
      commonty-compute-core = crate ../compute/core;
      commonty-accounts-core = crate ../accounts/core;
      commonty-games-core = crate ../games/core;
    }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-control-tests" (
    map
      (name: {
        inherit name;
        path = (rust.tested members.${name}).test;
      })
      [
        "commonty-control-core"
        "commonty-control-worker"
        "commonty-control-agent"
        "commonty-control-sim"
        "commonty-sim"
      ]
  )
else
  members.commonty-control-agent.build // { meta.mainProgram = "commonty-control-agent"; }
