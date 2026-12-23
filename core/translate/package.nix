{
  lib,
  pkgs,
  # the check runs every test of the crate; the package alone skips them
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  member =
    (rust.workspace {
      commonty-translate = lib.fileset.toSource {
        root = ./.;
        fileset = lib.fileset.unions [
          ./Cargo.toml
          ./src
          ./pack
          ./tests
        ];
      };
    }).workspaceMembers.commonty-translate;
in
if runTests then (rust.tested member).test else member.build
