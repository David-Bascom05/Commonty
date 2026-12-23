# Pages (docs/design/pages.md): its rules and its merge engine, with their tests
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  src = root: files: lib.fileset.toSource { inherit root; fileset = lib.fileset.unions files; };
  members =
    lib.getAttrs [ "commonty-pages-core" "commonty-pages-engine" ]
      (rust.workspace {
        commonty-pages-core = src ./core [
          ./core/Cargo.toml
          ./core/src
          ./core/tests
        ];
        commonty-pages-engine = src ./engine [
          ./engine/Cargo.toml
          ./engine/src
          ./engine/tests
        ];
        commonty-accounts-core = src ../accounts/core [
          ../accounts/core/Cargo.toml
          ../accounts/core/src
        ];
      }).workspaceMembers;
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
