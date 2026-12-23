# The CI VM test's job on QEMU, which a box keeps running beside Cloud
# Hypervisor (docs/design/ci.md, VM engines)
{ inputs, self }:
import ./ci-vm.nix {
  inherit inputs self;
  engine = "qemu";
}
