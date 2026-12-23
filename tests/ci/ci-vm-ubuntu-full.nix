# The CI VM test with the job in the full Ubuntu image
# (core/ci/images/ubuntu-full): Ubuntu boots as the job's own OS, its systemd
# starts the executor's guest side, and the step runs as `runner` with
# GitHub's tools at hand
{ inputs, self }:
{ pkgs, ... }@args:
import ./ci-vm.nix {
  inherit inputs self;
  # GitHub's stages as published where they are this recipe's
  # (core/ci/images/ubuntu-full, testImage)
  prebuilt = (pkgs.callPackage ../../core/ci/images/ubuntu-full { }).testImage;
  memoryMiB = 3072;
  # Ubuntu with docker and the rest boots slowly in a nested VM
  candidateTimeout = 1500;
  jobCheck = ''
    grep -qx 'ID=ubuntu' /etc/os-release
    grep -qx 'VERSION_ID="24.04"' /etc/os-release
    test "$(id -un)" = runner
    test "$HOME" = /home/runner
    sudo -n true
    test -d "$AGENT_TOOLSDIRECTORY/Python" && test -d "$AGENT_TOOLSDIRECTORY/node"
    for t in docker gcc clang java rustc cargo dotnet python3 node npm pwsh az aws gcloud kubectl helm; do
      command -v $t > /dev/null || { echo "missing: $t"; exit 1; }
    done
  '';
} args
