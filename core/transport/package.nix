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
    (rust.workspace { }).workspaceMembers.commonty-transport;
  nat =
    (rust.workspace { }).workspaceMembers.commonty-transport-testing.build;
in
if testing then
  nat
else if runTests then
  (rust.tested member).test
else
  member.build
