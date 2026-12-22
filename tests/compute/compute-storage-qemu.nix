# Computers beside the real storage service, on QEMU (compute-storage.nix)
{ inputs, self }:
import ./compute-storage.nix {
  inherit inputs self;
  engine = "qemu";
}
