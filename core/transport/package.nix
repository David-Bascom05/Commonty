# The transport crate (docs/design/transport.md): its tests, or the library
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  member =
    (rust.workspace {
      commonty-transport = lib.fileset.toSource {
        root = ./.;
        fileset = lib.fileset.unions [
          ./Cargo.toml
          ./src
          ./tests
        ];
      };
    }).workspaceMembers.commonty-transport;
in
if runTests then (rust.tested member).test else member.build
