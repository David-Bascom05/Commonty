{
  pkgs,
  lib,
  runTests ? false,
  testing ? false,
  authority ? false,
  verifier ? false,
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
      commonty-ci-core = crate ./core;
      commonty-ci-client = crate ./client;
      commonty-ci-evidence = crate ./evidence;
      commonty-ci-workflow = crate ./workflow;
      commonty-ci-executor = crate ./executor;
      commonty-ci-testing = crate ./testing;
      commonty-control-core = crate ../control/core;
      commonty-control-worker = crate ../control/worker;
      commonty-accounts-core = crate ../accounts/core;
      commonty-accounts-worker = crate ../accounts/worker;
    }).workspaceMembers;
in
if runTests then
  pkgs.linkFarm "commonty-ci-tests" (
    map
      (name: {
        inherit name;
        path = (rust.tested members.${name}).test;
      })
      [
        "commonty-ci-evidence"
        "commonty-ci-core"
        "commonty-ci-client"
        "commonty-ci-workflow"
        "commonty-ci-executor"
      ]
  )
else if authority then
  members.commonty-ci-client.build
else if verifier then
  members.commonty-ci-evidence.build
else if testing then
  members.commonty-ci-testing.build
else
  members.commonty-ci-executor.build // { meta.mainProgram = "commonty-ci-executor"; }
