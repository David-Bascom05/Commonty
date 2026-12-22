# The transport crate (docs/design/transport.md): its tests, the library, or
# the VM test's node program (`testing`, tests/transport)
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
      commonty-transport = lib.fileset.toSource {
        root = ./.;
        fileset = lib.fileset.unions [
          ./Cargo.toml
          ./src
          ./tests
          # the box's QUIC firewall, which tests/preaccept_memory.rs reads
          ./firewall.nft
        ];
      };
    }).workspaceMembers.commonty-transport;
  nat =
    (rust.workspace {
      commonty-transport-testing = lib.fileset.toSource {
        root = ./testing;
        fileset = lib.fileset.unions [
          ./testing/Cargo.toml
          ./testing/src
        ];
      };
      commonty-transport = lib.fileset.toSource {
        root = ./.;
        fileset = lib.fileset.unions [
          ./Cargo.toml
          ./src
        ];
      };
    }).workspaceMembers.commonty-transport-testing.build;
in
if testing then
  nat
else if runTests then
  (rust.tested member).test
else
  member.build
