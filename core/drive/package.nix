# The Files drive's core (docs/design/files-drive.md): its tests, or the library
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
      commonty-drive = src ./. [
        ./Cargo.toml
        ./src
        ./tests
      ];
      commonty-storage = src ../storage/store [
        ../storage/store/Cargo.toml
        ../storage/store/src
        ../storage/store/benches
      ];
      commonty-storage-core = src ../storage/core [
        ../storage/core/Cargo.toml
        ../storage/core/src
      ];
      commonty-photos-core = src ../photos/core [
        ../photos/core/Cargo.toml
        ../photos/core/src
      ];
      commonty-accounts-core = src ../accounts/core [
        ../accounts/core/Cargo.toml
        ../accounts/core/src
      ];
    }).workspaceMembers.commonty-drive;
in
if runTests then (rust.tested member).test else member.build
