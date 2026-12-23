# Build provenance's checks (src/lib.rs): a real Sigstore bundle, and every way
# a changed one is refused
{
  pkgs,
  lib,
}:
let
  rust = import ../../rust.nix { inherit pkgs lib; };
  members =
    (rust.workspace {
      commonty-provenance = lib.fileset.toSource {
        root = ./.;
        fileset = lib.fileset.unions [
          ./Cargo.toml
          ./src
          ./tests
        ];
      };
    }).workspaceMembers;
in
(rust.tested members.commonty-provenance).test
