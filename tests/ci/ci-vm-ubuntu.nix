# The CI VM test with the job in the Ubuntu image (core/ci/images/ubuntu.nix):
# the step runs in Ubuntu 24.04 with GitHub's ubuntu-slim tools
{ inputs, self }:
import ./ci-vm.nix {
  inherit inputs self;
  imageConfig = ../../core/ci/images/ubuntu.nix;
  diskSize = 14336;
  # the job's memory is small (1.25 GiB): the tools are run in ci-ubuntu-root
  jobCheck = ''
    grep -qx 'ID=ubuntu' /etc/os-release
    grep -qx 'VERSION_ID="24.04"' /etc/os-release
    command -v apt-get sudo docker git git-lfs jq yq zstd python3 pipx pwsh aws az gcloud azcopy bicep
    node --version | grep -q '^v24\.'
    gh --version
    sudo -u runner sudo -n true
  '';
}
