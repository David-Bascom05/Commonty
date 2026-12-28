# Filesystems stopped for a still point go on whatever happens to the program
# that stopped them (core/backup/src/freeze.rs)
{ inputs, self }:
{ pkgs, lib, ... }:
{
  nodes.machine = {
    virtualisation = {
      memorySize = 2048;
      cores = 2;
      emptyDiskImages =
        map
          (serial: {
            size = 512;
            driveConfig.deviceExtraOpts = { inherit serial; };
          })
          [
            "one"
            "two"
          ];
    };
    services.lvm.enable = true;
    boot.kernelModules = [ "dm_crypt" ];
    boot.supportedFilesystems = {
      btrfs = true;
      vfat = true;
      xfs = true;
    };
    environment.systemPackages = [
      (pkgs.callPackage ../../core/backup/package.nix { testing = true; })
      pkgs.cryptsetup
      pkgs.lvm2
      pkgs.util-linux
    ];
  };
}
