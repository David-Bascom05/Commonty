# Build provenance's checks (src/lib.rs): a real Sigstore bundle, and every way
# a changed one is refused
{
  pkgs,
  lib,
}:
let
  rust = import ../../rust.nix { inherit pkgs lib; };
  members =
    (rust.workspace { }).workspaceMembers;
in
(rust.tested members.commonty-provenance).test
