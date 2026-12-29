# The system a site's server runs in (core/sites/guest.nix), with the disk the
# box writes for it. The box's connection is made from inside here, over the
# machine's own vsock: what starts such a VM on a box is another test's.
{ inputs, ... }:
{ pkgs, lib, ... }:
{
  nodes.site = {
    imports = [ ../../core/sites/guest.nix ];
    boot.kernelModules = [ "vsock_loopback" ];
    # as it is without the test's own network
    networking.enableIPv6 = false;
    # for the test's own shell: the guest has no such tools on its path
    environment.systemPackages = [
      pkgs.coreutils
      pkgs.python3Minimal
    ];
    virtualisation.qemu.drives = [
      {
        name = "archive";
        file = "$COMMONTY_SITE_DISK";
        driveExtraOpts.format = "raw";
        driveExtraOpts.readonly = "on";
        deviceExtraOpts.serial = "commonty-site";
      }
    ];
  };
}
