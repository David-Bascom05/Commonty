# The live translator's engine (docs/design/translator.md): its tests, or the library
{
  pkgs,
  lib,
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
        ];
      };
    }).workspaceMembers.commonty-translate;
in
if runTests then (rust.tested member).test else member.build
