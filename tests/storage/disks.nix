# Two boxes in one home, one with three data disks besides its first: each disk
# a place of its own (core/storage/core/src/disks.rs)
{ inputs, self }:
import ./storage.nix {
  inherit inputs self;
  only = [
    "a1"
    "a2"
  ];
  disks.a1 = 3;
}
