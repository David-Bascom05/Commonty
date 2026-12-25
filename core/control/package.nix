{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  members =
    (rust.workspace { }).workspaceMembers;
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
