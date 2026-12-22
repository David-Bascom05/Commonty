# The Monty registration crate (docs/design/monty.md): its tests, or the library
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../../rust.nix { inherit pkgs lib; };
  member =
    (rust.workspace {
      commonty-monty-api = lib.fileset.toSource {
        root = ./.;
        fileset = lib.fileset.unions [
          ./Cargo.toml
          ./src
          ./tests
        ];
      };
    }).workspaceMembers.commonty-monty-api;
in
if runTests then (rust.tested member).test else member.build
