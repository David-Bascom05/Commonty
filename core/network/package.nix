# The private network crate (docs/design/compute.md, Networking): its tests, the library, or
# the VM test's node program (`testing`, tests/network)
{
  pkgs,
  lib,
  runTests ? false,
  testing ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  member =
    (rust.workspace {
      commonty-network = lib.fileset.toSource {
        root = ./.;
        fileset = lib.fileset.unions [
          ./Cargo.toml
          ./src
          ./tests
        ];
      };
    }).workspaceMembers.commonty-network;
  nodes =
    (rust.workspace {
      commonty-network-testing = lib.fileset.toSource {
        root = ./testing;
        fileset = lib.fileset.unions [
          ./testing/Cargo.toml
          ./testing/src
          ./testing/tests
        ];
      };
      commonty-network = lib.fileset.toSource {
        root = ./.;
        fileset = lib.fileset.unions [
          ./Cargo.toml
          ./src
        ];
      };
    }).workspaceMembers.commonty-network-testing;
  nat = nodes.build;
in
if testing then
  nat
else if runTests then
  pkgs.linkFarm "commonty-network-tests" [
    {
      name = "commonty-network";
      path = (rust.tested member).test;
    }
    # what the VM test's node program agrees on with the controller
    {
      name = "commonty-network-testing";
      path = (rust.tested nodes).test;
    }
  ]
else
  member.build
