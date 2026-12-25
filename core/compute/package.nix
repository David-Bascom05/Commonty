# The compute crates (docs/design/compute.md): the box's binary, or their tests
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
