{ pkgs, lib, runTests ? false, testing ? false, quick ? false }:
let
  rust = import ../rust.nix { inherit pkgs lib; };
  members = (rust.workspace { }).workspaceMembers;
in if runTests then pkgs.linkFarm "commonty-ci-tests" (map
  (name: { inherit name; path = (rust.tested members.${name}).test; })
  [ "commonty-ci-core" "commonty-ci-client" "commonty-ci-workflow" "commonty-ci-executor" "commonty-vmm" ])
else if testing then members.commonty-ci-testing.build
# made quickly, for a check of what stands around it (core/rust.nix)
else if quick then members.commonty-ci-executor.quick // { meta.mainProgram = "commonty-ci-executor"; }
else members.commonty-ci-executor.build // { meta.mainProgram = "commonty-ci-executor"; }
