# The compute crates' tests (docs/design/compute.md)
{
  pkgs,
  lib,
}:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  crate =
    dir:
    lib.fileset.toSource {
      root = dir;
      fileset = lib.fileset.unions [
        (dir + "/Cargo.toml")
        (dir + "/src")
        (lib.fileset.maybeMissing (dir + "/tests"))
      ];
    };
  members =
    (rust.workspace {
      commonty-compute-core = crate ./core;
      commonty-accounts-core = crate ../accounts/core;
    }).workspaceMembers;
in
pkgs.linkFarm "commonty-compute-tests" [
  {
    name = "commonty-compute-core";
    path = (rust.tested members.commonty-compute-core).test;
  }
]
