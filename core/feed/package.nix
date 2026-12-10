# The live change feed (docs/design/feed.md): its tests, or the library
{
  pkgs,
  lib,
  runTests ? false,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  src = root: files: lib.fileset.toSource { inherit root; fileset = lib.fileset.unions files; };
  member =
    (rust.workspace {
      commonty-feed = src ./. [
        ./Cargo.toml
        ./src
        ./tests
      ];
      commonty-transport = src ../transport [
        ../transport/Cargo.toml
        ../transport/src
      ];
    }).workspaceMembers.commonty-feed;
in
if runTests then (rust.tested member).test else member.build
