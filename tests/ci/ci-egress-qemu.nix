# The CI egress test on QEMU (ci-egress.nix)
{ inputs, self }:
import ./ci-egress.nix {
  inherit inputs self;
  engine = "qemu";
}
