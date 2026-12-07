# The CI VM test with the job in the Commonty image (core/ci/images/commonty.nix)
{ inputs, self }:
import ./ci-vm.nix {
  inherit inputs self;
  imageConfig = ../../core/ci/images/commonty.nix;
  diskSize = 12288;
}
