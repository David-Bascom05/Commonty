# A box with several data disks, each a pool of its own: one pulled out, the
# box keeps running, and it boots with a blank disk in its place (os/base/disks)
dataDisks:
{ inputs, self }:
{ pkgs, ... }:
let
  installed = import ../lib/installed.nix { inherit inputs self pkgs dataDisks; };
in
{
  inherit (installed) nodes;
  passthru.scriptEnv = installed.scriptEnv // {
    qemuImg = "${pkgs.qemu_kvm}/bin/qemu-img";
  };
}
