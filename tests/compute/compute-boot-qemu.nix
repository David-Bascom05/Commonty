# The real computer's test on QEMU, which a box keeps running beside Cloud
# Hypervisor (docs/design/compute.md, VM engines)
{ inputs, self }:
import ./compute-boot.nix {
  inherit inputs self;
  engine = "qemu";
}
