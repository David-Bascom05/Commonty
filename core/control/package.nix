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
      commonty-control-jobs = crate ./jobs;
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
        "commonty-control-jobs"
      ]
  )
else
  members.commonty-control-agent.build // { meta.mainProgram = "commonty-control-agent"; }
