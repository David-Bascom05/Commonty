# ci-reach on QEMU
{ inputs, self }:
import ./ci-reach.nix {
  inherit inputs self;
  engine = "qemu";
}
