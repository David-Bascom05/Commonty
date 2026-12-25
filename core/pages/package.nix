# Pages (docs/design/pages.md): its rules and its merge engine, with their tests
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  members =
    lib.getAttrs [ "commonty-pages-core" "commonty-pages-engine" ]
      (rust.workspace { }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-pages-tests" (
    lib.mapAttrsToList (name: m: {
      inherit name;
      path = (rust.tested m).test;
    }) members
  )
else
  members.commonty-pages-engine.build
