# The CI VM test with the job in the Ubuntu image (core/ci/images/ubuntu.nix):
# the step runs in Ubuntu 24.04 with GitHub's ubuntu-slim tools
{ inputs, self }:
import ./ci-vm.nix {
  inherit inputs self;
  imageConfig = ../../core/ci/images/ubuntu.nix;
  diskSize = 30720;
  jobCheck = ''
    grep -qx 'ID=ubuntu' /etc/os-release
    grep -qx 'VERSION_ID="24.04"' /etc/os-release
    command -v apt-get sudo docker git git-lfs jq yq zstd python3 pipx
    node --version | grep -q '^v24\.'
    npm --version
    gh --version
    pwsh -NoProfile -Command '$PSVersionTable.PSVersion.ToString()'
    aws --version
    az version
    gcloud --version
    azcopy --version
    bicep --version
    sudo -u runner sudo -n true
  '';
}
