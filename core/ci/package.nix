{ pkgs, lib, runTests ? false, testing ? false, publicTesting ? false }:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  crate = dir: lib.fileset.toSource {
    root = dir;
    fileset = lib.fileset.unions [ (dir + "/Cargo.toml") (dir + "/src")
      (lib.fileset.maybeMissing (dir + "/tests")) ];
  };
  members = (rust.workspace {
    commonty-ci-core = crate ./core;
    commonty-ci-client = crate ./client;
    commonty-ci-workflow = crate ./workflow;
    commonty-ci-executor = crate ./executor;
    commonty-vmm = crate ../vmm;
    commonty-ci-testing = crate ./testing;
    commonty-ci-public-testing = crate ./public-testing;
    commonty-control-core = crate ../control/core;
    commonty-control-worker = crate ../control/worker;
    commonty-accounts-core = crate ../accounts/core;
    commonty-accounts-order = crate ../accounts/order;
    commonty-accounts-wire = crate ../accounts/wire;
    commonty-accounts-worker = crate ../accounts/worker;
    commonty-accounts-local = crate ../accounts/local;
    commonty-storage-pieces = crate ../storage/pieces;
  }).workspaceMembers;
in if runTests then pkgs.linkFarm "commonty-ci-tests" (map
  (name: { inherit name; path = (rust.tested members.${name}).test; })
  [ "commonty-ci-core" "commonty-ci-client" "commonty-ci-workflow" "commonty-ci-executor" "commonty-vmm" ])
else if testing then members.commonty-ci-testing.build
else if publicTesting then members.commonty-ci-public-testing.build
else members.commonty-ci-executor.build // { meta.mainProgram = "commonty-ci-executor"; }
