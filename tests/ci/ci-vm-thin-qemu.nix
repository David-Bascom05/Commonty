# The thin-overlay test's jobs on QEMU (docs/design/ci.md, VM engines)
{ inputs, self }:
import ./ci-vm-thin.nix {
  inherit inputs self;
  engine = "qemu";
}
