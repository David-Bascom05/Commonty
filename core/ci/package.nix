{ pkgs, lib, runTests ? false, testing ? false }:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  members = (rust.workspace { }).workspaceMembers;
in if runTests then pkgs.linkFarm "commonty-ci-tests" (map
  (name: { inherit name; path = (rust.tested members.${name}).test; })
  [ "commonty-ci-core" "commonty-ci-client" "commonty-ci-workflow" "commonty-ci-executor" "commonty-vmm" ])
else if testing then members.commonty-ci-testing.build
else members.commonty-ci-executor.build // { meta.mainProgram = "commonty-ci-executor"; }
