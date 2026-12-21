{
  lib,
  pkgs,
  # the check runs every test of the crate; the package alone skips them
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  members =
    lib.getAttrs [ "commonty-projects" ]
      (rust.workspace {
        commonty-projects = lib.fileset.toSource {
          root = ./.;
          fileset = lib.fileset.unions [
            ./Cargo.toml
            ./src
            ./tests
          ];
        };
      }).workspaceMembers;
in
if runTests then (rust.tested members.commonty-projects).test else members.commonty-projects.build
